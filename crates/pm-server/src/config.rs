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
    /// Minutes a unit has to answer a bed request before it escalates.
    pub request_sla_minutes: i64,
    /// Serve over HTTPS with the internal CA. On by default; the deployment is
    /// expected to run encrypted even on a LAN.
    pub tls: bool,
    /// Where the bundled PostgreSQL binaries live. Falls back to PATH lookup.
    pub pg_bin_dir: Option<PathBuf>,
    /// Port the bundled cluster listens on (loopback only).
    pub pg_port: u16,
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
            request_sla_minutes: 45,
            tls: true,
            pg_bin_dir: None,
            pg_port: 15433,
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
    request_sla_minutes: Option<i64>,
    tls: Option<bool>,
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
            if let Some(v) = file.request_sla_minutes {
                cfg.request_sla_minutes = v;
            }
            if let Some(v) = file.tls {
                cfg.tls = v;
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
    let body = "# Patient Management server configuration\n\
               # All keys are optional; these are the defaults.\n\
               database_url = \"postgres://pm:pm-dev@localhost:5433/fluxhospitalier\"\n\
               bind_addr = \"0.0.0.0:8443\"\n\
               session_ttl_hours = 12\n\
               max_failed_logins = 8\n\
               lockout_minutes = 15\n\
               request_sla_minutes = 45\n";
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
    }
}
