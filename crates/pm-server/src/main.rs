//! Patient / bed flow manager — single executable.
//!
//! One binary holds the HTTP + WebSocket API, the embedded web interface and the
//! migration runner. Point it at a Postgres database and it runs the whole
//! hospital; the packaging scripts bundle Postgres inside the same folder.

mod api;
mod audit;
mod auth;
mod config;
mod db;
mod error;
mod loader;
mod mail;
mod modules;
mod patterns;
mod seed;
mod sniff;
mod state;
mod tenant;
mod throttle;
mod tickets;
mod tls;
mod update;
mod uploads;
mod web;
mod ws;

use std::net::SocketAddr;
use std::sync::Arc;

use clap::{Parser, Subcommand};
use sqlx::postgres::PgPoolOptions;
use uuid::Uuid;

use crate::config::Config;
use crate::state::AppState;

#[derive(Parser)]
#[command(
    name = "flux-hospitalier",
    about = "Non-medical patient and bed flow manager",
    version = pm_core::VERSION
)]
struct Cli {
    /// Override the database connection string.
    #[arg(long, env = "PM_DATABASE_URL", global = true)]
    database_url: Option<String>,

    /// Override the listen address, e.g. 0.0.0.0:8443.
    #[arg(long, env = "PM_BIND", global = true)]
    bind: Option<String>,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run the server.
    Serve {
        /// Skip the migration that normally runs at startup. Migrations are on
        /// by default; this flag turns them off rather than the reverse, so the
        /// common case needs no argument.
        #[arg(
            long = "no-migrate",
            default_value_t = true,
            action = clap::ArgAction::SetFalse
        )]
        migrate: bool,
        /// Serve plain HTTP instead of HTTPS. For a trusted network or local
        /// development only; the shipped default is TLS with the internal CA.
        #[arg(long = "http")]
        plain_http: bool,
        /// Extra host names / IPs to put on the TLS certificate (repeatable).
        #[arg(long = "host")]
        hosts: Vec<String>,
        /// Start and use the bundled PostgreSQL cluster instead of an external
        /// database. Bootstraps the cluster on first run.
        #[arg(long = "embedded")]
        embedded: bool,
    },
    /// Create the schema.
    Migrate,
    /// Fill the database with the shipped configuration.
    Seed {
        /// Also create demo patients, stays and movements.
        #[arg(long)]
        demo: bool,
        /// Erase existing data first.
        #[arg(long)]
        force: bool,
        /// Switch the `demo-*` logins off for good — every one of them,
        /// `demo-admin` included — and stop the login screen from advertising
        /// them. The hospital's own administrator account is the only way in
        /// afterwards; the seed creates one if the database has none, and
        /// refuses to proceed if it cannot ask for the credentials. Nothing
        /// reactivates the demo accounts afterwards.
        #[arg(long = "no-demo-accounts", default_value_t = true, action = clap::ArgAction::SetFalse)]
        demo_accounts: bool,
    },
    /// Switch this installation to production, once and for all.
    ///
    /// This is the one-way demo → production gate. It wipes the demo data and
    /// every `demo-*` account, creates a secure administrator from
    /// `PM_ADMIN_USERNAME` / `PM_ADMIN_PASSWORD` (minimum 12 characters) if the
    /// database has none, drops every hosted demo tenant database, and writes
    /// the irreversible production marker. Nothing reactivates the demo
    /// surface afterwards.
    Promote {
        /// Confirm the switch. The command refuses to run without it, because
        /// the operation cannot be undone.
        #[arg(long)]
        production: bool,
    },
    /// Dump the database to a file.
    Backup {
        /// Destination file.
        #[arg(short, long)]
        out: Option<std::path::PathBuf>,
    },
    /// Restore a dump written by `backup`.
    Restore {
        /// The dump file.
        #[arg(short, long)]
        file: std::path::PathBuf,
        /// Skip the confirmation prompt.
        #[arg(long)]
        yes: bool,
    },
    /// Print the version and exit.
    Version,
    /// Manage the internal certificate authority and TLS material.
    Ca {
        #[command(subcommand)]
        action: CaAction,
    },
    /// Manage the bundled PostgreSQL cluster.
    Db {
        #[command(subcommand)]
        action: DbAction,
    },
    /// Apply an offline update staged in the `update/` folder.
    Update {
        #[command(subcommand)]
        action: UpdateAction,
    },
}

#[derive(Subcommand)]
enum UpdateAction {
    /// Report whether an update is staged and differs from the running build.
    Check,
    /// Swap the staged binary into place. Restart the service to run it.
    Apply,
}

#[derive(Subcommand)]
enum DbAction {
    /// Create the cluster and its database (first run).
    Init {
        /// Recreate from scratch, discarding existing data.
        #[arg(long)]
        force: bool,
    },
    /// Start the cluster.
    Start,
    /// Stop the cluster.
    Stop,
    /// Report whether the cluster is running.
    Status,
    /// Print the connection URL for the cluster.
    Url,
}

#[derive(Subcommand)]
enum CaAction {
    /// Generate the internal CA and a server certificate for the given names.
    Generate {
        /// Extra DNS names or IPs to put on the certificate (repeatable).
        #[arg(long = "host")]
        hosts: Vec<String>,
    },
    /// Print the CA certificate PEM (to hand to a client or a trust script).
    Show,
    /// Write the client scripts that install this CA into the system trust store.
    ///
    /// One for Windows (PowerShell) and one for Linux (sh), because the ward PCs
    /// are not all Windows and neither store reaches the other.
    TrustScript {
        /// Where to write the Windows script. Defaults to <data_dir>/install-trust.ps1.
        /// The Linux script goes beside it, same name with a `.sh` extension.
        #[arg(short, long)]
        out: Option<std::path::PathBuf>,
    },
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    init_tracing();
    let cli = Cli::parse();

    let mut config = Config::load();
    if let Some(url) = cli.database_url {
        config.database_url = url;
    }
    if let Some(bind) = cli.bind {
        config.bind_addr = bind;
    }

    match cli.command {
        Command::Version => {
            println!("flux-hospitalier {}", pm_core::VERSION);
            Ok(())
        }
        Command::Ca { action } => {
            let paths = tls::TlsPaths::new(&config.data_dir);
            match action {
                CaAction::Generate { hosts } => {
                    let subjects = tls::default_subjects(&hosts);
                    let material = tls::ensure_server_cert(&paths, &subjects)?;
                    println!("CA      : {}", paths.ca_cert.display());
                    println!("server  : {}", paths.server_cert.display());
                    println!("subjects: {}", subjects.join(", "));
                    let _ = material;
                    Ok(())
                }
                CaAction::Show => {
                    let pem = std::fs::read_to_string(&paths.ca_cert)
                        .map_err(|_| "no CA found; run `ca generate` first")?;
                    print!("{pem}");
                    Ok(())
                }
                CaAction::TrustScript { out } => {
                    let dest = out.unwrap_or_else(|| config.data_dir.join("install-trust.ps1"));
                    // The listening port goes into the scripts so that the hint
                    // they print when the certificate is missing is a URL someone
                    // can actually open, rather than a path they cannot reach.
                    let port = config
                        .bind_addr
                        .rsplit(':')
                        .next()
                        .and_then(|p| p.parse::<u16>().ok())
                        .unwrap_or(8443);
                    write_trust_script(&paths, port, &dest)?;
                    // A POSIX client cannot run a `.ps1`, and the Linux store is
                    // the only one a Linux ward PC has, so the pair is written
                    // together: one command covers every machine on the network.
                    let sh_dest = dest.with_extension("sh");
                    write_trust_script_sh(&paths, port, &sh_dest)?;
                    println!(
                        "trust scripts written to {} and {}",
                        dest.display(),
                        sh_dest.display()
                    );
                    Ok(())
                }
            }
        }
        Command::Migrate => {
            let pool = connect(&config).await?;
            run_migrations(&pool).await?;
            println!("migrations applied");
            Ok(())
        }
        Command::Seed { demo, force, demo_accounts } => {
            let pool = connect(&config).await?;
            run_migrations(&pool).await?;
            let report = seed::seed(
                &pool,
                seed::SeedOptions {
                    demo_data: demo,
                    force,
                    demo_accounts,
                },
            )
            .await?;
            for line in report.lines {
                println!("  · {line}");
            }
            if demo && demo_accounts {
                println!("\nDemo accounts (change these before any real use):");
                for a in seed::demo_accounts() {
                    match a.grant {
                        Some((module, role)) => println!(
                            "  {:<18} {:<22} {:<17} + {module} as {role}",
                            a.username, a.password, a.base_role
                        ),
                        None => println!("  {:<18} {:<22} {}", a.username, a.password, a.base_role),
                    }
                }
            } else if !demo_accounts {
                println!(
                    "\nDemo accounts deactivated for good, `demo-admin` included.\n\
                     Sign in with the hospital's own administrator account — the one\n\
                     that already existed, or the one this seed just created."
                );
            }
            Ok(())
        }
        Command::Promote { production } => {
            if !production {
                return Err(
                    "refusing to run: `promote` is irreversible. Re-run with --production \
                     to confirm."
                        .into(),
                );
            }
            let pool = connect(&config).await?;
            run_migrations(&pool).await?;
            let report = seed::promote_to_production(&pool).await?;
            for line in report {
                println!("  · {line}");
            }
            // Hosted demo tenants live in their own databases; production
            // removes demo data permanently, so they go with it.
            let dropped = tenant::drop_all_tenant_databases(&pool).await?;
            if dropped > 0 {
                println!("  · {dropped} hosted demo tenant database(s) dropped");
            }
            println!(
                "\nThis installation is now in production mode. Demo accounts, demo data and\n\
                 the prospect/feedback surface are removed for good; the switch cannot be\n\
                 repeated. Sign in with the administrator account created above."
            );
            Ok(())
        }
        Command::Backup { out } => {
            let dest = out.unwrap_or_else(|| {
                let stamp = chrono::Utc::now().format("%Y%m%d-%H%M%S");
                config
                    .backups_dir()
                    .join(format!("fluxhospitalier-{stamp}.sql"))
            });
            backup(&config, &dest).await?;
            println!("backup written to {}", dest.display());
            Ok(())
        }
        Command::Restore { file, yes } => {
            if !yes
                && !confirm(&format!(
                    "restore {} over the live database? [y/N] ",
                    file.display()
                ))
            {
                println!("aborted");
                return Ok(());
            }
            restore(&config, &file).await?;
            println!("restore complete");
            Ok(())
        }
        Command::Db { action } => {
            let layout = db::DbLayout::from_config(&config);
            match action {
                DbAction::Init { force } => {
                    db::init(&layout, force).await?;
                    println!("cluster initialized at {}", layout.data_dir.display());
                    println!("database: {}", layout.database);
                    println!(
                        "password file: {}",
                        config.data_dir.join("db_password").display()
                    );
                    Ok(())
                }
                DbAction::Start => {
                    db::start(&layout).await?;
                    println!("cluster started on 127.0.0.1:{}", layout.port);
                    Ok(())
                }
                DbAction::Stop => {
                    db::stop(&layout).await?;
                    println!("cluster stopped");
                    Ok(())
                }
                DbAction::Status => {
                    if db::status(&layout).await {
                        println!("running on 127.0.0.1:{}", layout.port);
                    } else if layout.is_initialized() {
                        println!("initialized but stopped ({})", layout.data_dir.display());
                    } else {
                        println!("not initialized ({})", layout.data_dir.display());
                    }
                    Ok(())
                }
                DbAction::Url => {
                    println!("{}", layout.url());
                    Ok(())
                }
            }
        }
        Command::Update { action } => match action {
            UpdateAction::Check => {
                let s = update::check(&config.data_dir);
                if !s.staged {
                    println!("no update staged (looked in {})", s.dir.display());
                } else if !s.differs {
                    println!("staged build is identical to the running one: nothing to do");
                } else {
                    println!("update staged: {}", s.staged_path.display());
                    println!("run `update apply` then restart to install it");
                }
                Ok(())
            }
            UpdateAction::Apply => {
                let backup = update::apply(&config.data_dir)?;
                println!(
                    "update applied; previous binary kept at {}",
                    backup.display()
                );
                println!("restart the service to run the new version");
                Ok(())
            }
        },
        Command::Serve {
            migrate,
            plain_http,
            hosts,
            embedded,
        } => {
            if embedded {
                let layout = db::DbLayout::from_config(&config);
                db::ensure_running(&layout).await?;
                config.database_url = layout.url();
                eprintln!(
                    "  embedded database: 127.0.0.1:{} ({})",
                    layout.port, layout.database
                );
            }
            let pool = connect(&config).await?;
            if migrate {
                run_migrations(&pool).await?;
            }

            // Tell the operator, without interrupting anything, that a newer
            // build is waiting in the update folder.
            let upd = update::check(&config.data_dir);
            if upd.staged && upd.differs {
                eprintln!(
                    "  NOTE: an update is staged ({}). Run `update apply` and restart when convenient.",
                    upd.staged_path.display()
                );
            }

            // The transport is settled before the app is assembled, because the
            // app is what hands a client the certificate it has to trust. A
            // browser that rejects the anchor cannot load a page explaining how
            // to fix that — Firefox keeps its own trust store and does not read
            // the one Windows already has — so the anchor has to be reachable
            // over TLS, from the one name that already works.
            let use_tls = config.tls && !plain_http;
            let local = local_address();
            let tls_paths = tls::TlsPaths::new(&config.data_dir);
            let mut subjects = Vec::new();
            let mut tls_material = None;
            if use_tls {
                subjects = tls::default_subjects(&hosts);
                // Include the LAN address we will actually be reached on, so a
                // client that types the IP does not hit a name mismatch.
                if !subjects.iter().any(|s| s == &local) {
                    subjects.push(local.clone());
                }
                tls_material = Some(tls::ensure_server_cert(&tls_paths, &subjects)?);
            }

            // The one-way production marker decides what this running server
            // offers. Read before the pool moves into the state: once set, demo
            // accounts, demo data and the prospect funnel are all refused.
            let production = seed::production_mode(&pool).await?;

            let mut state = AppState::new(
                pool,
                Arc::new(config.clone()),
                Arc::new(ws::Hub::new()),
                // The cookie's `Secure` flag has to follow the transport that is
                // actually running, not the config default: `serve --http` sets
                // `tls` aside, and a `Secure` cookie over plain HTTP is silently
                // discarded by the browser — nobody could log in at all.
                use_tls,
            );
            state
                .production
                .store(production, std::sync::atomic::Ordering::Relaxed);
            if production {
                eprintln!(
                    "  NOTE: production mode — demo accounts and the prospect funnel are disabled."
                );
            }
            // Expired tenants and stale prospects are cleaned on a timer.
            tokio::spawn(tenant::cleanup_loop(state.clone()));
            // The production marker is a database setting, and `promote
            // --production` writes it from a separate process. Poll it so the
            // running server enforces the gate as soon as it lands rather than
            // waiting for a restart nobody remembers to do.
            let gate = state.clone();
            tokio::spawn(async move {
                loop {
                    tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                    gate.refresh_production().await;
                }
            });
            if let Some(material) = &tls_material {
                state = state.with_ca_pem(&material.ca_cert_pem);
            }
            // Security headers on every response. The CSP allowance is chosen
            // by whether the operator configured a GTM id, so the policy stays
            // as tight as the served HTML actually allows.
            let mut app = api::router(state.clone());
            for (name, value) in web::security_headers(config.gtm_id.is_some()) {
                app = app.layer(tower_http::set_header::SetResponseHeaderLayer::overriding(
                    name, value,
                ));
            }
            let app = app
                .layer(
                    // Path only, no query string: /ws authenticates with a
                    // `?token=` parameter (browsers cannot set a header on a
                    // WebSocket handshake), and the stock DefaultMakeSpan logs
                    // the full URI — that would put a live session token in
                    // the access log.
                    tower_http::trace::TraceLayer::new_for_http().make_span_with(
                        |request: &axum::http::Request<_>| {
                            tracing::info_span!(
                                "request",
                                method = %request.method(),
                                uri = %request.uri().path(),
                                version = ?request.version(),
                            )
                        },
                    ),
                )
                .layer(
                    tower_http::cors::CorsLayer::new()
                        // The dev server runs on another port and needs this; the
                        // shipped build is same-origin and never uses it.
                        .allow_origin(tower_http::cors::Any)
                        .allow_methods(tower_http::cors::Any)
                        .allow_headers(tower_http::cors::Any),
                );

            let addr: SocketAddr = config
                .bind_addr
                .parse()
                .map_err(|_| format!("`{}` is not a valid listen address", config.bind_addr))?;

            if use_tls {
                let material = tls_material
                    .as_ref()
                    .expect("the TLS material was prepared above whenever use_tls holds");
                let server_cfg = tls::rustls_server_config(material)?;

                eprintln!();
                eprintln!("  Flux Hospitalier {version}", version = pm_core::VERSION);
                eprintln!("  this machine : https://{local}");
                eprintln!(
                    "  on the LAN   : https://<this host's address>:{}",
                    addr.port()
                );
                eprintln!("  certificate  : {}", subjects.join(", "));
                eprintln!("  trust anchor : https://localhost:{}/ca.pem", addr.port());
                eprintln!("                 (also at {})", tls_paths.ca_cert.display());
                eprintln!("  plain http   : redirected to https on this port");
                eprintln!();

                let handle = axum_server::Handle::new();
                let shutdown = handle.clone();
                tokio::spawn(async move {
                    shutdown_signal().await;
                    shutdown.graceful_shutdown(None);
                });

                // One port, both protocols. A plaintext request here used to
                // get a TLS alert record, which a browser paints as garbage and
                // which reads like a crash to whoever typed the address. The
                // acceptor looks at the first byte and redirects plaintext onto
                // the https URL of the same host instead.
                let acceptor = sniff::SniffAcceptor::new(
                    server_cfg,
                    std::sync::Arc::new(sniff::Redirect::new(subjects.clone(), addr.port())),
                );

                axum_server::bind(addr)
                    .acceptor(acceptor)
                    .handle(handle)
                    .serve(app.into_make_service_with_connect_info::<SocketAddr>())
                    .await?;
            } else {
                let listener = tokio::net::TcpListener::bind(addr).await?;
                tracing::info!(%addr, "listening (plain http)");
                eprintln!();
                eprintln!("  Flux Hospitalier {version}", version = pm_core::VERSION);
                eprintln!("  this machine : http://{local}");
                eprintln!(
                    "  on the LAN   : http://<this host's address>:{}",
                    addr.port()
                );
                eprintln!("  WARNING: TLS is disabled for this run.");
                eprintln!();
                axum::serve(
                    listener,
                    app.into_make_service_with_connect_info::<SocketAddr>(),
                )
                .with_graceful_shutdown(shutdown_signal())
                .await?;
            }

            tracing::info!("stopped");
            Ok(())
        }
    }
}

fn init_tracing() {
    use tracing_subscriber::layer::SubscriberExt;
    use tracing_subscriber::util::SubscriberInitExt;

    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| "info,sqlx=warn,pm_server=info".into());

    tracing_subscriber::registry()
        .with(filter)
        .with(tracing_subscriber::fmt::layer().with_target(false))
        .init();
}

async fn connect(config: &Config) -> Result<sqlx::PgPool, Box<dyn std::error::Error>> {
    // sqlx 0.9 defaults to verify-ca, which fails against a plain local or
    // LAN Postgres without a public CA chain. Ask for nothing unless the
    // operator already specified a mode.
    let url = if config.database_url.contains("sslmode=") {
        config.database_url.clone()
    } else {
        let sep = if config.database_url.contains('?') {
            '&'
        } else {
            '?'
        };
        format!("{}{}sslmode=disable", config.database_url, sep)
    };

    let pool = PgPoolOptions::new()
        .max_connections(12)
        .min_connections(1)
        .acquire_timeout(std::time::Duration::from_secs(15))
        .test_before_acquire(true)
        .connect(&url)
        .await
        .map_err(|e| format!("could not reach the database: {e}"))?;

    Ok(pool)
}

async fn run_migrations(pool: &sqlx::PgPool) -> Result<(), Box<dyn std::error::Error>> {
    // sqlx 0.9 does not re-export the `migrate!` macro at the crate root; it is
    // reachable through the re-exported macro crate. This embeds the .sql files
    // at compile time, which is what keeps the single-exe story intact.
    sqlx::sqlx_macros::migrate!("./migrations")
        .run(pool)
        .await
        .map_err(|e| format!("migration failed: {e}"))?;
    Ok(())
}

/// `pg_dump` if it is available, otherwise a portable SQL dump we write ourselves.
async fn backup(config: &Config, dest: &std::path::Path) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(parent) = dest.parent() {
        tokio::fs::create_dir_all(parent).await.ok();
    }

    if let Some(pg_dump) = resolve_tool(config, "pg_dump") {
        let status = tokio::process::Command::new(pg_dump)
            .arg(&config.database_url)
            .arg("-f")
            .arg(dest)
            .status()
            .await?;
        if status.success() {
            return Ok(());
        }
        return Err(format!("pg_dump exited with {status}").into());
    }

    Err("pg_dump was not found (checked the bundled runtime and PATH); install the PostgreSQL client tools or set PM_PG_BIN".into())
}

async fn restore(
    config: &Config,
    file: &std::path::Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let psql = resolve_tool(config, "psql")
        .ok_or("psql was not found (checked the bundled runtime and PATH); set PM_PG_BIN")?;
    let status = tokio::process::Command::new(psql)
        .arg(&config.database_url)
        .arg("-f")
        .arg(file)
        .status()
        .await?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("psql exited with {status}").into())
    }
}

/// Locate a PostgreSQL helper, preferring the bundled runtime over the system PATH.
///
/// The deployment ships its own `pg_dump`/`psql` under `pg_bin_dir`, so a backup
/// never depends on the operator having installed matching client tools. Falls
/// back to PATH for the external-database setup.
fn resolve_tool(config: &Config, name: &str) -> Option<std::path::PathBuf> {
    if let Some(bin) = &config.pg_bin_dir {
        let candidate = bin.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
        if candidate.exists() {
            return Some(candidate);
        }
    }
    which::which(name).ok()
}

/// Best-effort local address for the startup banner.
fn local_address() -> String {
    let socket = std::net::UdpSocket::bind("0.0.0.0:0");
    if let Ok(sock) = socket {
        // Connecting a UDP socket does not send anything; it just makes the OS
        // pick the interface that would reach the internet.
        if sock.connect("8.8.8.8:80").is_ok() {
            if let Ok(addr) = sock.local_addr() {
                return addr.ip().to_string();
            }
        }
    }
    "127.0.0.1".to_string()
}

fn confirm(prompt: &str) -> bool {
    use std::io::Write;
    print!("{prompt}");
    std::io::stdout().flush().ok();
    let mut line = String::new();
    if std::io::stdin().read_line(&mut line).is_err() {
        return false;
    }
    matches!(line.trim().to_lowercase().as_str(), "y" | "yes")
}

/// Emit a PowerShell script that installs our internal CA into the current user's
/// trusted root store, so browsers on a ward PC stop warning about the cert.
///
/// It targets the *user* store, not the machine store, so it needs no elevation
/// and does not touch other accounts. Matching is by **thumbprint**, never by name
/// alone: a same-named CA from another install carries a different key, and
/// trusting that is precisely what makes a browser report
/// `SEC_ERROR_BAD_SIGNATURE`. A name-only check would also report a false
/// "already trusted" and skip the import the machine actually needed.
///
/// Scope, stated because it is where operators stall: the Windows store covers
/// Edge, Chrome and the Windows tools. Firefox keeps its own NSS store, so this
/// script cannot reach it and no browser restart makes Firefox read what was
/// written here — hence the two Firefox steps printed at the end, and the anchor
/// offered at `GET /ca.pem` for a machine with nothing else to work from.
///
/// The certificate is looked up next to the script first because that is how it
/// reaches a ward PC: the two files are copied together, and the generated path
/// belongs to the server — a container path, in this stack, which resolves to
/// nothing on Windows at all.
fn write_trust_script(
    paths: &tls::TlsPaths,
    port: u16,
    dest: &std::path::Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let ca_path = paths.ca_cert.display().to_string();
    let script = format!(
        r#"# Installs the Flux Hospitalier internal CA into the current user's trust store.
# Run once per client machine. No administrator rights required.
$ErrorActionPreference = 'Stop'
# Where the certificate is, in the order a client machine really has it: copied
# next to this script, then the path it was generated from. That second one is a
# server path — inside a container it is not even a Windows path — so a script
# that only knew it would fail on every ward PC it was copied to.
$candidates = @((Join-Path $PSScriptRoot 'ca.pem'), '{ca_path}')
$ca = $candidates | Where-Object {{ Test-Path $_ }} | Select-Object -First 1
if (-not $ca) {{
    Write-Error "ca.pem is not next to this script. Fetch it from https://<server-address>:{port}/ca.pem on a machine that already trusts the server, copy it next to this script, then run it again."
    exit 1
}}

$store = 'Cert:\CurrentUser\Root'
$cert = New-Object Security.Cryptography.X509Certificates.X509Certificate2 $ca
$want = $cert.Thumbprint
# Firefox reports the SHA-256 fingerprint when a certificate is imported, so it
# is printed here: the operator can compare it against what the browser shows and
# know they are holding the right file, rather than a same-named one.
$sha256 = (([regex]::Matches($cert.GetCertHashString('SHA256'), '..') | ForEach-Object {{ $_.Value }}) -join ':')

# Any internal CA this machine trusts, under today's name or the pre-rename one,
# that is not *this* certificate, cannot verify this server. It comes out.
$stale = @(Get-ChildItem $store | Where-Object {{
    ($_.Subject -like '*Flux Hospitalier Internal CA*' -or
     $_.Subject -like '*Patient Management Internal CA*') -and
    $_.Thumbprint -ne $want
}})
foreach ($bad in $stale) {{
    Write-Host "Removing a different internal CA: $($bad.Subject) (thumbprint $($bad.Thumbprint))."
    Remove-Item $bad.PSPath -Recurse
}}

if (@(Get-ChildItem $store | Where-Object {{ $_.Thumbprint -eq $want }}).Count -gt 0) {{
    Write-Host "Internal CA is already trusted (thumbprint $want)."
}} else {{
    Import-Certificate -FilePath $ca -CertStoreLocation $store | Out-Null
    Write-Host "Installed Flux Hospitalier Internal CA (thumbprint $want) into $store."
}}
Write-Host ""
Write-Host "Windows trust installed: Edge, Chrome and Windows tools pick it up after a restart."
Write-Host ""
Write-Host "Firefox is NOT covered by that store, and no restart changes that: Firefox keeps"
Write-Host "its own trust database and does not read the Windows one. Do one of these:"
Write-Host "  1. about:preferences#privacy -> Certificates -> View Certificates ->"
Write-Host "     Authorities -> Import -> $ca -> trust it to identify websites."
Write-Host "  2. Or about:config -> security.enterprise_roots.enabled -> true, which makes"
Write-Host "     Firefox read the store this script just wrote."
Write-Host "Either way, the fingerprint Firefox shows must read SHA-256 $sha256."
Write-Host "Skip both and Firefox refuses the connection, which sends nothing at all to the"
Write-Host "server: on the ward that looks exactly like a login that does not work."
"#
    );
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).ok();
    }
    std::fs::write(dest, script)?;
    Ok(())
}

/// Emit a POSIX script that installs our internal CA into the system trust store,
/// for Linux ward PCs — which is also what the server itself runs on.
///
/// Two stores are named because the two families of distributions keep the anchor
/// in different places and no single command covers both. The result is then read
/// back out of the bundle, rather than taken on the tool's exit code: this CA has
/// already shipped once with an anchor that *looked* distributed and verified
/// nothing, and a store under central policy is exactly the case where the tool
/// exits 0 and changes nothing.
///
/// Same scope note as [`write_trust_script`], and it applies harder here: Firefox
/// reads the system store only when linked against p11-kit-trust, so the two
/// Firefox steps are printed as well, with the fingerprint to compare against.
fn write_trust_script_sh(
    paths: &tls::TlsPaths,
    port: u16,
    dest: &std::path::Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let ca_path = paths.ca_cert.display().to_string();
    let script = format!(
        r#"#!/bin/sh
# Installs the Flux Hospitalier internal CA into this machine's trust store.
# Run once per Linux client. Needs root, directly or through sudo.
set -eu

# Where the certificate is, in the order a client machine really has it: copied
# next to this script, then the path it was generated from, which lives on the
# server and is no use once the script has been copied elsewhere.
here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
ca=""
for candidate in "$here/ca.pem" "{ca_path}"; do
    if [ -f "$candidate" ]; then ca=$candidate; break; fi
done
if [ -z "$ca" ]; then
    echo "ca.pem is not next to this script. Fetch it from https://<server-address>:{port}/ca.pem on a machine that already trusts the server, copy it next to this script, then run it again." >&2
    exit 1
fi

if ! command -v openssl >/dev/null 2>&1; then
    echo "openssl is needed to read the certificate and to check the store that receives it." >&2
    exit 1
fi
# Printed so the operator can compare it against what the browser shows, which is
# how a same-named CA from another installation gets caught here instead of
# turning into SEC_ERROR_BAD_SIGNATURE on the ward later.
sha256=$(openssl x509 -in "$ca" -noout -fingerprint -sha256 | sed 's/.*=//')

if [ "$(id -u)" -ne 0 ]; then
    if command -v sudo >/dev/null 2>&1; then SUDO=sudo; else
        echo "Not root and no sudo: the system trust store cannot be written." >&2
        exit 1
    fi
else
    SUDO=""
fi

if command -v update-ca-certificates >/dev/null 2>&1; then
    $SUDO cp "$ca" /usr/local/share/ca-certificates/flux-hospitalier-ca.crt
    $SUDO update-ca-certificates >/dev/null
    bundle=/etc/ssl/certs/ca-certificates.crt
elif command -v update-ca-trust >/dev/null 2>&1; then
    $SUDO cp "$ca" /etc/pki/ca-trust/source/anchors/flux-hospitalier-ca.pem
    $SUDO update-ca-trust extract
    bundle=/etc/pki/tls/certs/ca-bundle.crt
else
    echo "Neither update-ca-certificates nor update-ca-trust is installed, so this" >&2
    echo "distribution keeps its trust store where this script cannot reach it." >&2
    echo "Import $ca by hand and check it lands in the bundle clients read." >&2
    exit 1
fi

if openssl crl2pkcs7 -nocrl -certfile "$bundle" 2>/dev/null \
    | openssl pkcs7 -print_certs -noout 2>/dev/null \
    | grep -q 'Flux Hospitalier Internal CA'; then
    echo "Installed and verified in $bundle."
else
    echo "The store tool reported no error, yet the CA is not in $bundle." >&2
    echo "Check for central policy or a read-only store managing this machine before" >&2
    echo "trusting that exit code." >&2
    exit 1
fi

echo ""
echo "Fingerprint to compare against the browser: SHA-256 $sha256"
echo "curl, wget, openssl and Chromium read the store above."
echo ""
echo "Firefox reads that store only when built against p11-kit-trust, which the Ubuntu"
echo "and Debian desktop builds are. Where Firefox still refuses the connection:"
echo "  1. about:preferences#privacy -> Certificates -> View Certificates ->"
echo "     Authorities -> Import -> $ca -> trust it to identify websites."
echo "  2. Or about:config -> security.enterprise_roots.enabled -> true."
echo "Skip both and Firefox refuses the connection, which sends nothing at all to the"
echo "server: on the ward that looks exactly like a login that does not work."
"#
    );
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).ok();
    }
    std::fs::write(dest, script)?;
    // A script an operator has to `chmod +x` before every use is a script that
    // gets copy-pasted instead, so it arrives executable where that exists.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dest, std::fs::Permissions::from_mode(0o755)).ok();
    }
    Ok(())
}

/// Kept so the `Uuid` import is meaningful in every build configuration.
#[allow(dead_code)]
fn new_id() -> Uuid {
    Uuid::now_v7()
}

async fn shutdown_signal() {
    let ctrl_c = async {
        tokio::signal::ctrl_c().await.ok();
    };

    #[cfg(windows)]
    let terminate = async {
        // Windows has no SIGTERM in the Unix sense; Ctrl+C is the only signal we
        // reliably get from a console, so this mirrors it.
        tokio::signal::ctrl_c().await.ok();
    };
    #[cfg(not(windows))]
    let terminate = async {
        if let Ok(mut sig) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sig.recv().await;
        }
    };

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
    tracing::info!("shutdown signal received");
}
