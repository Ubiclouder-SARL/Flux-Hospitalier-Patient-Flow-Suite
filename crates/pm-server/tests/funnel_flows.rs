//! Integration tests for the hosted-demo funnel, tenant routing/isolation,
//! feedback, admin exports, and the one-way production gate.
//!
//! Same contract as `user_flows.rs`: real binary, real HTTP, real Postgres,
//! skipped (pass with a printed notice) unless `PM_TEST_DATABASE_URL` points at
//! a database the harness may own. Most scenarios run on `PM_TEST_DATABASE_URL`
//! itself; the production gate runs on a sibling database named `<db>_prod`
//! that is dropped and recreated per run (the marker is irreversible, so the
//! gate needs a fresh database).

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Child, Command};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader as AsyncBufReader};
use tokio::net::TcpStream as AsyncTcpStream;
use tokio_rustls::TlsConnector;
use uuid::Uuid;

// ---------------------------------------------------------------------------
// Harness
// ---------------------------------------------------------------------------

/// Scenarios touch shared Postgres state: the production promote drops every
/// `demo_*` database in the cluster, and public throttles persist in the
/// registry database. Serialise them within this test binary.
static SERIAL: Mutex<()> = Mutex::new(());

struct Server {
    base: String,
    port: u16,
    child: Child,
}

fn test_database_url() -> String {
    std::env::var("PM_TEST_DATABASE_URL")
        .unwrap_or_else(|_| "postgres://pm:pm-dev@localhost:5433/fluxhospitalier_test".into())
}

fn db_configured_or_skip(test: &str) -> bool {
    if std::env::var("PM_TEST_DATABASE_URL").is_ok() {
        return true;
    }
    eprintln!(
        "skipping {test}: set PM_TEST_DATABASE_URL to a Postgres the harness \
         may own (e.g. postgres://pm:pm-dev@localhost:5433/fluxhospitalier_test)."
    );
    false
}

fn dbname_of(url: &str) -> String {
    url.rsplit('/')
        .next()
        .and_then(|s| s.split('?').next())
        .unwrap_or_default()
        .to_owned()
}

fn database_url_for(url: &str, dbname: &str) -> String {
    let at = url.rfind('/').expect("malformed database url");
    let query = match url.find('?') {
        Some(q) if q > at => &url[q..],
        _ => "",
    };
    format!("{}/{}{}", &url[..at], dbname, query)
}

fn maintenance_url(url: &str) -> String {
    database_url_for(url, "postgres")
}

async fn maintenance_drop(url: &str, dbname: &str) -> Result<(), String> {
    use sqlx::Connection as _;
    if dbname.is_empty()
        || !dbname
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return Err(format!("refusing database name `{dbname}`"));
    }
    let mut conn = sqlx::postgres::PgConnection::connect(&maintenance_url(url))
        .await
        .map_err(|e| format!("cannot reach the maintenance database: {e}"))?;
    let _ = sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "DROP DATABASE IF EXISTS \"{dbname}\" WITH (FORCE)"
    )))
    .execute(&mut conn)
    .await;
    Ok(())
}

async fn maintenance_drop_and_create(url: &str, dbname: &str) -> Result<(), String> {
    use sqlx::Connection as _;
    if dbname.is_empty()
        || !dbname
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return Err(format!("refusing database name `{dbname}`"));
    }
    let mut conn = sqlx::postgres::PgConnection::connect(&maintenance_url(url))
        .await
        .map_err(|e| format!("cannot reach the maintenance database: {e}"))?;
    let _ = sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "DROP DATABASE IF EXISTS \"{dbname}\" WITH (FORCE)"
    )))
    .execute(&mut conn)
    .await;
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!("CREATE DATABASE \"{dbname}\"")))
        .execute(&mut conn)
        .await
        .map_err(|e| format!("CREATE DATABASE failed: {e}"))?;
    Ok(())
}

async fn maintenance_create_db(url: &str, dbname: &str) -> Result<(), String> {
    use sqlx::Connection as _;
    if dbname.is_empty()
        || !dbname
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return Err(format!("refusing database name `{dbname}`"));
    }
    let mut conn = sqlx::postgres::PgConnection::connect(&maintenance_url(url))
        .await
        .map_err(|e| format!("cannot reach the maintenance database: {e}"))?;
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!("CREATE DATABASE \"{dbname}\"")))
        .execute(&mut conn)
        .await
        .map_err(|e| format!("CREATE DATABASE failed: {e}"))?;
    Ok(())
}

async fn ensure_database_exists(url: &str) -> Result<(), String> {
    use sqlx::Connection as _;
    let dbname = dbname_of(url);
    if dbname.is_empty()
        || !dbname
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return Err(format!("refusing database name `{dbname}`"));
    }
    let mut conn = sqlx::postgres::PgConnection::connect(&maintenance_url(url))
        .await
        .map_err(|e| format!("cannot reach the maintenance database: {e}"))?;
    let _ = sqlx::raw_sql(sqlx::AssertSqlSafe(format!("CREATE DATABASE \"{dbname}\"")))
        .execute(&mut conn)
        .await;
    sqlx::postgres::PgConnection::connect(url)
        .await
        .map_err(|e| format!("database `{dbname}` unreachable: {e}"))?;
    Ok(())
}

fn run_seed(url: &str, demo: bool, force: bool) -> Result<(), String> {
    let exe = env!("CARGO_BIN_EXE_flux-hospitalier");
    let mut cmd = Command::new(exe);
    cmd.args(["--database-url", url, "seed"]);
    if demo {
        cmd.arg("--demo");
    }
    if force {
        cmd.arg("--force");
    }
    let out = cmd.output().map_err(|e| format!("could not run seed: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "seed failed: {}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(())
}

fn run_promote(url: &str, production: bool, admin_env: Option<(&str, &str)>) -> std::process::Output {
    let exe = env!("CARGO_BIN_EXE_flux-hospitalier");
    let mut cmd = Command::new(exe);
    cmd.args(["--database-url", url, "promote"]);
    if production {
        cmd.arg("--production");
    }
    if let Some((u, p)) = admin_env {
        cmd.env("PM_ADMIN_USERNAME", u);
        cmd.env("PM_ADMIN_PASSWORD", p);
    }
    cmd.output().expect("could not run promote")
}

fn wait_for_health(base: &str, log_path: &std::path::Path) -> Result<(), String> {
    let agent = ureq::AgentBuilder::new()
        .timeout_read(Duration::from_secs(2))
        .build();
    let deadline = Instant::now() + Duration::from_secs(90);
    while Instant::now() < deadline {
        if agent.get(&format!("{base}/health")).call().is_ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    let mut log = String::new();
    if let Ok(mut f) = std::fs::File::open(log_path) {
        let _ = f.read_to_string(&mut log);
    }
    Err(format!("server never answered /health within 90s. Log:\n{log}"))
}

impl Server {
    /// Kill and reap the test server so no stray process or tenant pool lives on.
    fn stop(mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

async fn spawn_server(url: &str) -> Server {
    spawn_server_with_env(url, &[]).await
}

async fn spawn_server_with_env(url: &str, extra_env: &[(&str, &str)]) -> Server {
    let exe = env!("CARGO_BIN_EXE_flux-hospitalier");
    let listener = TcpListener::bind("127.0.0.1:0").expect("free port");
    let port = listener.local_addr().expect("local addr").port();
    drop(listener);

    let tag = format!("pm-funnelflows-{port}-{}", std::process::id());
    let data_dir = std::env::temp_dir().join(&tag);
    std::fs::create_dir_all(&data_dir).expect("data dir");
    let log_path = std::env::temp_dir().join(format!("{tag}.log"));
    let log_file = std::fs::File::create(&log_path).expect("log file");
    let err_file = log_file.try_clone().expect("log clone");

    let mut cmd = Command::new(exe);
    cmd.arg("--database-url")
        .arg(url)
        .arg("--bind")
        .arg(format!("127.0.0.1:{port}"))
        .args(["serve", "--http"])
        .env("PM_DATA_DIR", &data_dir)
        // Inherited SMTP configuration would turn the "SMTP unconfigured"
        // scenarios into real sends; clear it before applying test-specific env.
        .env_remove("SMTP_HOST")
        .env_remove("SMTP_PORT")
        .env_remove("SMTP_USER")
        .env_remove("SMTP_PASS")
        .env_remove("LEAD_TO_EMAIL")
        .env_remove("PM_DEMO_REQUEST_LIMIT_PER_IP")
        .env_remove("PM_FEEDBACK_LIMIT_PER_IP")
        .env_remove("PM_PUBLIC_URL");
    for (k, v) in extra_env {
        cmd.env(k, v);
    }
    let child = cmd
        .stdout(std::process::Stdio::from(log_file))
        .stderr(std::process::Stdio::from(err_file))
        .spawn()
        .expect("spawn server");

    let base = format!("http://127.0.0.1:{port}");
    wait_for_health(&base, &log_path)
        .unwrap_or_else(|e| panic!("funnel harness could not start: {e}"));
    Server { base, port, child }
}

// ---------------------------------------------------------------------------
// Tiny HTTP client
// ---------------------------------------------------------------------------

struct Resp {
    status: u16,
    body: Value,
    raw: String,
    content_type: String,
    set_cookie: Vec<String>,
}

#[derive(Clone)]
struct Api {
    agent: ureq::Agent,
    base: String,
    token: Option<String>,
    extra: Vec<(String, String)>,
}

impl Api {
    fn anonymous(base: &str) -> Self {
        Self {
            agent: ureq::AgentBuilder::new()
                .timeout_read(Duration::from_secs(120))
                .timeout_write(Duration::from_secs(10))
                .build(),
            base: base.to_owned(),
            token: None,
            extra: Vec::new(),
        }
    }

    fn with_token(&self, token: &str) -> Self {
        let mut s = self.clone();
        s.token = Some(token.to_owned());
        s
    }

    fn with_header(&self, name: &str, value: &str) -> Self {
        let mut s = self.clone();
        s.extra.push((name.to_owned(), value.to_owned()));
        s
    }

    fn request(&self, method: &str, path: &str, body: Option<Value>) -> Resp {
        let url = format!("{}{}", self.base, path);
        let mut req = self.agent.request(method, &url);
        if let Some(t) = &self.token {
            req = req.set("authorization", &format!("Bearer {t}"));
        }
        for (k, v) in &self.extra {
            req = req.set(k, v);
        }
        let sent = match body {
            Some(v) => req
                .set("content-type", "application/json")
                .send_string(&v.to_string()),
            None => req.send_string(""),
        };
        let (status, resp) = match sent {
            Ok(resp) => (resp.status() as u16, resp),
            Err(ureq::Error::Status(code, resp)) => (code as u16, resp),
            Err(other) => panic!("HTTP {method} {url} failed: {other}"),
        };
        let content_type = resp.header("content-type").unwrap_or("").to_owned();
        let set_cookie = resp
            .all("set-cookie")
            .into_iter()
            .map(str::to_owned)
            .collect();
        let mut raw = String::new();
        let _ = resp.into_reader().read_to_string(&mut raw);
        let body = serde_json::from_str(&raw).unwrap_or(Value::Null);
        Resp {
            status,
            body,
            raw,
            content_type,
            set_cookie,
        }
    }

    fn get(&self, path: &str) -> Resp {
        self.request("GET", path, None)
    }
    fn post(&self, path: &str, body: Value) -> Resp {
        self.request("POST", path, Some(body))
    }
    fn post_empty(&self, path: &str) -> Resp {
        self.request("POST", path, None)
    }
    fn put(&self, path: &str, body: Value) -> Resp {
        self.request("PUT", path, Some(body))
    }

    fn login(&self, username: &str, password: &str) -> Api {
        let r = self.post(
            "/api/auth/login",
            json!({ "username": username, "password": password }),
        );
        assert_eq!(r.status, 200, "login({username}) failed: {}", r.raw);
        let token = r.body["token"]
            .as_str()
            .expect("login response carries a token")
            .to_owned();
        self.with_token(&token)
    }
}

async fn pool_for(url: &str) -> PgPool {
    PgPoolOptions::new()
        .max_connections(2)
        .acquire_timeout(Duration::from_secs(10))
        .connect(url)
        .await
        .expect("database unreachable")
}

fn ws_handshake_status(port: u16, path: &str, extra_headers: &[(String, String)]) -> u16 {
    let mut s = TcpStream::connect(("127.0.0.1", port)).expect("server is up");
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let mut req = format!(
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nUpgrade: websocket\r\n\
         Connection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
         Sec-WebSocket-Version: 13\r\n"
    );
    for (k, v) in extra_headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str("\r\n");
    s.write_all(req.as_bytes()).unwrap();
    let mut buf = [0u8; 256];
    let n = s.read(&mut buf).expect("handshake response");
    let line = String::from_utf8_lossy(&buf[..n]).to_owned();
    let status_word = line.split_whitespace().nth(1).unwrap_or_default();
    status_word.parse().unwrap_or(0)
}

// ---------------------------------------------------------------------------
// Minimal plaintext SMTP sink for the credential-email success path
// ---------------------------------------------------------------------------

/// A tiny SMTP server that accepts unauthenticated plain submissions on a
/// random port (not 465/587, so the client uses its plain transport) and keeps
/// the DATA payloads so the test can inspect headers and bodies.
struct MockSmtp {
    port: u16,
    messages: Arc<Mutex<Vec<String>>>,
    stop: Arc<AtomicBool>,
    join: Option<std::thread::JoinHandle<()>>,
}

impl MockSmtp {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("mock SMTP port");
        let port = listener.local_addr().expect("mock SMTP addr").port();
        listener.set_nonblocking(true).expect("nonblocking listener");
        let messages = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let shared = messages.clone();
        let flag = stop.clone();
        let join = std::thread::spawn(move || {
            while !flag.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(15)));
                        handle_smtp_connection(stream, &shared);
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(5)),
                }
            }
        });
        Self {
            port,
            messages,
            stop,
            join: Some(join),
        }
    }

    fn received(&self) -> Vec<String> {
        self.messages.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }

    fn stop(mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

fn handle_smtp_connection(stream: TcpStream, messages: &Arc<Mutex<Vec<String>>>) {
    let mut reader = BufReader::new(stream.try_clone().expect("clone SMTP stream"));
    let mut writer = stream;
    let mut reply = |line: &str| {
        let _ = writer.write_all(line.as_bytes());
    };
    reply("220 mock.local ESMTP\r\n");
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            break;
        }
        let cmd = line.trim_end_matches(['\r', '\n']);
        let upper = cmd.to_ascii_uppercase();
        if upper.starts_with("EHLO") || upper.starts_with("HELO") {
            reply("250-mock.local\r\n250 SIZE 1048576\r\n");
        } else if upper.starts_with("MAIL FROM")
            || upper.starts_with("RCPT TO")
            || upper.starts_with("RSET")
            || upper.starts_with("NOOP")
        {
            reply("250 OK\r\n");
        } else if upper == "DATA" {
            reply("354 End data with <CR><LF>.<CR><LF>\r\n");
            let mut data = String::new();
            loop {
                let mut dl = String::new();
                if reader.read_line(&mut dl).unwrap_or(0) == 0 {
                    break;
                }
                if dl.trim_end_matches(['\r', '\n']) == "." {
                    break;
                }
                data.push_str(&dl);
            }
            messages
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .push(data);
            reply("250 OK queued\r\n");
        } else if upper == "QUIT" {
            reply("221 Bye\r\n");
            break;
        } else {
            reply("250 OK\r\n");
        }
    }
}

/// Split an SMTP DATA payload into its header block and body. Strips the
/// quoted-printable soft line breaks lettre inserts for long lines, so body
/// assertions can look for whole phrases and URLs.
fn message_parts(raw: &str) -> (String, String) {
    let (headers, body) = match raw.split_once("\r\n\r\n") {
        Some(pair) => pair,
        None => match raw.split_once("\n\n") {
            Some(pair) => pair,
            None => (raw, ""),
        },
    };
    let plain = body.replace("=\r\n", "").replace("=\n", "");
    (headers.to_owned(), plain)
}

// ---------------------------------------------------------------------------
// Minimal IMAP/TLS reader for the real-mailbox scenario
// ---------------------------------------------------------------------------

/// Decode quoted-printable text: `=XX` escapes and `=` soft line breaks.
fn decode_quoted_printable(raw: &[u8]) -> String {
    let mut out = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'=' {
            if i + 2 < raw.len() && raw[i + 1] == b'\r' && raw[i + 2] == b'\n' {
                i += 3;
                continue;
            }
            if i + 1 < raw.len() && raw[i + 1] == b'\n' {
                i += 2;
                continue;
            }
            let hex = |b: u8| -> Option<u8> {
                match b {
                    b'0'..=b'9' => Some(b - b'0'),
                    b'A'..=b'F' => Some(b - b'A' + 10),
                    b'a'..=b'f' => Some(b - b'a' + 10),
                    _ => None,
                }
            };
            if i + 2 < raw.len() {
                if let (Some(h), Some(l)) = (hex(raw[i + 1]), hex(raw[i + 2])) {
                    out.push((h << 4) | l);
                    i += 3;
                    continue;
                }
            }
            out.push(b'=');
            i += 1;
        } else {
            out.push(raw[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn imap_quote(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for c in value.chars() {
        if c == '"' || c == '\\' {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

/// Length of the trailing `{N}` literal marker on an IMAP response line.
fn trailing_literal_len(line: &str) -> Option<usize> {
    let trimmed = line.trim_end();
    if !trimmed.ends_with('}') {
        return None;
    }
    let start = trimmed.rfind('{')?;
    trimmed[start + 1..trimmed.len() - 1].parse::<usize>().ok()
}

struct ImapReply {
    lines: Vec<String>,
    literal: Option<Vec<u8>>,
}

struct ImapConn {
    reader: AsyncBufReader<tokio_rustls::client::TlsStream<AsyncTcpStream>>,
    next_tag: u32,
}

impl ImapConn {
    async fn connect(host: &str, port: u16) -> Result<Self, String> {
        let loaded = rustls_native_certs::load_native_certs();
        let mut roots = rustls::RootCertStore::empty();
        let mut added = 0usize;
        for cert in loaded.certs {
            if roots.add(cert).is_ok() {
                added += 1;
            }
        }
        if added == 0 {
            return Err("no system TLS trust anchors could be loaded for IMAP".into());
        }
        let config = rustls::ClientConfig::builder_with_provider(
            rustls::crypto::ring::default_provider().into(),
        )
        .with_safe_default_protocol_versions()
        .map_err(|e| format!("IMAP TLS protocol versions: {e}"))?
        .with_root_certificates(roots)
        .with_no_client_auth();
        let connector = TlsConnector::from(Arc::new(config));
        let tcp = AsyncTcpStream::connect((host, port))
            .await
            .map_err(|e| format!("IMAP connect {host}:{port}: {e}"))?;
        let name = rustls::pki_types::ServerName::try_from(host.to_owned())
            .map_err(|e| format!("IMAP TLS server name `{host}`: {e}"))?;
        let stream = connector
            .connect(name, tcp)
            .await
            .map_err(|e| format!("IMAP TLS handshake {host}:{port}: {e}"))?;
        let mut reader = AsyncBufReader::new(stream);
        let mut greeting = String::new();
        let n = reader
            .read_line(&mut greeting)
            .await
            .map_err(|e| format!("IMAP greeting read: {e}"))?;
        if n == 0 {
            return Err("IMAP server closed before greeting".into());
        }
        if !greeting.trim_start().starts_with("* OK") {
            return Err(format!("IMAP greeting not OK: {}", greeting.trim()));
        }
        Ok(ImapConn { reader, next_tag: 1 })
    }

    async fn command(&mut self, cmd: &str) -> Result<ImapReply, String> {
        let tag = format!("i{}", self.next_tag);
        self.next_tag += 1;
        let wire = format!("{tag} {cmd}\r\n");
        {
            let stream = self.reader.get_mut();
            stream
                .write_all(wire.as_bytes())
                .await
                .map_err(|e| format!("IMAP write `{cmd}`: {e}"))?;
            stream.flush().await.map_err(|e| format!("IMAP flush: {e}"))?;
        }
        let mut lines = Vec::new();
        let mut literal = None;
        loop {
            let mut line = String::new();
            let n = self
                .reader
                .read_line(&mut line)
                .await
                .map_err(|e| format!("IMAP read `{cmd}`: {e}"))?;
            if n == 0 {
                return Err(format!("IMAP connection closed during `{cmd}`"));
            }
            let trimmed = line.trim_end_matches('\r').trim_end_matches('\n').to_owned();
            if trimmed.starts_with(&tag) {
                let ok = trimmed.starts_with(&format!("{tag} OK"));
                lines.push(trimmed);
                if !ok {
                    return Err(format!(
                        "IMAP command `{cmd}` failed: {}",
                        lines.last().unwrap_or(&String::new())
                    ));
                }
                break;
            }
            if let Some(len) = trailing_literal_len(&trimmed) {
                let mut data = vec![0u8; len];
                self.reader
                    .read_exact(&mut data)
                    .await
                    .map_err(|e| format!("IMAP literal read `{cmd}`: {e}"))?;
                literal = Some(data);
                let mut tail = String::new();
                let _ = self
                    .reader
                    .read_line(&mut tail)
                    .await
                    .map_err(|e| format!("IMAP literal tail read `{cmd}`: {e}"))?;
                lines.push(trimmed);
            } else {
                lines.push(trimmed);
            }
        }
        Ok(ImapReply { lines, literal })
    }

    async fn login(&mut self, user: &str, pass: &str) -> Result<(), String> {
        let cmd = format!("LOGIN {} {}", imap_quote(user), imap_quote(pass));
        self.command(&cmd).await.map(|_| ())
    }

    async fn uidnext(&mut self) -> Result<u64, String> {
        let reply = self.command("SELECT INBOX").await?;
        for line in &reply.lines {
            if let Some(pos) = line.find("[UIDNEXT ") {
                let token = line[pos + 9..].split_whitespace().next().unwrap_or("");
                if let Ok(n) = token.trim_end_matches(']').parse::<u64>() {
                    return Ok(n);
                }
            }
        }
        Err(format!(
            "SELECT INBOX did not report UIDNEXT: {:?}",
            reply.lines
        ))
    }

    async fn fetch_text(&mut self, uid: u64) -> Result<Option<Vec<u8>>, String> {
        let reply = self
            .command(&format!("UID FETCH {uid} BODY.PEEK[TEXT]"))
            .await?;
        Ok(reply.literal)
    }

    async fn logout(&mut self) -> Result<(), String> {
        self.command("LOGOUT").await.map(|_| ())
    }
}

fn env_nonempty(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
}

// ---------------------------------------------------------------------------
// Scenario: demo request → tenant → isolation → feedback → admin → CSV → WS
// ---------------------------------------------------------------------------

#[tokio::test]
async fn funnel_provisions_a_tenant_and_keeps_hospitals_isolated() {
    if !db_configured_or_skip("funnel_provisions_a_tenant_and_keeps_hospitals_isolated") {
        return;
    }
    let _guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let url = test_database_url();
    ensure_database_exists(&url)
        .await
        .expect("test database");
    run_seed(&url, true, true).expect("seed --demo --force");
    let main_pool = pool_for(&url).await;
    // Public throttles are persistent now: a leftover window from an earlier
    // run (or another scenario on this shared database) would refuse this run's
    // first request. Scenarios are serialised, so starting clean is safe.
    sqlx::query("DELETE FROM funnel_rate_windows")
        .execute(&main_pool)
        .await
        .expect("clear funnel throttle windows");
    let srv = spawn_server(&url).await;
    let base = srv.base.clone();
    let port = srv.port;

    let anon = Api::anonymous(&base);
    let status = anon.get("/api/funnel-status");
    assert_eq!(status.status, 200, "{}", status.raw);
    assert_eq!(status.body["demo_requests"], true);
    assert_eq!(status.body["feedback"], true);
    assert_eq!(status.body["production"], false);
    assert!(
        status.body["hospital_name"].is_string(),
        "funnel-status exposes the hospital name: {}",
        status.raw
    );

    // Validation: free-mail and malformed addresses are refused before any
    // prospect row or tenant database exists.
    let free = anon.post(
        "/api/demo-request",
        json!({ "hospital_name": "Clinique Test", "email": "person@gmail.com" }),
    );
    assert_eq!(free.status, 400, "{}", free.raw);
    assert!(
        free.raw.contains("professional email"),
        "free-mail refusal message: {}",
        free.raw
    );
    let bad = anon.post(
        "/api/demo-request",
        json!({ "hospital_name": "Clinique Test", "email": "not-an-email@x" }),
    );
    assert_eq!(bad.status, 400, "{}", bad.raw);

    // A valid request, with a unique hospital name so a leftover tenant database
    // from an earlier run cannot collide with this one.
    let suffix = Uuid::now_v7().simple().to_string()[..8].to_owned();
    let hospital = format!("Clinique Funnel Test {suffix}");
    let email = format!("direction@clinique-funnel-{suffix}.lu");
    let r = anon.post(
        "/api/demo-request",
        json!({ "hospital_name": hospital, "email": email, "locale": "fr" }),
    );
    assert_eq!(r.status, 200, "demo request failed: {}", r.raw);
    let slug = r.body["slug"].as_str().expect("slug").to_owned();
    assert!(
        slug.starts_with("clinique-funnel-test"),
        "unexpected slug {slug}"
    );
    let demo_url = r.body["demo_url"].as_str().expect("demo_url").to_owned();
    assert!(demo_url.ends_with(&format!("/t/{slug}/")), "{demo_url}");
    assert_eq!(r.body["email_sent"], false);
    assert!(r.body["expires_at"].is_string());

    let prospect: (String, Option<String>, Option<String>) = sqlx::query_as(
        "SELECT status, email_error, notify_error FROM prospects WHERE slug = $1",
    )
    .bind(&slug)
    .fetch_one(&main_pool)
    .await
    .expect("prospect row persisted");
    assert_eq!(prospect.0, "provisioned");
    assert!(
        prospect.1.as_deref().unwrap_or("").contains("SMTP is not configured"),
        "email_error records missing SMTP: {:?}",
        prospect.1
    );
    assert!(
        prospect.2.as_deref().unwrap_or("").contains("SMTP is not configured"),
        "notify_error records missing SMTP: {:?}",
        prospect.2
    );

    let tenant_db = format!("demo_{slug}");
    let db_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_database WHERE datname = $1",
    )
    .bind(&tenant_db)
    .fetch_one(&main_pool)
    .await
    .unwrap();
    assert_eq!(db_count, 1, "tenant database {tenant_db} was created");

    // The generated passwords are not stored server-side, so the test cannot
    // know them. It copies the known main-demo viewer hash onto the tenant's
    // viewer account purely as a fixture, then logs in through the real tenant
    // HTTP surface — routing, cookie scope and isolation are what is asserted.
    let viewer_hash: String =
        sqlx::query_scalar("SELECT password_hash FROM users WHERE username = 'demo-viewer'")
            .fetch_one(&main_pool)
            .await
            .unwrap();
    let tenant_url = database_url_for(&url, &tenant_db);
    let tenant_pool = pool_for(&tenant_url).await;
    let viewer_username = format!("{slug}-viewer");
    let updated = sqlx::query("UPDATE users SET password_hash = $1 WHERE username = $2")
        .bind(&viewer_hash)
        .bind(&viewer_username)
        .execute(&tenant_pool)
        .await
        .unwrap();
    assert_eq!(updated.rows_affected(), 1, "tenant viewer account exists");

    let login_path = format!("/t/{slug}/api/auth/login");
    let tresp = anon.post(
        &login_path,
        json!({ "username": viewer_username, "password": "viewer-libre-2026" }),
    );
    assert_eq!(tresp.status, 200, "tenant login failed: {}", tresp.raw);
    let tenant_token = tresp.body["token"].as_str().expect("tenant token").to_owned();
    let tenant_csrf = tresp.body["csrf_token"].as_str().expect("csrf").to_owned();
    let cookie_line = tresp
        .set_cookie
        .iter()
        .find(|c| c.starts_with(&format!("pm_session_{slug}=")))
        .expect("tenant cookie named after the slug");
    assert!(
        cookie_line.contains(&format!("Path=/t/{slug}/")),
        "tenant cookie is path-scoped: {cookie_line}"
    );
    assert!(cookie_line.contains("HttpOnly"), "{cookie_line}");
    let cookie_header = cookie_line.split(';').next().unwrap().to_owned();

    let tenant_api = anon.with_token(&tenant_token);
    let me = tenant_api.get(&format!("/t/{slug}/api/auth/me"));
    assert_eq!(me.status, 200, "{}", me.raw);
    assert_eq!(me.body["username"], viewer_username);

    // The tenant session is in the tenant database only: presenting its token
    // to the main instance must not authenticate.
    let main_me = anon.with_token(&tenant_token).get("/api/auth/me");
    assert_eq!(main_me.status, 401, "tenant token leaked onto main: {}", main_me.raw);

    // A main-instance demo account cannot log into a tenant, even with its
    // public password.
    let cross = anon.post(
        &login_path,
        json!({ "username": "demo-viewer", "password": "viewer-libre-2026" }),
    );
    assert_eq!(cross.status, 401, "{}", cross.raw);

    let tstatus = tenant_api.get(&format!("/t/{slug}/api/funnel-status"));
    assert_eq!(tstatus.status, 200, "{}", tstatus.raw);
    assert_eq!(tstatus.body["demo_requests"], false);
    assert_eq!(tstatus.body["feedback"], true);
    assert_eq!(tstatus.body["production"], false);
    assert_eq!(tstatus.body["hospital_name"], hospital);

    // A tenant is already a demo: requesting another demo and reading the
    // registry are absent from its router.
    let tdemo = tenant_api.post(
        &format!("/t/{slug}/api/demo-request"),
        json!({ "hospital_name": hospital, "email": email }),
    );
    assert_eq!(tdemo.status, 404, "{}", tdemo.raw);
    let tprospects = tenant_api.get(&format!("/t/{slug}/api/admin/prospects"));
    assert_eq!(tprospects.status, 404, "{}", tprospects.raw);

    // Feedback inside the signed-in tenant app posts `source: "app"`, but the
    // registry must record it as a demo message tagged with the tenant slug.
    // Messages carry this run's suffix so rows left by earlier runs cannot be
    // mistaken for the ones this test just posted.
    let tenant_message = format!("Tenant feedback test message {suffix}");
    let tfeedback = tenant_api.post(
        &format!("/t/{slug}/api/feedback"),
        json!({
            "category": "comment",
            "message": tenant_message,
            "hospital_name": hospital,
            "email": email,
            "source": "app"
        }),
    );
    assert_eq!(tfeedback.status, 200, "{}", tfeedback.raw);
    let fb: (String, Option<String>, Option<String>) = sqlx::query_as(
        "SELECT source, tenant_slug, hospital_name FROM feedback WHERE message = $1",
    )
    .bind(&tenant_message)
    .fetch_one(&main_pool)
    .await
    .unwrap();
    assert_eq!(fb.0, "demo");
    assert_eq!(fb.1.as_deref(), Some(slug.as_str()));
    assert_eq!(fb.2.as_deref(), Some(hospital.as_str()));

    // WebSocket: a fresh ticket + tenant cookie upgrades on the tenant path.
    let ticket = tenant_api
        .with_header("x-csrf-token", &tenant_csrf)
        .post_empty(&format!("/t/{slug}/api/auth/ws-ticket"));
    assert_eq!(ticket.status, 200, "ws ticket failed: {}", ticket.raw);
    let ticket_str = ticket.body["ticket"].as_str().expect("ticket").to_owned();
    let ws_status = ws_handshake_status(
        port,
        &format!("/t/{slug}/ws?ticket={ticket_str}"),
        &[("Cookie".to_owned(), cookie_header.clone())],
    );
    assert_eq!(ws_status, 101, "tenant WebSocket did not upgrade");

    // Feedback from the main login screen keeps its own source and no tenant.
    let main_message = format!("Main feedback test message {suffix}");
    let mfeedback = anon.post(
        "/api/feedback",
        json!({
            "category": "improvement",
            "message": main_message,
            "source": "login"
        }),
    );
    assert_eq!(mfeedback.status, 200, "{}", mfeedback.raw);
    let mfb: (String, Option<String>) = sqlx::query_as(
        "SELECT source, tenant_slug FROM feedback WHERE message = $1",
    )
    .bind(&main_message)
    .fetch_one(&main_pool)
    .await
    .unwrap();
    assert_eq!(mfb.0, "login");
    assert_eq!(mfb.1, None);

    // Admin registry: anonymous refused, admin lists/updates/exports both tables.
    let anon_prospects = anon.get("/api/admin/prospects");
    assert_eq!(anon_prospects.status, 401, "{}", anon_prospects.raw);
    let admin = anon.login("demo-admin", "admin-libre-2026");

    let prospects = admin.get("/api/admin/prospects");
    assert_eq!(prospects.status, 200, "{}", prospects.raw);
    let list = prospects.body.as_array().expect("prospects array");
    let row = list
        .iter()
        .find(|p| p["slug"].as_str() == Some(slug.as_str()))
        .unwrap_or_else(|| panic!("prospect {slug} missing from registry"));
    let pid = row["id"].as_str().expect("prospect id");
    let pupdate = admin.put(
        &format!("/api/admin/prospects/{pid}/status"),
        json!({ "status": "qualified", "notes": "funnel integration test" }),
    );
    assert_eq!(pupdate.status, 200, "{}", pupdate.raw);

    // Resend repairs a failed credential email by rotating every tenant password.
    // The SMTP server is unconfigured here, so the send fails again and is
    // recorded — but the rotation happened, and the old fixture password no
    // longer opens the tenant.
    let resend = admin.post(
        &format!("/api/admin/prospects/{pid}/resend"),
        json!({}),
    );
    assert_eq!(resend.status, 200, "{}", resend.raw);
    assert_eq!(resend.body["email_sent"], false);
    assert!(
        resend.body["error"]
            .as_str()
            .unwrap_or("")
            .contains("SMTP is not configured"),
        "resend error recorded: {}",
        resend.raw
    );
    let old_login = anon.post(
        &login_path,
        json!({ "username": viewer_username, "password": "viewer-libre-2026" }),
    );
    assert_eq!(
        old_login.status, 401,
        "old password survived credential rotation: {}",
        old_login.raw
    );

    // Resend refusals: an already delivered email, an expired demo, a demo that
    // was never provisioned, a malformed slug, and an unknown prospect id must
    // all be refused before any tenant password is rotated.
    let refusal_email = format!("resend-refusal-{suffix}@clinique.lu");
    let refusal_ids = [Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4()];
    let refusal_slugs = [
        format!("resend-emailed-{suffix}"),
        format!("resend-expired-{suffix}"),
        format!("resend-unprovisioned-{suffix}"),
        format!("bad slug {suffix}"),
    ];
    let inserts = [
        "INSERT INTO prospects (id,hospital_name,email,slug,locale,status,demo_expires_at,email_sent)
         VALUES ($1,$2,$3,$4,'fr','emailed', now() + interval '2 days', true)",
        "INSERT INTO prospects (id,hospital_name,email,slug,locale,status,demo_expires_at,email_sent)
         VALUES ($1,$2,$3,$4,'fr','expired', now() - interval '1 day', false)",
        "INSERT INTO prospects (id,hospital_name,email,slug,locale,status,demo_expires_at,email_sent)
         VALUES ($1,$2,$3,$4,'fr','new', NULL, false)",
        "INSERT INTO prospects (id,hospital_name,email,slug,locale,status,demo_expires_at,email_sent)
         VALUES ($1,$2,$3,$4,'fr','new', NULL, false)",
    ];
    for ((sql, id), rslug) in inserts.iter().zip(refusal_ids.iter()).zip(refusal_slugs.iter()) {
        sqlx::query(*sql)
            .bind(id)
            .bind(&hospital)
            .bind(&refusal_email)
            .bind(rslug)
            .execute(&main_pool)
            .await
            .expect("insert resend refusal prospect");
    }
    let refused_emailed = admin.post(
        &format!("/api/admin/prospects/{}/resend", refusal_ids[0]),
        json!({}),
    );
    assert_eq!(refused_emailed.status, 400, "{}", refused_emailed.raw);
    assert!(
        refused_emailed.raw.contains("already emailed"),
        "already-emailed refusal: {}",
        refused_emailed.raw
    );
    let refused_expired = admin.post(
        &format!("/api/admin/prospects/{}/resend", refusal_ids[1]),
        json!({}),
    );
    assert_eq!(refused_expired.status, 400, "{}", refused_expired.raw);
    assert!(
        refused_expired.raw.contains("expired"),
        "expired refusal: {}",
        refused_expired.raw
    );
    let refused_unprovisioned = admin.post(
        &format!("/api/admin/prospects/{}/resend", refusal_ids[2]),
        json!({}),
    );
    assert_eq!(refused_unprovisioned.status, 400, "{}", refused_unprovisioned.raw);
    assert!(
        refused_unprovisioned.raw.contains("never provisioned"),
        "unprovisioned refusal: {}",
        refused_unprovisioned.raw
    );
    let refused_slug = admin.post(
        &format!("/api/admin/prospects/{}/resend", refusal_ids[3]),
        json!({}),
    );
    assert_eq!(refused_slug.status, 400, "{}", refused_slug.raw);
    assert!(
        refused_slug.raw.contains("valid demo slug"),
        "invalid-slug refusal: {}",
        refused_slug.raw
    );
    let refused_unknown = admin.post(
        &format!("/api/admin/prospects/{}/resend", Uuid::new_v4()),
        json!({}),
    );
    assert_eq!(refused_unknown.status, 404, "{}", refused_unknown.raw);
    let emailed_still: bool = sqlx::query_scalar(
        "SELECT email_sent FROM prospects WHERE id = $1",
    )
    .bind(refusal_ids[0])
    .fetch_one(&main_pool)
    .await
    .unwrap();
    assert!(emailed_still, "refusal must not alter email_sent");

    let pexport = admin.get("/api/admin/prospects/export");
    assert_eq!(pexport.status, 200, "{}", pexport.raw);
    assert!(pexport.content_type.starts_with("text/csv"), "{}", pexport.content_type);
    assert!(pexport.raw.contains("hospital_name,email,slug"));
    assert!(pexport.raw.contains(&hospital));
    assert!(pexport.raw.contains(&slug));
    assert!(
        !pexport.raw.contains("viewer-libre-2026"),
        "export must not carry credentials"
    );

    let feedback = admin.get("/api/admin/feedback");
    assert_eq!(feedback.status, 200, "{}", feedback.raw);
    let flist = feedback.body.as_array().expect("feedback array");
    let trow = flist
        .iter()
        .find(|f| f["message"].as_str() == Some(tenant_message.as_str()))
        .expect("tenant feedback in registry");
    assert_eq!(trow["source"], "demo");
    assert_eq!(trow["tenant_slug"], slug);
    let fid = trow["id"].as_str().expect("feedback id");
    let fupdate = admin.put(
        &format!("/api/admin/feedback/{fid}/status"),
        json!({ "status": "reviewed", "note": "checked" }),
    );
    assert_eq!(fupdate.status, 200, "{}", fupdate.raw);

    let fexport = admin.get("/api/admin/feedback/export");
    assert_eq!(fexport.status, 200, "{}", fexport.raw);
    assert!(fexport.content_type.starts_with("text/csv"));
    assert!(fexport.raw.contains("category,message,hospital_name"));
    assert!(fexport.raw.contains(&tenant_message));
    assert!(fexport.raw.contains(&main_message));
    assert!(fexport.raw.contains(&slug));

    // Expired/unknown tenant links land on a readable HTML page, not JSON.
    let gone = anon.get(&format!("/t/no-such-tenant-{suffix}/"));
    assert_eq!(gone.status, 404, "{}", gone.raw);
    assert!(gone.content_type.starts_with("text/html"), "{}", gone.content_type);
    assert!(gone.raw.contains("Démonstration"), "{}", gone.raw);

    // Teardown: stop the server so its tenant pool closes, then drop the tenant
    // database this run provisioned and delete the rows the run added. Earlier
    // runs left a tenant database behind for every suffix; nothing accumulates.
    srv.stop();
    maintenance_drop(&url, &tenant_db)
        .await
        .expect("drop tenant test database");
    sqlx::query("DELETE FROM prospects WHERE slug = $1")
        .bind(&slug)
        .execute(&main_pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM feedback WHERE message = $1 OR message = $2")
        .bind(&tenant_message)
        .bind(&main_message)
        .execute(&main_pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM prospects WHERE email = $1")
        .bind(&refusal_email)
        .execute(&main_pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM funnel_rate_windows")
        .execute(&main_pool)
        .await
        .unwrap();
}

// ---------------------------------------------------------------------------
// Scenario: successful credential email, conventions, locale, resend refusal
// ---------------------------------------------------------------------------

#[tokio::test]
async fn credential_email_uses_smtp_conventions_and_persists_delivery() {
    if !db_configured_or_skip("credential_email_uses_smtp_conventions_and_persists_delivery") {
        return;
    }
    let _guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let url = test_database_url();
    ensure_database_exists(&url)
        .await
        .expect("test database");
    run_seed(&url, true, true).expect("seed --demo --force");
    let main_pool = pool_for(&url).await;
    sqlx::query("DELETE FROM funnel_rate_windows")
        .execute(&main_pool)
        .await
        .expect("clear funnel throttle windows");

    let smtp = MockSmtp::start();
    let smtp_port = smtp.port.to_string();
    let srv = spawn_server_with_env(
        &url,
        &[
            ("SMTP_HOST", "127.0.0.1"),
            ("SMTP_PORT", smtp_port.as_str()),
            ("SMTP_USER", "bot@ubiclouder.com"),
            ("SMTP_PASS", ""),
            ("LEAD_TO_EMAIL", "team@ubiclouder.com"),
        ],
    )
    .await;
    let base = srv.base.clone();

    let anon = Api::anonymous(&base);
    let suffix = Uuid::now_v7().simple().to_string()[..8].to_owned();
    let hospital = format!("Mock SMTP Clinic {suffix}");
    let email = format!("direction@mock-clinic-{suffix}.lu");
    let r = anon.post(
        "/api/demo-request",
        json!({ "hospital_name": hospital, "email": email, "locale": "en" }),
    );
    assert_eq!(r.status, 200, "demo request failed: {}", r.raw);
    assert_eq!(r.body["email_sent"], true, "{}", r.raw);
    let slug = r.body["slug"].as_str().expect("slug").to_owned();
    let demo_url = r.body["demo_url"].as_str().expect("demo_url").to_owned();
    assert!(demo_url.ends_with(&format!("/t/{slug}/")), "{demo_url}");

    // Both messages were sent before the HTTP response: the prospect email and
    // the team notification.
    let messages = smtp.received();
    assert_eq!(messages.len(), 2, "expected prospect + team emails");
    let team_index = messages
        .iter()
        .position(|m| {
            message_parts(m).0.to_ascii_lowercase().contains("team@ubiclouder.com")
        })
        .expect("team notification addressed to LEAD_TO_EMAIL");
    let team_msg = &messages[team_index];
    let prospect_msg = &messages[1 - team_index];

    let (pheaders, pbody) = message_parts(prospect_msg);
    let ph = pheaders.to_ascii_lowercase();
    assert!(ph.contains("from:"), "prospect headers: {pheaders}");
    assert!(
        ph.contains("flux hospitalier") && ph.contains("bot@ubiclouder.com"),
        "sender must be \"Flux Hospitalier\" <SMTP_USER>: {pheaders}"
    );
    assert!(ph.contains("reply-to:"), "prospect headers: {pheaders}");
    assert!(ph.contains(&email.to_ascii_lowercase()), "reply-to prospect: {pheaders}");
    assert!(
        ph.contains(&format!("to:")),
        "prospect headers lack To: {pheaders}"
    );
    // The hospital name is carried by the subject line; the body carries the
    // demo address, credentials, expiry and reassurance links.
    for needle in [
        &format!("/t/{slug}/"),
        "Your Flux Hospitalier demo is ready",
        "DEMO",
        &format!("{slug}-admin"),
        "https://github.com/Ubiclouder-SARL/Flux-Hospitalier-Patient-Flow-Suite",
        "https://www.ubiclouder.com/",
        "https://www.made-in-luxembourg.lu/",
    ] {
        assert!(
            pbody.contains(needle),
            "prospect body missing `{needle}`:\n{pbody}"
        );
    }
    assert!(
        !ph.contains("team@ubiclouder.com"),
        "prospect email must not be addressed to the team inbox: {pheaders}"
    );

    let (theaders, tbody) = message_parts(team_msg);
    let th = theaders.to_ascii_lowercase();
    assert!(th.contains("from:"), "team headers: {theaders}");
    assert!(
        th.contains("flux hospitalier") && th.contains("bot@ubiclouder.com"),
        "team sender: {theaders}"
    );
    assert!(th.contains("team@ubiclouder.com"), "team recipient: {theaders}");
    assert!(th.contains("reply-to:"), "team headers: {theaders}");
    assert!(
        th.contains(&email.to_ascii_lowercase()),
        "team reply-to must be the prospect: {theaders}"
    );
    for needle in [
        hospital.as_str(),
        email.as_str(),
        "Prospect email sent : yes",
        &format!("/t/{slug}/"),
        &format!("{slug}-admin"),
    ] {
        assert!(
            tbody.contains(needle),
            "team body missing `{needle}`:\n{tbody}"
        );
    }

    // Delivery is persisted so the admin resend action refuses to rotate the
    // passwords the prospect already holds.
    let row: (String, bool, Option<String>, bool, Option<String>) = sqlx::query_as(
        "SELECT status, email_sent, email_error, notify_sent, notify_error
           FROM prospects WHERE slug = $1",
    )
    .bind(&slug)
    .fetch_one(&main_pool)
    .await
    .expect("prospect row");
    assert_eq!(row.0, "emailed");
    assert!(row.1, "email_sent must be true after a successful send");
    assert_eq!(row.2, None, "email_error cleared after success: {:?}", row.2);
    assert!(row.3, "notify_sent must be true");
    assert_eq!(row.4, None, "notify_error cleared after success: {:?}", row.4);

    let admin = anon.login("demo-admin", "admin-libre-2026");
    let pid: String = sqlx::query_scalar("SELECT id::text FROM prospects WHERE slug = $1")
        .bind(&slug)
        .fetch_one(&main_pool)
        .await
        .unwrap();
    let resend = admin.post(&format!("/api/admin/prospects/{pid}/resend"), json!({}));
    assert_eq!(resend.status, 400, "{}", resend.raw);
    assert!(
        resend.raw.contains("already emailed"),
        "delivered email must refuse resend: {}",
        resend.raw
    );

    srv.stop();
    smtp.stop();
    let tenant_db = format!("demo_{slug}");
    maintenance_drop(&url, &tenant_db)
        .await
        .expect("drop tenant test database");
    sqlx::query("DELETE FROM prospects WHERE slug = $1")
        .bind(&slug)
        .execute(&main_pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM funnel_rate_windows")
        .execute(&main_pool)
        .await
        .unwrap();
}

// ---------------------------------------------------------------------------
// Scenario: registration → real SMTP email → read mailbox over IMAP → login
// ---------------------------------------------------------------------------
//
// Opt-in: skipped unless `PM_TEST_IMAP_HOST` and `PM_TEST_PROSPECT_EMAIL` are
// set together with the relay's `SMTP_HOST` / `SMTP_USER` / `SMTP_PASS`.
// `PM_TEST_PROSPECT_EMAIL` is the professional address that should receive the
// invitation; it is deliberately not defaulted to the SMTP sender, because in
// the real flow the sender and receiver are different people. The IMAP account
// defaults to the relay account unless `PM_TEST_IMAP_USER` / `PM_TEST_IMAP_PASS`
// override them. For a different recipient, point IMAP at that recipient's
// mailbox (or at a mailbox containing a copy of the message).
//
// The test sends a real demo request, waits for the invitation to land in the
// mailbox (the account Outlook reads), extracts the demo URL and admin
// credentials from that received message, and logs in at the URL in the email.
// The test message is deliberately left in the mailbox so Outlook shows it.

#[tokio::test]
async fn registration_email_is_received_and_credentials_log_in() {
    let Some(imap_host) = env_nonempty("PM_TEST_IMAP_HOST") else {
        eprintln!(
            "skipping registration_email_is_received_and_credentials_log_in: \
             set PM_TEST_IMAP_HOST (plus SMTP_HOST/USER/PASS) to read a real mailbox."
        );
        return;
    };
    let Some(smtp_host) = env_nonempty("SMTP_HOST") else {
        eprintln!("skipping registration_email_is_received_and_credentials_log_in: SMTP_HOST unset");
        return;
    };
    let Some(smtp_user) = env_nonempty("SMTP_USER") else {
        eprintln!("skipping registration_email_is_received_and_credentials_log_in: SMTP_USER unset");
        return;
    };
    let Some(smtp_pass) = env_nonempty("SMTP_PASS") else {
        eprintln!("skipping registration_email_is_received_and_credentials_log_in: SMTP_PASS unset");
        return;
    };
    let Some(prospect_email) = env_nonempty("PM_TEST_PROSPECT_EMAIL") else {
        eprintln!(
            "skipping registration_email_is_received_and_credentials_log_in: \
             set PM_TEST_PROSPECT_EMAIL to the professional recipient address."
        );
        return;
    };
    if !db_configured_or_skip("registration_email_is_received_and_credentials_log_in") {
        return;
    }

    let smtp_port = env_nonempty("SMTP_PORT").unwrap_or_else(|| "465".into());
    let imap_port: u16 = env_nonempty("PM_TEST_IMAP_PORT")
        .unwrap_or_else(|| "993".into())
        .parse()
        .unwrap_or(993);
    let imap_user = env_nonempty("PM_TEST_IMAP_USER").unwrap_or_else(|| smtp_user.clone());
    let imap_pass = env_nonempty("PM_TEST_IMAP_PASS").unwrap_or_else(|| smtp_pass.clone());

    let _guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let url = test_database_url();
    ensure_database_exists(&url)
        .await
        .expect("test database");
    run_seed(&url, true, true).expect("seed --demo --force");
    let main_pool = pool_for(&url).await;
    sqlx::query("DELETE FROM funnel_rate_windows")
        .execute(&main_pool)
        .await
        .expect("clear funnel throttle windows");

    let mut imap = ImapConn::connect(&imap_host, imap_port)
        .await
        .expect("connect IMAP mailbox");
    imap.login(&imap_user, &imap_pass)
        .await
        .expect("IMAP LOGIN with mailbox credentials");
    let baseline = imap.uidnext().await.expect("SELECT INBOX baseline");

    let lead_env = env_nonempty("LEAD_TO_EMAIL");
    let mut server_env: Vec<(&str, &str)> = vec![
        ("SMTP_HOST", smtp_host.as_str()),
        ("SMTP_PORT", smtp_port.as_str()),
        ("SMTP_USER", smtp_user.as_str()),
        ("SMTP_PASS", smtp_pass.as_str()),
    ];
    if let Some(lead) = &lead_env {
        server_env.push(("LEAD_TO_EMAIL", lead.as_str()));
    }
    let srv = spawn_server_with_env(&url, &server_env).await;
    let base = srv.base.clone();

    let suffix = Uuid::now_v7().simple().to_string()[..8].to_owned();
    let hospital = format!("Real Mailbox Clinic {suffix}");
    let anon = Api::anonymous(&base);
    let r = anon.post(
        "/api/demo-request",
        json!({ "hospital_name": hospital, "email": prospect_email, "locale": "en" }),
    );
    assert_eq!(r.status, 200, "demo request failed: {}", r.raw);
    assert_eq!(
        r.body["email_sent"], true,
        "relay did not report delivery: {}",
        r.raw
    );
    let slug = r.body["slug"].as_str().expect("slug").to_owned();
    let response_url = r.body["demo_url"].as_str().expect("demo_url").to_owned();

    // Wait for the invitation to appear in the mailbox; IMAP UIDs at or above
    // the pre-registration UIDNEXT belong to messages that arrived after it.
    let deadline = Instant::now() + Duration::from_secs(45);
    let mut received: Option<(u64, String)> = None;
    while Instant::now() < deadline && received.is_none() {
        let next = imap.uidnext().await.expect("SELECT INBOX poll");
        if next > baseline {
            for uid in baseline..next {
                if let Some(raw) = imap.fetch_text(uid).await.expect("IMAP fetch text") {
                    let body = decode_quoted_printable(&raw);
                    if body.contains(&format!("/t/{slug}/")) {
                        received = Some((uid, body));
                        break;
                    }
                }
            }
        }
        if received.is_none() {
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    }
    let (uid, body) = received.expect(
        "the invitation email did not arrive in the mailbox within 45 seconds",
    );

    let email_link = body
        .lines()
        .flat_map(|line| line.split_whitespace())
        .find(|word| {
            (word.starts_with("http://") || word.starts_with("https://"))
                && word.contains(&format!("/t/{slug}/"))
        })
        .expect("received email carries the demo URL")
        .trim_end_matches(|c: char| c == '.' || c == ',' || c == ';' || c == ')' || c == '!')
        .to_owned();
    assert_eq!(
        email_link, response_url,
        "the link in the received email must be the reachable demo URL"
    );

    let admin_username = format!("{slug}-admin");
    let mut credentials: Option<(String, String)> = None;
    for line in body.lines() {
        if let Some(pos) = line.find(&admin_username) {
            let rest = &line[pos..];
            let mut parts = rest.splitn(2, " / ");
            let username = parts.next().unwrap_or("").trim();
            let password = parts.next().unwrap_or("").trim();
            if username == admin_username && !password.is_empty() {
                credentials = Some((username.to_owned(), password.to_owned()));
                break;
            }
        }
    }
    let (username, password) = credentials.expect(
        "received email carries the generated admin username and password",
    );

    // Log in at the demo URL taken from the received email, not the response.
    let tenant_base = email_link.trim_end_matches('/');
    let tenant = Api::anonymous(tenant_base);
    let login = tenant.post(
        "/api/auth/login",
        json!({ "username": username, "password": password }),
    );
    assert_eq!(
        login.status, 200,
        "login with emailed credentials failed: {}",
        login.raw
    );
    let token = login.body["token"].as_str().expect("login returns a token");
    let me = tenant.with_token(token).get("/api/auth/me");
    assert_eq!(me.status, 200, "{}", me.raw);
    assert_eq!(me.body["username"], username.as_str());
    assert_eq!(me.body["role"], "admin");
    assert!(
        login.set_cookie.iter().any(|c| c.contains(&format!("pm_session_{slug}"))),
        "tenant login should set the isolated session cookie: {:?}",
        login.set_cookie
    );

    let sent: bool = sqlx::query_scalar("SELECT email_sent FROM prospects WHERE slug = $1")
        .bind(&slug)
        .fetch_one(&main_pool)
        .await
        .expect("prospect row");
    assert!(sent, "prospect email_sent must be persisted true");

    imap.logout().await.expect("IMAP LOGOUT");
    srv.stop();
    let tenant_db = format!("demo_{slug}");
    maintenance_drop(&url, &tenant_db)
        .await
        .expect("drop tenant test database");
    sqlx::query("DELETE FROM prospects WHERE slug = $1")
        .bind(&slug)
        .execute(&main_pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM funnel_rate_windows")
        .execute(&main_pool)
        .await
        .unwrap();
    eprintln!("received invitation UID {uid} for {slug}; left in mailbox for Outlook");
}

// ---------------------------------------------------------------------------
// Scenario: slug reservation skips taken prospects and orphan databases
// ---------------------------------------------------------------------------

#[tokio::test]
async fn slug_reservation_skips_taken_prospects_and_orphan_databases() {
    if !db_configured_or_skip("slug_reservation_skips_taken_prospects_and_orphan_databases") {
        return;
    }
    let _guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let url = test_database_url();
    ensure_database_exists(&url)
        .await
        .expect("test database");
    run_seed(&url, true, true).expect("seed --demo --force");
    let main_pool = pool_for(&url).await;
    sqlx::query("DELETE FROM funnel_rate_windows")
        .execute(&main_pool)
        .await
        .expect("clear funnel throttle windows");

    let suffix = Uuid::now_v7().simple().to_string()[..8].to_owned();
    let taken_slug = "clinique-collision-test";
    let tenant_db1 = "demo_clinique-collision-test-2";
    let orphan_db = "demo_orphan-skip-test";
    let tenant_db2 = "demo_orphan-skip-test-2";
    // Clean leftovers from an interrupted earlier run so the candidate the test
    // expects is deterministic.
    sqlx::query(
        "DELETE FROM prospects WHERE slug IN ('clinique-collision-test',
         'clinique-collision-test-2', 'orphan-skip-test', 'orphan-skip-test-2')",
    )
    .execute(&main_pool)
    .await
    .unwrap();
    for db in [tenant_db1, tenant_db2, orphan_db] {
        maintenance_drop(&url, db).await.expect("clean leftover db");
    }

    let pre_email = format!("collision-pre-{suffix}@clinique.lu");
    sqlx::query(
        "INSERT INTO prospects (id,hospital_name,email,slug,locale,status)
         VALUES ($1,'Clinique Collision Test',$2,$3,'fr','qualified')",
    )
    .bind(Uuid::new_v4())
    .bind(&pre_email)
    .bind(taken_slug)
    .execute(&main_pool)
    .await
    .expect("pre-existing prospect row");

    // An orphan tenant database with no prospect row behind it must also be
    // skipped, not provisioned into.
    maintenance_create_db(&url, orphan_db)
        .await
        .expect("create orphan tenant database");

    let srv = spawn_server(&url).await;
    let anon = Api::anonymous(&srv.base);
    let email1 = format!("collision-new-{suffix}@clinique.lu");
    let r1 = anon.post(
        "/api/demo-request",
        json!({
            "hospital_name": "Clinique Collision Test",
            "email": email1,
            "locale": "fr"
        }),
    );
    assert_eq!(r1.status, 200, "{}", r1.raw);
    let slug1 = r1.body["slug"].as_str().expect("slug").to_owned();
    assert_eq!(
        slug1, "clinique-collision-test-2",
        "taken slug must be skipped: {}",
        r1.raw
    );
    let db1_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_database WHERE datname = $1",
    )
    .bind(tenant_db1)
    .fetch_one(&main_pool)
    .await
    .unwrap();
    assert_eq!(db1_count, 1, "tenant database {tenant_db1} was created");

    let email2 = format!("orphan-new-{suffix}@clinique.lu");
    let r2 = anon.post(
        "/api/demo-request",
        json!({
            "hospital_name": "Orphan Skip Test",
            "email": email2,
            "locale": "en"
        }),
    );
    assert_eq!(r2.status, 200, "{}", r2.raw);
    let slug2 = r2.body["slug"].as_str().expect("slug").to_owned();
    assert_eq!(
        slug2, "orphan-skip-test-2",
        "orphan database must be skipped: {}",
        r2.raw
    );
    let db2_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_database WHERE datname = $1",
    )
    .bind(tenant_db2)
    .fetch_one(&main_pool)
    .await
    .unwrap();
    assert_eq!(db2_count, 1, "tenant database {tenant_db2} was created");

    // Both rows are persisted before provisioning; SMTP is unconfigured, so
    // the email error is recorded while the prospect stays provisioned.
    for (slug, email) in [(&slug1, &email1), (&slug2, &email2)] {
        let row: (String, Option<String>) = sqlx::query_as(
            "SELECT status, email_error FROM prospects WHERE slug = $1 AND email = $2",
        )
        .bind(slug)
        .bind(email)
        .fetch_one(&main_pool)
        .await
        .expect("prospect row persisted");
        assert_eq!(row.0, "provisioned", "slug {slug}");
        assert!(
            row.1.as_deref().unwrap_or("").contains("SMTP is not configured"),
            "email_error for slug {slug}: {:?}",
            row.1
        );
    }

    srv.stop();
    for db in [tenant_db1, tenant_db2, orphan_db] {
        maintenance_drop(&url, db)
            .await
            .expect("drop test database");
    }
    sqlx::query("DELETE FROM prospects WHERE email = $1")
        .bind(&pre_email)
        .execute(&main_pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM prospects WHERE email = $1 OR email = $2")
        .bind(&email1)
        .bind(&email2)
        .execute(&main_pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM funnel_rate_windows")
        .execute(&main_pool)
        .await
        .unwrap();
}

// ---------------------------------------------------------------------------
// Scenario: persistent feedback throttle across a server restart and rollover
// ---------------------------------------------------------------------------

#[tokio::test]
async fn feedback_throttle_survives_restart_and_resets_on_window_rollover() {
    if !db_configured_or_skip("feedback_throttle_survives_restart_and_resets_on_window_rollover") {
        return;
    }
    let _guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let url = test_database_url();
    ensure_database_exists(&url)
        .await
        .expect("test database");
    run_seed(&url, true, true).expect("seed --demo --force");
    let main_pool = pool_for(&url).await;
    sqlx::query("DELETE FROM funnel_rate_windows")
        .execute(&main_pool)
        .await
        .expect("clear funnel throttle windows");

    let suffix = Uuid::now_v7().simple().to_string()[..8].to_owned();
    let messages: Vec<String> = (1..=5)
        .map(|n| format!("Throttle persistence message {n} {suffix}"))
        .collect();
    let env = [("PM_FEEDBACK_LIMIT_PER_IP", "2")];
    let post = |api: &Api, idx: usize| {
        api.post(
            "/api/feedback",
            json!({
                "category": "comment",
                "message": messages[idx].clone(),
                "source": "login"
            }),
        )
    };

    let srv1 = spawn_server_with_env(&url, &env).await;
    let anon1 = Api::anonymous(&srv1.base);
    assert_eq!(post(&anon1, 0).status, 200);
    assert_eq!(post(&anon1, 1).status, 200);
    let limited = post(&anon1, 2);
    assert_eq!(limited.status, 429, "{}", limited.raw);
    assert!(limited.raw.contains("too_many_feedback"), "{}", limited.raw);
    srv1.stop();

    // Restart the server: the persisted counter still refuses the next message.
    let srv2 = spawn_server_with_env(&url, &env).await;
    let anon2 = Api::anonymous(&srv2.base);
    let still_limited = post(&anon2, 3);
    assert_eq!(still_limited.status, 429, "{}", still_limited.raw);
    assert!(
        still_limited.raw.contains("too_many_feedback"),
        "restart handed the quota back: {}",
        still_limited.raw
    );
    let persisted: i64 = sqlx::query_scalar(
        "SELECT count::bigint FROM funnel_rate_windows
          WHERE kind = 'feedback' AND ip = '127.0.0.1'",
    )
    .fetch_one(&main_pool)
    .await
    .unwrap();
    assert!(persisted >= 3, "persisted counter: {persisted}");

    // Roll the stored window start past the window: the next submission opens a
    // fresh window with count 1 and is accepted.
    sqlx::query(
        "UPDATE funnel_rate_windows
            SET window_start = now() - interval '2 hours'
          WHERE kind = 'feedback' AND ip = '127.0.0.1'",
    )
    .execute(&main_pool)
    .await
    .unwrap();
    let reopened = post(&anon2, 4);
    assert_eq!(reopened.status, 200, "{}", reopened.raw);
    let reset_count: i64 = sqlx::query_scalar(
        "SELECT count::bigint FROM funnel_rate_windows
          WHERE kind = 'feedback' AND ip = '127.0.0.1'",
    )
    .fetch_one(&main_pool)
    .await
    .unwrap();
    assert_eq!(reset_count, 1, "window rollover must restart the count");

    srv2.stop();
    for message in &messages {
        sqlx::query("DELETE FROM feedback WHERE message = $1")
            .bind(message)
            .execute(&main_pool)
            .await
            .unwrap();
    }
    sqlx::query("DELETE FROM funnel_rate_windows")
        .execute(&main_pool)
        .await
        .unwrap();
}

// ---------------------------------------------------------------------------
// Scenario: the one-way production gate (CLI promote + live watcher)
// ---------------------------------------------------------------------------

#[tokio::test]
async fn production_gate_switches_live_and_refuses_the_funnel() {
    if !db_configured_or_skip("production_gate_switches_live_and_refuses_the_funnel") {
        return;
    }
    let _guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let base_url = test_database_url();
    let base_db = dbname_of(&base_url);
    let prod_db = format!("{}_prod", base_db);

    // `promote --production` drops every `demo_*` database in the Postgres
    // cluster. That is right for a Coolify stack where one cluster serves one
    // installation, but unsafe on a shared dev cluster that also hosts the live
    // hospital database. Only run the gate on a cluster that holds nothing but
    // the test databases.
    {
        use sqlx::Connection as _;
        let mut conn = sqlx::postgres::PgConnection::connect(&maintenance_url(&base_url))
            .await
            .expect("maintenance connection");
        let names: Vec<String> =
            sqlx::query_scalar::<_, String>("SELECT datname FROM pg_database ORDER BY 1")
                .fetch_all(&mut conn)
                .await
                .unwrap();
        let allowed = ["postgres", "template0", "template1"];
        let foreign: Vec<&String> = names
            .iter()
            .filter(|n| {
                !allowed.contains(&n.as_str())
                    && n.as_str() != base_db
                    && n.as_str() != prod_db.as_str()
            })
            .collect();
        if !foreign.is_empty() {
            eprintln!(
                "skipping production_gate_switches_live_and_refuses_the_funnel: \
                 promote drops every demo_* database in the cluster, so this \
                 scenario needs an isolated Postgres. Found other databases: {foreign:?}"
            );
            return;
        }
    }

    let prod_url = database_url_for(&base_url, &prod_db);
    maintenance_drop_and_create(&base_url, &prod_db)
        .await
        .expect("fresh production test database");

    run_seed(&prod_url, true, true).expect("seed demo on production test database");
    let srv = spawn_server(&prod_url).await;
    let base = srv.base.clone();

    let anon = Api::anonymous(&base);
    let before = anon.get("/api/funnel-status");
    assert_eq!(before.status, 200, "{}", before.raw);
    assert_eq!(before.body["production"], false);
    assert_eq!(before.body["demo_requests"], true);

    // A demo account signs in before the switch.
    let demo = anon.login("demo-admin", "admin-libre-2026");
    let demo_me = demo.get("/api/auth/me");
    assert_eq!(demo_me.status, 200, "{}", demo_me.raw);

    // `promote` without `--production` must refuse and leave the marker unset.
    let refused = run_promote(&prod_url, false, None);
    assert!(
        !refused.status.success(),
        "promote without --production should fail"
    );
    let prod_pool = pool_for(&prod_url).await;
    let marker_before: Option<String> =
        sqlx::query_scalar("SELECT value::text FROM settings WHERE key = 'production_mode'")
            .fetch_optional(&prod_pool)
            .await
            .unwrap_or(None);
    assert!(
        marker_before.is_none() || marker_before.as_deref() == Some("false"),
        "marker set by a refused promote: {marker_before:?}"
    );

    // The confirmed promote runs as a separate process while the server is up.
    let promoted = run_promote(
        &prod_url,
        true,
        Some(("prod-admin-test", "prod-test-secret-2026")),
    );
    assert!(
        promoted.status.success(),
        "promote --production failed: {}",
        String::from_utf8_lossy(&promoted.stderr)
    );

    // The watcher refreshes the marker every 5 seconds: the running server must
    // flip without a restart.
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut flipped = false;
    while Instant::now() < deadline {
        let r = anon.get("/api/funnel-status");
        if r.status == 200 && r.body["production"] == true {
            assert_eq!(r.body["demo_requests"], false);
            assert_eq!(r.body["feedback"], false);
            flipped = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(400));
    }
    assert!(flipped, "production marker did not take effect live within 20s");

    // Funnel endpoints are blocked once production is on.
    let dr = anon.post(
        "/api/demo-request",
        json!({ "hospital_name": "Clinique Test", "email": "demo@clinique.lu" }),
    );
    assert_eq!(dr.status, 409, "{}", dr.raw);
    assert!(dr.raw.contains("funnel_disabled"), "{}", dr.raw);
    let fb = anon.post(
        "/api/feedback",
        json!({ "category": "comment", "message": "should be refused" }),
    );
    assert_eq!(fb.status, 409, "{}", fb.raw);
    assert!(fb.raw.contains("funnel_disabled"), "{}", fb.raw);

    // Demo accounts are refused; the real administrator created by promote works.
    let dead_demo = anon.post(
        "/api/auth/login",
        json!({ "username": "demo-admin", "password": "admin-libre-2026" }),
    );
    assert_ne!(dead_demo.status, 200, "{}", dead_demo.raw);

    let real = anon.login("prod-admin-test", "prod-test-secret-2026");
    let real_me = real.get("/api/auth/me");
    assert_eq!(real_me.status, 200, "{}", real_me.raw);
    assert_eq!(real_me.body["username"], "prod-admin-test");
    assert_eq!(real_me.body["role"], "admin");

    // Even the admin cannot read prospects or feedback in production.
    let admin_prospects = real.get("/api/admin/prospects");
    assert_eq!(admin_prospects.status, 409, "{}", admin_prospects.raw);
    assert!(admin_prospects.raw.contains("funnel_disabled"));
    let admin_feedback = real.get("/api/admin/feedback");
    assert_eq!(admin_feedback.status, 409, "{}", admin_feedback.raw);

    // Hosted tenants are refused outright.
    let tenant = anon.get("/t/any-hospital/");
    assert_eq!(tenant.status, 403, "{}", tenant.raw);
    assert!(tenant.raw.contains("production"), "{}", tenant.raw);

    // Database state: marker set, demo data/users/prospects/feedback gone,
    // no demo tenant databases left.
    let marker: String =
        sqlx::query_scalar("SELECT value::text FROM settings WHERE key = 'production_mode'")
            .fetch_one(&prod_pool)
            .await
            .unwrap();
    assert!(marker.contains("true"), "production marker: {marker}");
    let demo_accounts: i64 =
        sqlx::query_scalar("SELECT count(*) FROM users WHERE username LIKE 'demo-%'")
            .fetch_one(&prod_pool)
            .await
            .unwrap();
    assert_eq!(demo_accounts, 0);
    let real_admins: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM users WHERE is_active AND role = 'admin' AND username NOT LIKE 'demo-%'",
    )
    .fetch_one(&prod_pool)
    .await
    .unwrap();
    assert!(real_admins >= 1);
    let patients: i64 = sqlx::query_scalar("SELECT count(*) FROM patients")
        .fetch_one(&prod_pool)
        .await
        .unwrap();
    assert_eq!(patients, 0, "demo patients were wiped");
    let prospects: i64 = sqlx::query_scalar("SELECT count(*) FROM prospects")
        .fetch_one(&prod_pool)
        .await
        .unwrap();
    assert_eq!(prospects, 0);
    let feedback_rows: i64 = sqlx::query_scalar("SELECT count(*) FROM feedback")
        .fetch_one(&prod_pool)
        .await
        .unwrap();
    assert_eq!(feedback_rows, 0);
    let tenant_dbs: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_database WHERE datname LIKE 'demo\\_%'",
    )
    .fetch_one(&prod_pool)
    .await
    .unwrap();
    assert_eq!(tenant_dbs, 0, "demo tenant databases were dropped");

    // The switch is one-way: a second promote refuses.
    let again = run_promote(
        &prod_url,
        true,
        Some(("prod-admin-test", "prod-test-secret-2026")),
    );
    assert!(!again.status.success(), "second promote should refuse");

    srv.stop();
}
