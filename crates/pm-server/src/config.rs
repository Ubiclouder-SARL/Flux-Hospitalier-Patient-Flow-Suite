//! Runtime configuration.
//!
//! Everything has a working default so the executable runs with zero setup. The
//! data directory sits next to the executable, which is what makes the whole
//! installation portable: copy the folder, move the hospital.

use std::path::{Path, PathBuf};

use serde::Deserialize;

pub const DEFAULT_BIND: &str = "0.0.0.0:8443";
pub const DEFAULT_DATABASE_URL: &str = "postgres://pm:pm-dev@localhost:5433/fluxhospitalier";

#[derive(Debug, Clone)]
pub struct Config {
    pub database_url: String,
    pub bind_addr: String,
    pub data_dir: PathBuf,
    pub session_ttl_hours: i64,
    pub max_failed_logins: u32,
    pub lockout_minutes: i64,
    /// Failed logins tolerated from one source IP before that IP is throttled,
    /// independent of the per-account lockout. Stops one host from locking every
    /// account out (a DoS on the crisis board) or spraying a password across a
    /// known username list. Generous, because a ward NAT or a shared terminal
    /// puts many people behind one address.
    pub max_failed_logins_per_ip: u32,
    /// Window the per-IP failure count decays over.
    pub login_throttle_minutes: i64,
    /// How long a WebSocket handshake ticket stays usable. The client mints one
    /// immediately before it dials, so this only has to cover the round trip
    /// plus a slow LAN; it exists so a ticket copied out of a proxy log is
    /// worthless almost immediately. Each is single-use regardless.
    pub ws_ticket_ttl_seconds: i64,
    /// Minutes a unit has to answer a bed request before it escalates.
    pub request_sla_minutes: i64,
    /// Serve over HTTPS with the internal CA. On by default; the deployment is
    /// expected to run encrypted even on a LAN.
    pub tls: bool,
    /// Google Tag Manager container id (e.g. `GTM-NP4GB99M`). When set, the
    /// GTM bootstrap is injected into the served HTML shell. Unset by
    /// default: the shipped product loads nothing from third parties.
    pub gtm_id: Option<String>,
    /// Where the bundled PostgreSQL binaries live. Falls back to PATH lookup.
    pub pg_bin_dir: Option<PathBuf>,
    /// Port the bundled cluster listens on (loopback only).
    pub pg_port: u16,
    /// SMTP relay for demo emails. Unset means demo emails cannot be sent; the
    /// prospect is still persisted and the demo tenant still provisioned, so an
    /// operator can see the failure in the admin surface and retry by hand.
    pub smtp_host: Option<String>,
    pub smtp_port: u16,
    pub smtp_user: Option<String>,
    pub smtp_pass: Option<String>,
    /// Internal recipient notified when a prospect requests a demo.
    pub to_email: String,
    /// Lifetime of one hosted demo tenant, in days.
    pub demo_ttl_days: i64,
    /// Prospect rows survive the demo expiry for this long, then are purged.
    pub prospect_retention_days: i64,
    /// Public base URL used in emails (e.g. `https://demo.example`). When unset
    /// the request's own Host header supplies it.
    pub public_url: Option<String>,
    /// Demo requests allowed from one source IP per window, counted after the
    /// request passed validation so invalid submissions do not consume quota.
    pub demo_request_limit_per_ip: u32,
    /// Feedback submissions allowed from one source IP per window.
    pub feedback_limit_per_ip: u32,
    /// How often the cleanup task checks expired tenants and old prospects.
    pub cleanup_interval_minutes: i64,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            database_url: DEFAULT_DATABASE_URL.to_owned(),
            bind_addr: DEFAULT_BIND.to_owned(),
            data_dir: default_data_dir(),
            session_ttl_hours: 12,
            max_failed_logins: 8,
            lockout_minutes: 15,
            max_failed_logins_per_ip: 30,
            login_throttle_minutes: 5,
            ws_ticket_ttl_seconds: 30,
            request_sla_minutes: 45,
            tls: true,
            gtm_id: None,
            pg_bin_dir: None,
            pg_port: 15433,
            smtp_host: None,
            smtp_port: 465,
            smtp_user: None,
            smtp_pass: None,
            to_email: "info@ubiclouder.com".to_owned(),
            demo_ttl_days: 7,
            prospect_retention_days: 180,
            public_url: None,
            demo_request_limit_per_ip: 5,
            feedback_limit_per_ip: 10,
            cleanup_interval_minutes: 30,
        }
    }
}

/// Optional `pm.toml` dropped next to the executable.
#[derive(Debug, Default, Deserialize)]
struct FileConfig {
    database_url: Option<String>,
    bind_addr: Option<String>,
    data_dir: Option<String>,
    session_ttl_hours: Option<i64>,
    max_failed_logins: Option<u32>,
    lockout_minutes: Option<i64>,
    max_failed_logins_per_ip: Option<u32>,
    login_throttle_minutes: Option<i64>,
    request_sla_minutes: Option<i64>,
    tls: Option<bool>,
    gtm_id: Option<String>,
    pg_bin_dir: Option<String>,
    pg_port: Option<i64>,
    smtp_host: Option<String>,
    smtp_port: Option<i64>,
    smtp_user: Option<String>,
    smtp_pass: Option<String>,
    to_email: Option<String>,
    demo_ttl_days: Option<i64>,
    prospect_retention_days: Option<i64>,
    public_url: Option<String>,
    demo_request_limit_per_ip: Option<u32>,
    feedback_limit_per_ip: Option<u32>,
    cleanup_interval_minutes: Option<i64>,
}

impl Config {
    /// Layer defaults, then `pm.toml`, then environment variables.
    pub fn load() -> Self {
        let mut cfg = Self::default();

        if let Some(file) = load_file_config() {
            if let Some(v) = file.database_url {
                cfg.database_url = v;
            }
            if let Some(v) = file.bind_addr {
                cfg.bind_addr = v;
            }
            if let Some(v) = file.data_dir {
                cfg.data_dir = PathBuf::from(v);
            }
            if let Some(v) = file.session_ttl_hours {
                cfg.session_ttl_hours = v;
            }
            if let Some(v) = file.max_failed_logins {
                cfg.max_failed_logins = v;
            }
            if let Some(v) = file.lockout_minutes {
                cfg.lockout_minutes = v;
            }
            if let Some(v) = file.max_failed_logins_per_ip {
                cfg.max_failed_logins_per_ip = v;
            }
            if let Some(v) = file.login_throttle_minutes {
                cfg.login_throttle_minutes = v;
            }
            if let Some(v) = file.request_sla_minutes {
                cfg.request_sla_minutes = v;
            }
            if let Some(v) = file.tls {
                cfg.tls = v;
            }
            if let Some(v) = file.gtm_id {
                cfg.gtm_id = validate_gtm_id(v);
            }
            if let Some(v) = file.pg_bin_dir {
                cfg.pg_bin_dir = Some(PathBuf::from(v));
            }
            if let Some(v) = file.pg_port {
                if let Ok(p) = u16::try_from(v) {
                    cfg.pg_port = p;
                }
            }
            if let Some(v) = file.smtp_host {
                cfg.smtp_host = Some(v);
            }
            if let Some(v) = file.smtp_port {
                if let Ok(p) = u16::try_from(v) {
                    cfg.smtp_port = p;
                }
            }
            if let Some(v) = file.smtp_user {
                cfg.smtp_user = Some(v);
            }
            if let Some(v) = file.smtp_pass {
                cfg.smtp_pass = Some(v);
            }
            if let Some(v) = file.to_email {
                cfg.to_email = v;
            }
            if let Some(v) = file.demo_ttl_days {
                cfg.demo_ttl_days = v.max(1);
            }
            if let Some(v) = file.prospect_retention_days {
                cfg.prospect_retention_days = v.max(0);
            }
            if let Some(v) = file.public_url {
                cfg.public_url = Some(v);
            }
            if let Some(v) = file.demo_request_limit_per_ip {
                cfg.demo_request_limit_per_ip = v;
            }
            if let Some(v) = file.feedback_limit_per_ip {
                cfg.feedback_limit_per_ip = v;
            }
            if let Some(v) = file.cleanup_interval_minutes {
                cfg.cleanup_interval_minutes = v.max(1);
            }
        }

        if let Ok(v) = std::env::var("PM_DATABASE_URL") {
            cfg.database_url = v;
        }
        if let Ok(v) = std::env::var("PM_BIND") {
            cfg.bind_addr = v;
        }
        if let Ok(v) = std::env::var("PM_DATA_DIR") {
            cfg.data_dir = PathBuf::from(v);
        }
        if let Ok(v) = std::env::var("PM_TLS") {
            cfg.tls = matches!(
                v.trim().to_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            );
        }
        if let Ok(v) = std::env::var("PM_GTM_ID") {
            cfg.gtm_id = validate_gtm_id(v);
        }
        // The escape hatch the backup/embedded-db error messages promise: where
        // pg_dump/psql/initdb live when they are not next to the executable
        // and not on PATH.
        if let Ok(v) = std::env::var("PM_PG_BIN") {
            if !v.trim().is_empty() {
                cfg.pg_bin_dir = Some(PathBuf::from(v.trim()));
            }
        }
        if let Ok(v) = std::env::var("PM_PG_PORT") {
            if let Ok(p) = v.trim().parse::<u16>() {
                cfg.pg_port = p;
            }
        }
        // SMTP conventions from EntrepriseHarnessWebsite/server.js and its
        // .env.example: implicit TLS (secure) when SMTP_PORT is 465, sender
        // `"Flux Hospitalier" <SMTP_USER>`, reply-to the prospect, team inbox
        // LEAD_TO_EMAIL (default info@ubiclouder.com).
        if let Ok(v) = std::env::var("SMTP_HOST") {
            if !v.trim().is_empty() {
                cfg.smtp_host = Some(v.trim().to_owned());
            }
        }
        if let Ok(v) = std::env::var("SMTP_PORT") {
            if let Ok(p) = v.trim().parse::<u16>() {
                cfg.smtp_port = p;
            }
        }
        if let Ok(v) = std::env::var("SMTP_USER") {
            if !v.trim().is_empty() {
                cfg.smtp_user = Some(v.trim().to_owned());
            }
        }
        if let Ok(v) = std::env::var("SMTP_PASS") {
            if !v.is_empty() {
                cfg.smtp_pass = Some(v);
            }
        }
        if let Ok(v) = std::env::var("LEAD_TO_EMAIL") {
            if !v.trim().is_empty() {
                cfg.to_email = v.trim().to_owned();
            }
        }
        if let Ok(v) = std::env::var("PM_DEMO_TTL_DAYS") {
            if let Ok(n) = v.trim().parse::<i64>() {
                cfg.demo_ttl_days = n.max(1);
            }
        }
        if let Ok(v) = std::env::var("PM_PROSPECT_RETENTION_DAYS") {
            if let Ok(n) = v.trim().parse::<i64>() {
                cfg.prospect_retention_days = n.max(0);
            }
        }
        if let Ok(v) = std::env::var("PM_PUBLIC_URL") {
            let trimmed = v.trim().trim_end_matches('/');
            if !trimmed.is_empty() {
                cfg.public_url = Some(trimmed.to_owned());
            }
        }
        if let Ok(v) = std::env::var("PM_DEMO_REQUEST_LIMIT_PER_IP") {
            if let Ok(n) = v.trim().parse::<u32>() {
                cfg.demo_request_limit_per_ip = n;
            }
        }
        if let Ok(v) = std::env::var("PM_FEEDBACK_LIMIT_PER_IP") {
            if let Ok(n) = v.trim().parse::<u32>() {
                cfg.feedback_limit_per_ip = n;
            }
        }
        if let Ok(v) = std::env::var("PM_CLEANUP_INTERVAL_MINUTES") {
            if let Ok(n) = v.trim().parse::<i64>() {
                cfg.cleanup_interval_minutes = n.max(1);
            }
        }

        cfg
    }

    pub fn backups_dir(&self) -> PathBuf {
        self.data_dir.join("backups")
    }

    /// Data directory for the bundled PostgreSQL cluster.
    pub fn pg_data_dir(&self) -> PathBuf {
        self.data_dir.join("postgres")
    }

    /// The bundled cluster's superuser password.
    ///
    /// Generated once with the OS CSPRNG and kept in a file beside the data, so
    /// every run of the same installation uses the same one and the operator
    /// can read it if they need to connect by hand.
    pub fn pg_password(&self) -> String {
        let file = self.data_dir.join("db_password");
        if let Ok(existing) = std::fs::read_to_string(&file) {
            let trimmed = existing.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
        let generated = generate_password(24);
        // Best-effort persist; if the write fails we still return a usable
        // password for this run rather than taking the server down.
        let _ = std::fs::create_dir_all(&self.data_dir);
        let _ = std::fs::write(&file, generated.as_bytes());
        generated
    }

    /// Log folder. Not read yet: file logging arrives with the packaging work,
    /// where the service wrapper needs a stable place to put them.
    #[allow(dead_code)]
    pub fn logs_dir(&self) -> PathBuf {
        self.data_dir.join("logs")
    }
}

/// The folder holding the executable, so data travels with the program.
fn default_data_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Accept only a bare GTM container id: `GTM-` plus uppercase alphanumerics.
///
/// The value ends up inside the served HTML, so this is an allowlist rather
/// than escaping at the use site — anything else is dropped with a warning
/// and the shell stays clean.
fn validate_gtm_id(raw: String) -> Option<String> {
    let v = raw.trim();
    let rest = v.strip_prefix("GTM-")?;
    if (1..=12).contains(&rest.len())
        && rest
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
    {
        Some(v.to_owned())
    } else {
        tracing::warn!("ignoring invalid GTM container id, expected GTM-XXXXXXXX");
        None
    }
}

/// Generate a URL-safe random password from the OS CSPRNG.
///
/// Hex output so it never needs escaping inside the connection string.
fn generate_password(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).expect("operating system RNG unavailable");
    hex::encode(buf)
}

fn load_file_config() -> Option<FileConfig> {
    let candidate = default_data_dir().join("pm.toml");
    let text = std::fs::read_to_string(&candidate).ok()?;
    match toml_like(&text) {
        Some(cfg) => Some(cfg),
        None => {
            tracing::warn!(path = %candidate.display(), "could not parse pm.toml, using defaults");
            None
        }
    }
}

/// Minimal `key = "value"` reader.
///
/// A full TOML dependency is not worth it for a handful of flat settings, and it
/// keeps the executable small.
fn toml_like(text: &str) -> Option<FileConfig> {
    let mut map = serde_json::Map::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with('[') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim().to_owned();
        let value = value.trim().trim_matches(',');
        let value = if value.starts_with('"') || value.starts_with('\'') {
            serde_json::Value::String(value.trim_matches(|c| c == '"' || c == '\'').to_owned())
        } else if value.parse::<bool>().is_ok() {
            serde_json::Value::Bool(value.parse().unwrap())
        } else if let Ok(n) = value.parse::<i64>() {
            serde_json::Value::Number(n.into())
        } else {
            continue;
        };
        map.insert(key, value);
    }
    serde_json::from_value(serde_json::Value::Object(map)).ok()
}

/// Used by tests and the setup wizard.
#[allow(dead_code)]
pub fn write_default_config(path: &Path) -> std::io::Result<()> {
    let body = "# Flux Hospitalier server configuration\n\
               # All keys are optional; these are the defaults.\n\
               database_url = \"postgres://pm:pm-dev@localhost:5433/fluxhospitalier\"\n\
               bind_addr = \"0.0.0.0:8443\"\n\
               session_ttl_hours = 12\n\
               max_failed_logins = 8\n\
               lockout_minutes = 15\n\
               request_sla_minutes = 45\n\
               # gtm_id = \"GTM-XXXXXXXX\"  # optional Google Tag Manager id; unset loads nothing\n";
    std::fs::write(path, body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_flat_key_value_file() {
        let text = "# comment\n\
                    database_url = \"postgres://x/y\"\n\
                    bind_addr = '127.0.0.1:9000'\n\
                    session_ttl_hours = 4\n\
                    max_failed_logins = 3\n";
        let cfg = toml_like(text).unwrap();
        assert_eq!(cfg.database_url.as_deref(), Some("postgres://x/y"));
        assert_eq!(cfg.bind_addr.as_deref(), Some("127.0.0.1:9000"));
        assert_eq!(cfg.session_ttl_hours, Some(4));
        assert_eq!(cfg.max_failed_logins, Some(3));
    }

    #[test]
    fn ignores_unknown_and_malformed_lines() {
        let text = "[section]\nunknown = 1\nnonsense\nbind_addr = \"1.2.3.4:1\"\n";
        let cfg = toml_like(text).unwrap();
        assert_eq!(cfg.bind_addr.as_deref(), Some("1.2.3.4:1"));
        assert_eq!(cfg.database_url, None);
    }

    #[test]
    fn defaults_are_sane() {
        let cfg = Config::default();
        assert_eq!(cfg.session_ttl_hours, 12);
        assert!(cfg.max_failed_logins > 0);
        assert!(cfg.bind_addr.contains(':'));
        assert_eq!(cfg.gtm_id, None);
    }

    #[test]
    fn gtm_ids_are_validated_at_the_boundary() {
        assert_eq!(
            validate_gtm_id("GTM-NP4GB99M".into()).as_deref(),
            Some("GTM-NP4GB99M")
        );
        assert_eq!(
            validate_gtm_id("  GTM-ABC123  ".into()).as_deref(),
            Some("GTM-ABC123")
        );
        // Only a bare container id ever reaches the served HTML.
        assert_eq!(validate_gtm_id("\"><script>alert(1)</script>".into()), None);
        assert_eq!(validate_gtm_id("GTM-".into()), None);
        assert_eq!(validate_gtm_id("gtm-abc123".into()), None);
        assert_eq!(validate_gtm_id("UA-123456-7".into()), None);
    }

    #[test]
    fn parses_gtm_id_from_file() {
        let text = "gtm_id = \"GTM-NP4GB99M\"\n";
        let cfg = toml_like(text).unwrap();
        assert_eq!(
            validate_gtm_id(cfg.gtm_id.unwrap()).as_deref(),
            Some("GTM-NP4GB99M")
        );
    }
}
