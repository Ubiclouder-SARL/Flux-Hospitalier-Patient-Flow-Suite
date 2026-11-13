//! Bundled PostgreSQL lifecycle.
//!
//! The deployment promise is "copy one folder to the ward server and it runs".
//! That only holds if the database comes along too, so the executable drives a
//! portable PostgreSQL cluster that lives beside it: `initdb` on first run,
//! `pg_ctl` to start and stop, and a generated password kept with the data.
//!
//! The cluster is ordinary Postgres — nothing exotic — so an operator who wants
//! to point a real DBA tool at it can. We just manage its lifetime so nobody
//! has to install a service by hand.

use std::path::{Path, PathBuf};

use crate::config::Config;

/// Errors from the bundled-database helpers.
#[derive(Debug, thiserror::Error)]
pub enum DbError {
    #[error("could not find {tool}; set PM_PG_BIN to the PostgreSQL bin directory")]
    MissingTool { tool: String },
    #[error("{tool} failed with status {status}")]
    ToolFailed { tool: String, status: String },
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Other(String),
}

/// Everything needed to drive one bundled cluster.
#[derive(Debug, Clone)]
pub struct DbLayout {
    pub bin_dir: PathBuf,
    pub data_dir: PathBuf,
    pub port: u16,
    pub superuser: String,
    pub password: String,
    pub database: String,
}

impl DbLayout {
    /// Resolve the layout from config, generating a password file path.
    ///
    /// Binary lookup order: explicit `pg_bin_dir`, then the bundled runtime that
    /// ships beside the executable (`<data>/runtime/postgres/bin`), then the
    /// system PATH. That order is what makes the copied folder self-contained
    /// while still letting an external-database install use system tools.
    pub fn from_config(config: &Config) -> Self {
        let bundled = config
            .data_dir
            .join("runtime")
            .join("postgres")
            .join("bin")
            .join(format!("initdb{}", std::env::consts::EXE_SUFFIX));
        let bin_dir = config
            .pg_bin_dir
            .clone()
            .or_else(|| {
                if bundled.exists() {
                    bundled.parent().map(|p| p.to_path_buf())
                } else {
                    None
                }
            })
            .or_else(|| which_dir("initdb").map(PathBuf::from))
            .unwrap_or_else(|| PathBuf::from("initdb"));
        Self {
            bin_dir,
            data_dir: config.pg_data_dir(),
            port: config.pg_port,
            superuser: "pm_admin".to_string(),
            password: config.pg_password(),
            database: "fluxhospitalier".to_string(),
        }
    }

    fn tool(&self, name: &str) -> PathBuf {
        // If bin_dir already points at a real directory, join; otherwise fall
        // back to PATH lookup so a bare "initdb" still resolves.
        let joined = self.bin_dir.join(name);
        if joined.exists() {
            joined
        } else if let Ok(found) = which::which(name) {
            found
        } else {
            joined
        }
    }

    /// The connection URL the app uses to reach this cluster.
    pub fn url(&self) -> String {
        format!(
            "postgres://{}:{}@127.0.0.1:{}/{}",
            self.superuser, self.password, self.port, self.database
        )
    }

    pub fn is_initialized(&self) -> bool {
        self.data_dir.join("PG_VERSION").exists()
    }
}

fn which_dir(tool: &str) -> Option<String> {
    which::which(tool)
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_string_lossy().to_string()))
}

/// `initdb` the cluster, create the database, and leave it stopped.
///
/// Idempotent: refuses to clobber an existing cluster unless `force` is set, in
/// which case the data directory is removed first.
pub async fn init(layout: &DbLayout, force: bool) -> Result<(), DbError> {
    if layout.is_initialized() {
        if !force {
            return Err(DbError::Other(format!(
                "cluster already initialized at {}; pass --force to recreate",
                layout.data_dir.display()
            )));
        }
        tokio::fs::remove_dir_all(&layout.data_dir).await?;
    }
    if let Some(parent) = layout.data_dir.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }

    // initdb wants the superuser password from a file for non-interactive use.
    let pwfile = layout.data_dir.with_extension("pw.tmp");
    if let Some(p) = pwfile.parent() {
        tokio::fs::create_dir_all(p).await.ok();
    }
    tokio::fs::write(&pwfile, layout.password.as_bytes()).await?;

    let initdb = layout.tool("initdb");
    let status = tokio::process::Command::new(&initdb)
        .arg("-D")
        .arg(&layout.data_dir)
        .arg("-U")
        .arg(&layout.superuser)
        .arg("--pwfile")
        .arg(&pwfile)
        .arg("-E")
        .arg("UTF8")
        .arg("--auth-local=trust")
        .arg("--auth-host=scram-sha-256")
        .status()
        .await
        .map_err(|_| DbError::MissingTool {
            tool: "initdb".into(),
        })?;
    tokio::fs::remove_file(&pwfile).await.ok();

    if !status.success() {
        return Err(DbError::ToolFailed {
            tool: "initdb".into(),
            status: status.to_string(),
        });
    }

    // Start briefly to create the application database, then stop.
    start(layout).await?;
    let createdb = layout.tool("psql");
    // Connect to the maintenance `postgres` database: the app database does not
    // exist yet, and psql would otherwise default to a database named after the
    // user.
    let exists = tokio::process::Command::new(&createdb)
        .arg("-h")
        .arg("127.0.0.1")
        .arg("-p")
        .arg(layout.port.to_string())
        .arg("-U")
        .arg(&layout.superuser)
        .arg("-d")
        .arg("postgres")
        .arg("-tAc")
        .arg(format!(
            "SELECT 1 FROM pg_database WHERE datname='{}'",
            layout.database
        ))
        .env("PGPASSWORD", &layout.password)
        .output()
        .await
        .map_err(|_| DbError::MissingTool {
            tool: "psql".into(),
        })?;

    if String::from_utf8_lossy(&exists.stdout).trim() != "1" {
        let status = tokio::process::Command::new(&createdb)
            .arg("-h")
            .arg("127.0.0.1")
            .arg("-p")
            .arg(layout.port.to_string())
            .arg("-U")
            .arg(&layout.superuser)
            .arg("-d")
            .arg("postgres")
            .arg("-c")
            .arg(format!("CREATE DATABASE \"{}\"", layout.database))
            .env("PGPASSWORD", &layout.password)
            .status()
            .await
            .map_err(|_| DbError::MissingTool {
                tool: "psql".into(),
            })?;
        if !status.success() {
            stop(layout).await.ok();
            return Err(DbError::ToolFailed {
                tool: "createdb".into(),
                status: status.to_string(),
            });
        }
    }
    stop(layout).await?;
    Ok(())
}

/// Start the cluster with `pg_ctl` and wait until it accepts connections.
pub async fn start(layout: &DbLayout) -> Result<(), DbError> {
    if !layout.is_initialized() {
        return Err(DbError::Other(format!(
            "no cluster at {}; run `db init` first",
            layout.data_dir.display()
        )));
    }
    let pg_ctl = layout.tool("pg_ctl");
    let opts = format!("-p {} -c listen_addresses=127.0.0.1", layout.port);
    let status = tokio::process::Command::new(&pg_ctl)
        .arg("-D")
        .arg(&layout.data_dir)
        .arg("-l")
        .arg(layout.data_dir.join("server.log"))
        .arg("-o")
        .arg(&opts)
        .arg("-w")
        .arg("start")
        .status()
        .await
        .map_err(|_| DbError::MissingTool {
            tool: "pg_ctl".into(),
        })?;
    if !status.success() {
        return Err(DbError::ToolFailed {
            tool: "pg_ctl start".into(),
            status: status.to_string(),
        });
    }
    Ok(())
}

/// Stop the cluster.
pub async fn stop(layout: &DbLayout) -> Result<(), DbError> {
    let pg_ctl = layout.tool("pg_ctl");
    let status = tokio::process::Command::new(&pg_ctl)
        .arg("-D")
        .arg(&layout.data_dir)
        .arg("-m")
        .arg("fast")
        .arg("stop")
        .status()
        .await
        .map_err(|_| DbError::MissingTool {
            tool: "pg_ctl".into(),
        })?;
    if !status.success() {
        return Err(DbError::ToolFailed {
            tool: "pg_ctl stop".into(),
            status: status.to_string(),
        });
    }
    Ok(())
}

/// Whether the cluster is currently running.
pub async fn status(layout: &DbLayout) -> bool {
    let pg_ctl = layout.tool("pg_ctl");
    tokio::process::Command::new(&pg_ctl)
        .arg("-D")
        .arg(&layout.data_dir)
        .arg("status")
        .status()
        .await
        .map(|s| s.success())
        .unwrap_or(false)
}

/// Ensure the cluster exists and is running, creating it on first use.
///
/// This is what `serve --embedded` calls so the operator never has to think
/// about the database: the first run bootstraps it, later runs just start it.
pub async fn ensure_running(layout: &DbLayout) -> Result<(), DbError> {
    if !layout.is_initialized() {
        init(layout, false).await?;
    }
    if !status(layout).await {
        start(layout).await?;
    }
    Ok(())
}

/// Used only to keep the `Path` import meaningful across configurations.
#[allow(dead_code)]
fn _path_marker(_: &Path) {}
