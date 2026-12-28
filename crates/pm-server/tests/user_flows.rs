//! User-style integration tests: the real binary, real HTTP, real Postgres.
//!
//! These tests behave like the ward does. A coordinator signs in over HTTP,
//! creates a patient, evaluates a bed, admits, activates, moves, discharges.
//! Two nurses double-click the same button. A second cleaner claims a room
//! somebody already started. The doors are knocked on from the outside.
//!
//! Unlike the unit tests, these need infrastructure, so they **skip** (pass
//! with a printed notice) unless `PM_TEST_DATABASE_URL` points at a reachable
//! Postgres the harness may own, e.g. a dedicated database:
//!
//! ```text
//! docker run --rm --add-host=host.docker.internal:host-gateway \
//!   -e PM_TEST_DATABASE_URL=postgres://pm:pm-dev@host.docker.internal:5433/fluxhospitalier_test \
//!   ... cargo test -p pm-server --test user_flows
//! ```
//!
//! Harness lifecycle per run: create the test database if missing → run
//! `flux-hospitalier seed --demo --force` (the shipped seeding path, not a
//! fixture copy) → spawn `flux-hospitalier serve --http` on a free loopback
//! port → wait for `/health`. Actions then go through HTTP exactly as a
//! browser would send them; only fixtures (picking free beds) and assertions
//! (ledger counts, audit rows) use SQL directly.
//!
//! Tests share the one server and database, so they are serialised behind a
//! process-wide mutex rather than racing each other for the same bed.

use std::io::Read;
use std::net::TcpStream;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;
use tokio::sync::OnceCell;
use uuid::Uuid;

// ---------------------------------------------------------------------------
// Serialisation + shared server
// ---------------------------------------------------------------------------

/// Every test talks to the same demo-seeded database and picks "the first
/// free bed", so two tests running at once could choose the same bed and fail
/// for reasons that have nothing to do with the product. Serialise them.
///
/// The guard also counts tests down: the *last* one to finish shuts the
/// server down politely (SIGINT on unix — `child.kill()` is SIGKILL and skips
/// every at-exit handler), which matters beyond tidiness — under a coverage
/// run the server is where the instrumented code lives, and a SIGKILLed
/// server never writes its coverage file. The routers then read as 0 % even
/// though every request landed. Bump `TESTS_TOTAL` when adding a test.
const TESTS_TOTAL: usize = 13;
static TESTS_LEFT: AtomicUsize = AtomicUsize::new(TESTS_TOTAL);

fn lock() -> TestGuard {
    static SERIALIZER: OnceLock<Mutex<()>> = OnceLock::new();
    TestGuard {
        inner: Some(
            SERIALIZER
                .get_or_init(|| Mutex::new(()))
                .lock()
                // A panicking test must not poison every later one: the
                // database is not shared state that a panic can corrupt in a
                // way a rerun cannot recover from.
                .unwrap_or_else(|e| e.into_inner()),
        ),
    }
}

struct TestGuard {
    inner: Option<MutexGuard<'static, ()>>,
}

impl Drop for TestGuard {
    fn drop(&mut self) {
        // Release the serialisation lock first: a stalled peer must not block
        // the shutdown of the shared server.
        drop(self.inner.take());
        if TESTS_LEFT.fetch_sub(1, Ordering::SeqCst) == 1 {
            shutdown_server();
        }
    }
}

fn shutdown_server() {
    let Some(srv) = SERVER.get() else { return };
    let Ok(mut slot) = srv.child.lock() else {
        return;
    };
    let Some(mut child) = slot.take() else { return };

    #[cfg(unix)]
    let asked = Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .is_ok();
    #[cfg(not(unix))]
    let asked = child.kill().is_ok();

    if !asked {
        return;
    }
    // Give the runtime time to drain the listener and flush, then stop being
    // polite. A lost coverage file costs a measurement, not correctness.
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        match child.try_wait() {
            Ok(Some(_)) | Err(_) => break,
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                break;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
        }
    }
}

struct Server {
    base: String,
    port: u16,
    /// Kept so the last test can shut the server down and let it flush its
    /// coverage data; see `lock()` for why SIGINT and not SIGKILL.
    child: Mutex<Option<std::process::Child>>,
}

static SERVER: OnceCell<Server> = OnceCell::const_new();

fn test_database_url() -> String {
    std::env::var("PM_TEST_DATABASE_URL")
        .unwrap_or_else(|_| "postgres://pm:pm-dev@localhost:5433/fluxhospitalier_test".into())
}

/// Bring the harness up exactly once per test-binary run.
async fn server() -> &'static Server {
    SERVER
        .get_or_init(|| async {
            bring_up()
                .await
                .unwrap_or_else(|e| panic!("user-flow harness could not start: {e}"))
        })
        .await
}

/// Without an explicitly configured test database these scenarios cannot
/// honestly assert anything, so they skip (a green suite with a printed
/// notice). If the variable *is* set but the database is unreachable, that is
/// a hard failure: the operator asked for these runs and the DB is missing.
fn db_configured_or_skip(test: &str) -> bool {
    if std::env::var("PM_TEST_DATABASE_URL").is_ok() {
        return true;
    }
    eprintln!(
        "skipping {test}: set PM_TEST_DATABASE_URL to a Postgres the harness \
         may own (e.g. postgres://pm:pm-dev@localhost:5433/fluxhospitalier_test; \
         from a container, also pass --add-host=host.docker.internal:host-gateway \
         and use host.docker.internal)."
    );
    false
}

async fn bring_up() -> Result<Server, String> {
    let url = test_database_url();
    ensure_database_exists(&url).await?;

    let exe = env!("CARGO_BIN_EXE_flux-hospitalier");

    // The shipped seeding path, not a hand-written fixture: this also covers
    // seed.rs end to end.
    let status = Command::new(exe)
        .args(["--database-url", &url, "seed", "--demo", "--force"])
        .status()
        .map_err(|e| format!("could not run `seed`: {e}"))?;
    if !status.success() {
        return Err(format!("`seed --demo --force` exited with {status}"));
    }

    // A free port per run: an orphaned server from an earlier run can never
    // impersonate this one.
    let listener = std::net::TcpListener::bind("127.0.0.1:0")
        .map_err(|e| format!("could not pick a free port: {e}"))?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("no local addr: {e}"))?
        .port();
    drop(listener);

    let data_dir = std::env::temp_dir().join(format!("pm-userflows-{port}"));
    std::fs::create_dir_all(&data_dir).map_err(|e| e.to_string())?;
    let log_path = std::env::temp_dir().join(format!("pm-userflows-{port}.log"));
    let log_file = std::fs::File::create(&log_path).map_err(|e| e.to_string())?;
    let err_file = log_file.try_clone().map_err(|e| e.to_string())?;

    let child = Command::new(exe)
        .arg("--database-url")
        .arg(&url)
        .arg("--bind")
        .arg(format!("127.0.0.1:{port}"))
        .args(["serve", "--http"])
        // PM_DATA_DIR, not PM_DATA_FOLDER: the config layer reads the former
        // (config.rs), and the name below was the only thing standing between a
        // test run and the folder the binary lives in. With the wrong name the
        // server silently used target/debug instead, so a leftover db_password
        // or update/ folder from an earlier run was inherited by the next one —
        // and CI now runs this on a shared runner, where "inherits state" is how
        // a suite goes green for the wrong reason.
        .env("PM_DATA_DIR", &data_dir)
        .stdout(std::process::Stdio::from(log_file))
        .stderr(std::process::Stdio::from(err_file))
        .spawn()
        .map_err(|e| format!("could not spawn the server: {e}"))?;

    let base = format!("http://127.0.0.1:{port}");
    wait_for_health(&base, &log_path)?;

    Ok(Server {
        base,
        port,
        child: Mutex::new(Some(child)),
    })
}

async fn ensure_database_exists(url: &str) -> Result<(), String> {
    use sqlx::Connection as _;

    // The database is named in the config; validate before interpolating it
    // into DDL. It can only come from the harness's own env var, but DDL
    // string-built from anything looser is how an accident becomes a drop.
    let dbname = url
        .rsplit('/')
        .next()
        .and_then(|s| s.split('?').next())
        .unwrap_or_default()
        .to_owned();
    if dbname.is_empty()
        || !dbname
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return Err(format!("refusing to create database with name `{dbname}`"));
    }

    let at = url.rfind('/').ok_or("malformed database url")?;
    let query = match url.find('?') {
        Some(q) if q > at => &url[q..],
        _ => "",
    };
    let maint = format!("{}{}{}", &url[..at], "/postgres", query);

    let mut conn = sqlx::postgres::PgConnection::connect(&maint)
        .await
        .map_err(|e| {
            let msg = e.to_string();
            if is_unreachable(&msg) {
                print_skip_notice(&msg);
                format!("the database host is unreachable ({msg})")
            } else {
                format!("cannot reach the maintenance database: {msg}")
            }
        })?;
    // The interpolated name is validated above to `[A-Za-z0-9_]+`; DDL cannot
    // be bound as a parameter, so the audit is asserted explicitly.
    let _ = sqlx::raw_sql(sqlx::AssertSqlSafe(format!("CREATE DATABASE \"{dbname}\"")))
        .execute(&mut conn)
        .await;
    sqlx::postgres::PgConnection::connect(url)
        .await
        .map_err(|e| format!("database `{dbname}` still unreachable: {e}"))?;
    Ok(())
}

fn is_unreachable(msg: &str) -> bool {
    let m = msg.to_lowercase();
    m.contains("connecting to host")
        || m.contains("connection refused")
        || m.contains("timed out")
        || m.contains("no connection could be made")
        || m.contains("dns")
}

fn print_skip_notice(msg: &str) {
    eprintln!(
        "\n=== user-flow tests need a database ===\n\
         PM_TEST_DATABASE_URL is unreachable: {msg}\n\
         Set it to a Postgres the harness may own, e.g.\n\
         \x20 postgres://pm:pm-dev@localhost:5433/fluxhospitalier_test\n\
         (from inside a container add \
         --add-host=host.docker.internal:host-gateway and use host.docker.internal)\n"
    );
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
    Err(format!(
        "server never answered /health within 90s. Log:\n{log}"
    ))
}

// ---------------------------------------------------------------------------
// Tiny HTTP client shaped like a browser session
// ---------------------------------------------------------------------------

#[derive(Debug)]
struct Resp {
    status: u16,
    body: Value,
    raw: String,
    content_type: String,
    /// Every `Set-Cookie` the server sent. Needed to assert the session cookie's
    /// flags — `HttpOnly` and `SameSite` are the controls, and they are only
    /// observable here.
    set_cookie: Vec<String>,
}

impl Resp {
    fn json(&self) -> &Value {
        &self.body
    }
}

#[derive(Clone)]
struct Api {
    agent: ureq::Agent,
    base: String,
    token: Option<String>,
    /// Extra headers applied to every request — how a test drives the cookie
    /// and CSRF paths the browser would drive.
    extra: Vec<(String, String)>,
}

impl Api {
    fn anonymous(base: &str) -> Self {
        Self {
            agent: ureq::AgentBuilder::new()
                .timeout_read(Duration::from_secs(20))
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

    /// Send an extra header on every request.
    fn with_header(&self, name: &str, value: &str) -> Self {
        let mut s = self.clone();
        s.extra.push((name.to_owned(), value.to_owned()));
        s
    }

    /// A client that authenticates by cookie only — exactly what the browser
    /// does now, with no bearer token anywhere.
    fn with_cookie(&self, cookie_header: &str) -> Self {
        self.with_header("cookie", cookie_header)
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
        // A 4xx/5xx is an answer, not a transport failure: the scenarios assert
        // on those statuses, so fold both arms into the same Resp.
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

    /// Login exactly like the UI does. Panics with the server's own message
    /// on failure: every scenario starts here, so there is no useful path
    /// around a dead session.
    fn login(&self, username: &str, password: &str) -> Api {
        let r = self.post(
            "/api/auth/login",
            json!({ "username": username, "password": password }),
        );
        assert_eq!(r.status, 200, "login({username}) failed: {}", r.raw);
        let token = r.json()["token"]
            .as_str()
            .expect("login response carries a token")
            .to_owned();
        self.with_token(&token)
    }
}

// ---------------------------------------------------------------------------
// Database helpers — fixtures in, ledger assertions out
// ---------------------------------------------------------------------------

async fn pool() -> PgPool {
    PgPoolOptions::new()
        .max_connections(4)
        .acquire_timeout(Duration::from_secs(10))
        .connect(&test_database_url())
        .await
        .expect("test database unreachable")
}

async fn count(db: &PgPool, sql: &'static str, params: &[Uuid]) -> i64 {
    let mut q = sqlx::query_scalar::<_, i64>(sql);
    for p in params {
        q = q.bind(p);
    }
    q.fetch_one(db).await.expect("assertion query failed")
}

async fn text(db: &PgPool, sql: &'static str, params: &[Uuid]) -> String {
    let mut q = sqlx::query_scalar::<_, String>(sql);
    for p in params {
        q = q.bind(p);
    }
    q.fetch_one(db).await.expect("assertion query failed")
}

/// Beds nobody is using: no live stay, no block ending in the future. Picking
/// through the API is possible too, but the point of these tests is the flow,
/// and "start from a clean bed" is setup, not product behaviour.
async fn free_beds(db: &PgPool, unit_code: &str, n: i64) -> Vec<(Uuid, Uuid, Uuid)> {
    let rows: Vec<(Uuid, Uuid, Uuid)> = sqlx::query_as(
        "SELECT b.id, b.room_id, r.unit_id
           FROM beds b
           JOIN rooms r ON r.id = b.room_id
           JOIN units u ON u.id = r.unit_id
          WHERE u.code = $1 AND b.is_active
            AND NOT EXISTS (SELECT 1 FROM stays s
                             WHERE s.bed_id = b.id AND s.status IN ('planned','active'))
            AND NOT EXISTS (SELECT 1 FROM bed_blocks k
                             WHERE k.bed_id = b.id
                               AND (k.ends_at IS NULL OR k.ends_at > now()))
          ORDER BY b.id
          LIMIT $2",
    )
    .bind(unit_code)
    .bind(n)
    .fetch_all(db)
    .await
    .expect("free-bed fixture query failed");
    assert!(
        (rows.len() as i64) >= n,
        "expected {n} free beds in {unit_code}, found {}",
        rows.len()
    );
    rows
}

/// Create a patient the way the coordinator UI does: adult, autonomous, so
/// the placement checks are the plain ones and the scenario stays legible.
fn create_patient(api: &Api) -> Uuid {
    let ref_code = format!("UF-{}", Uuid::now_v7());
    let r = api.post(
        "/api/patients",
        json!({
            "external_ref": ref_code,
            "first_name": "Test",
            "last_name": "Scenario",
            "sex": "male",
            "birth_date": "1980-05-05",
            "mobility_level": "autonomous",
            "profile_tags": [],
        }),
    );
    assert_eq!(r.status, 200, "create patient failed: {}", r.raw);
    Uuid::parse_str(r.json()["id"].as_str().expect("patient id")).expect("patient id is a uuid")
}

/// Admit like the UI does: evaluate first, then feed whatever needs a human
/// acknowledgement back into the admit call.
fn admit(api: &Api, patient: Uuid, bed: Uuid) -> Uuid {
    let now = chrono::Utc::now().to_rfc3339();
    let base = json!({
        "patient_id": patient,
        "bed_id": bed,
        "planned_start": now,
        "grade_required": 1,
        "reason": "user-flow test",
    });

    let mut ev_body = base.clone();
    ev_body["acknowledge"] = json!([]);
    let ev = api.post("/api/stays/evaluate", ev_body);
    assert_eq!(ev.status, 200, "evaluate failed: {}", ev.raw);
    let forbidden = ev.json()["forbidden"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert!(
        forbidden.is_empty(),
        "the plain adult/autonomous placement should be clean, got: {}",
        ev.raw
    );
    let ack: Vec<String> = ev.json()["needs_acknowledgement"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();

    let mut admit_body = base;
    admit_body["acknowledge"] = json!(ack);
    let r = api.post("/api/stays/admit", admit_body);
    assert_eq!(r.status, 200, "admit failed: {}", r.raw);
    Uuid::parse_str(r.json()["stay_id"].as_str().expect("stay_id")).expect("stay uuid")
}

// ---------------------------------------------------------------------------
// Scenario 1 — the coordinator's full day, one patient
// ---------------------------------------------------------------------------

#[tokio::test]
async fn coordinator_full_patient_journey() {
    if !db_configured_or_skip("coordinator_full_patient_journey") {
        return;
    }
    let _serial = lock();
    let srv = server().await;
    let db = pool().await;
    let api = Api::anonymous(&srv.base).login("demo-admin", "admin-libre-2026");

    let beds = free_beds(&db, "CAR", 2).await;
    let (bed_a, _room_a, _) = beds[0];
    let (bed_b, _, _) = beds[1];

    let patient = create_patient(&api);

    // Admit → the stay exists as *planned*, the ledger as *planned*: nobody
    // has said the patient actually arrived yet.
    let stay = admit(&api, patient, bed_a);
    assert_eq!(
        text(&db, "SELECT status::text FROM stays WHERE id = $1", &[stay]).await,
        "planned"
    );

    // Activate = the patient is physically here.
    let r = api.post_empty(&format!("/api/stays/{stay}/activate"));
    assert_eq!(r.status, 200, "activate failed: {}", r.raw);
    assert_eq!(
        text(&db, "SELECT status::text FROM stays WHERE id = $1", &[stay]).await,
        "active"
    );
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM movements WHERE stay_id = $1 AND kind = 'admission' AND status = 'done'",
            &[stay]
        )
        .await,
        1,
        "activating must complete the admission movement, not leave it planned"
    );

    // Move to another bed: the stay tracks the new bed and the move ledger
    // records one completed internal move. Like the UI, ask the rules first —
    // a move onto a lower-grade bed is a downgrade the coordinator confirms.
    let now = chrono::Utc::now().to_rfc3339();
    let mut move_body = json!({
        "patient_id": patient,
        "bed_id": bed_b,
        "planned_start": now,
        "acknowledge": [],
        "reason": "room change",
        "stay_id": stay,
    });
    let ev = api.post("/api/stays/evaluate", move_body.clone());
    assert_eq!(ev.status, 200, "move evaluate failed: {}", ev.raw);
    let ack: Vec<String> = ev.json()["needs_acknowledgement"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    move_body["acknowledge"] = json!(ack);
    let r = api.post(&format!("/api/stays/{stay}/move"), move_body);
    assert_eq!(r.status, 200, "move failed: {}", r.raw);
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM movements WHERE stay_id = $1 AND kind = 'internal_move' AND status = 'done'",
            &[stay]
        )
        .await,
        1
    );
    let moved: Uuid = sqlx::query_scalar("SELECT bed_id FROM stays WHERE id = $1")
        .bind(stay)
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(moved, bed_b);

    // Discharge. cleaning_minutes 0 is how a ward records a bed that housekeeping
    // already did: no block laid.
    let r = api.post(
        &format!("/api/stays/{stay}/discharge"),
        json!({ "cleaning_minutes": 0, "reason": "home" }),
    );
    assert_eq!(r.status, 200, "discharge failed: {}", r.raw);
    assert_eq!(
        text(&db, "SELECT status::text FROM stays WHERE id = $1", &[stay]).await,
        "completed"
    );
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM movements WHERE stay_id = $1 AND kind = 'discharge' AND status = 'done'",
            &[stay]
        )
        .await,
        1
    );
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM bed_blocks WHERE bed_id = $1 AND kind = 'cleaning'",
            &[bed_b]
        )
        .await,
        0,
        "cleaning_minutes 0 means the bed is already clean: no block"
    );

    // The audit trail says the same story independently of the ledger.
    for action in ["stay.admit", "stay.activate", "stay.discharge"] {
        let n: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM audit_log WHERE action = $1 AND entity_id = $2",
        )
        .bind(action)
        .bind(stay)
        .fetch_one(&db)
        .await
        .unwrap();
        assert!(n >= 1, "audit trail is missing `{action}` for the stay");
    }

    db.close().await;
}

// ---------------------------------------------------------------------------
// Scenario 2 — two terminals, one discharge button
// ---------------------------------------------------------------------------

#[tokio::test]
async fn double_discharge_is_exactly_one_discharge() {
    if !db_configured_or_skip("double_discharge_is_exactly_one_discharge") {
        return;
    }
    let _serial = lock();
    let srv = server().await;
    let db = pool().await;
    let api = Api::anonymous(&srv.base).login("demo-admin", "admin-libre-2026");

    let (bed, _, _) = free_beds(&db, "CAR", 1).await[0];
    let patient = create_patient(&api);
    let stay = admit(&api, patient, bed);
    assert_eq!(
        api.post_empty(&format!("/api/stays/{stay}/activate"))
            .status,
        200
    );

    // Both terminals had the stay open at the same version and both nurses
    // click now.
    let base = api.clone();
    let token = base.token.clone().unwrap();
    let url_stay = stay;
    let port = srv.port;

    let codes = std::thread::scope(|s| {
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
        let click = || {
            let barrier = barrier.clone();
            let token = token.clone();
            move || {
                let api = Api::anonymous(&format!("http://127.0.0.1:{port}")).with_token(&token);
                barrier.wait();
                api.post(
                    &format!("/api/stays/{url_stay}/discharge"),
                    json!({ "cleaning_minutes": 90, "reason": "home" }),
                )
                .status
            }
        };
        let a = s.spawn(click());
        let b = s.spawn(click());
        let mut v = vec![a.join().unwrap(), b.join().unwrap()];
        v.sort_unstable();
        v
    });

    assert_eq!(
        codes,
        vec![200, 409],
        "one discharge must win and the other must hear about the conflict, \
         never both succeed"
    );

    // The data backs the status codes up: exactly one discharge, and exactly
    // one cleaning block — the pre-fix code committed both for the loser too.
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM movements WHERE stay_id = $1 AND kind = 'discharge'",
            &[stay]
        )
        .await,
        1
    );
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM bed_blocks WHERE bed_id = $1 AND kind = 'cleaning'",
            &[bed]
        )
        .await,
        1
    );

    db.close().await;
}

// ---------------------------------------------------------------------------
// Scenario 3 — the cleaner's board: claim, check, sign
// ---------------------------------------------------------------------------

#[tokio::test]
async fn hygiene_turnover_claim_check_signoff() {
    if !db_configured_or_skip("hygiene_turnover_claim_check_signoff") {
        return;
    }
    let _serial = lock();
    let srv = server().await;
    let db = pool().await;
    let api = Api::anonymous(&srv.base).login("demo-admin", "admin-libre-2026");

    // A room comes due for a turnover. `standard` is the kind the shipped
    // seed attaches a checklist template to — see the note in the test report
    // about the other kinds having no template rows.
    let (_, room, _) = free_beds(&db, "CAR", 1).await[0];
    let r = api.post(
        "/api/hygiene/turnovers",
        json!({ "room_id": room, "kind": "standard", "note": "user-flow" }),
    );
    assert_eq!(r.status, 200, "create turnover failed: {}", r.raw);
    let id = r.json()["id"].as_str().expect("turnover id").to_owned();

    // Two cleaners open the board at the same moment and both hit "start".
    let token = api.token.clone().unwrap();
    let base_url = srv.base.clone();
    let id2 = id.clone();
    let codes = std::thread::scope(|s| {
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
        let claim = || {
            let barrier = barrier.clone();
            let token = token.clone();
            let base_url = base_url.clone();
            let id2 = id2.clone();
            move || {
                let api = Api::anonymous(&base_url).with_token(&token);
                barrier.wait();
                api.post_empty(&format!("/api/hygiene/turnovers/{id2}/start"))
                    .status
            }
        };
        let a = s.spawn(claim());
        let b = s.spawn(claim());
        let mut v = vec![a.join().unwrap(), b.join().unwrap()];
        v.sort_unstable();
        v
    });
    assert_eq!(
        codes,
        vec![200, 409],
        "a room is claimed by exactly one cleaner; the other must be told"
    );

    // The one who claimed it walks the checklist: every required item.
    let view = api.get(&format!("/api/hygiene/turnovers/{id}"));
    assert_eq!(view.status, 200);
    let checks = view.json()["checks"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert!(!checks.is_empty(), "a turnover must carry its checklist");
    for c in &checks {
        if c["required"].as_bool().unwrap_or(false) && !c["checked"].as_bool().unwrap_or(false) {
            let code = c["code"].as_str().unwrap();
            let r = api.post(
                &format!("/api/hygiene/turnovers/{id}/check"),
                json!({ "item_code": code, "checked": true }),
            );
            assert_eq!(r.status, 200, "check {code} failed: {}", r.raw);
        }
    }

    // Sign-off closes the turnover.
    let r = api.post_empty(&format!("/api/hygiene/turnovers/{id}/cleaned"));
    assert_eq!(r.status, 200, "sign-off failed: {}", r.raw);

    let idu = Uuid::parse_str(&id).unwrap();
    assert_eq!(
        text(
            &db,
            "SELECT state::text FROM hk_turnovers WHERE id = $1",
            &[idu]
        )
        .await,
        "cleaned"
    );

    // And signing twice is refused, same rule as everywhere else.
    let r = api.post_empty(&format!("/api/hygiene/turnovers/{id}/cleaned"));
    assert_eq!(r.status, 409, "double sign-off must conflict: {}", r.raw);

    // A bed only becomes trustworthy at inspection: the supervisor signs the
    // room back over, and only that release lifts the locks this job laid.
    let r = api.post(
        &format!("/api/hygiene/turnovers/{id}/inspect"),
        json!({ "passed": true }),
    );
    assert_eq!(r.status, 200, "inspection failed: {}", r.raw);
    assert_eq!(
        text(
            &db,
            "SELECT state::text FROM hk_turnovers WHERE id = $1",
            &[idu]
        )
        .await,
        "released"
    );
    let still_locked: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM bed_blocks k
           JOIN beds b ON b.id = k.bed_id
          WHERE b.room_id = $1 AND k.kind = 'cleaning'",
    )
    .bind(room)
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(
        still_locked, 0,
        "a passing inspection must lift every lock this turnover laid"
    );

    // Regression: the `discharge` kind shipped without a checklist template
    // once, which let a job be signed off with nothing ticked. A turnover of
    // a kind without items must not even be creatable any more.
    let r = api.post(
        "/api/hygiene/turnovers",
        json!({ "room_id": room, "kind": "discharge", "note": "checklist regression" }),
    );
    assert_eq!(r.status, 200, "discharge turnover failed: {}", r.raw);
    let dchecks = r.json()["checks"].as_array().cloned().unwrap_or_default();
    assert!(
        !dchecks.is_empty(),
        "a discharge turnover must carry a checklist, got: {}",
        r.raw
    );
    let did = r.json()["id"].as_str().unwrap().to_owned();
    let r = api.post_empty(&format!("/api/hygiene/turnovers/{did}/abort"));
    assert_eq!(r.status, 200, "abort failed: {}", r.raw);

    db.close().await;
}

// ---------------------------------------------------------------------------
// Scenario 4 — the doors: 401s, 403s and the event stream
// ---------------------------------------------------------------------------

#[tokio::test]
async fn permission_doors_hold() {
    if !db_configured_or_skip("permission_doors_hold") {
        return;
    }
    let _serial = lock();
    let srv = server().await;
    let db = pool().await;
    let anon = Api::anonymous(&srv.base);

    // Health is the one door that is open: the load balancer is not staff.
    assert_eq!(anon.get("/health").status, 200);

    // Nothing else answers without a session.
    assert_eq!(anon.get("/api/stays").status, 401);
    assert_eq!(anon.get("/api/export/patients").status, 401);

    // Wrong password: 401, and one answer that does not say whether the
    // account exists.
    let r = anon.post(
        "/api/auth/login",
        json!({ "username": "demo-admin", "password": "not-the-password" }),
    );
    assert_eq!(r.status, 401);
    assert_eq!(r.json()["code"], "unauthorized");

    // The view-only account may look but may not write.
    let viewer = anon.login("demo-viewer", "viewer-libre-2026");
    assert_eq!(viewer.get("/api/auth/me").status, 200);
    let r = viewer.post(
        "/api/patients",
        json!({
            "external_ref": format!("UF-{}", Uuid::now_v7()),
            "first_name": "No", "last_name": "Way",
            "sex": "male", "birth_date": "1990-01-01",
        }),
    );
    assert_eq!(
        r.status, 403,
        "a viewer must not create patients: {}",
        r.raw
    );

    // Housekeeping is scoped to its own units (PED, GER by the shipped seed):
    // a CAR room is not theirs to claim.
    let cleaning = anon.login("demo-cleaning", "menage-libre-2026");
    let car_room: Uuid = sqlx::query_scalar(
        "SELECT r.id FROM rooms r JOIN units u ON u.id = r.unit_id WHERE u.code = 'CAR' LIMIT 1",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    let r = cleaning.post(
        "/api/hygiene/turnovers",
        json!({ "room_id": car_room, "kind": "standard" }),
    );
    assert_eq!(
        r.status, 403,
        "PED/GER housekeeping must not touch CAR: {}",
        r.raw
    );

    // A coordinator placed outside their own ward: the placement rules refuse
    // the cross-unit admission (403 door, or a rule verdict that says no and
    // writes nothing).
    let ped = anon.login("demo-ped-coord", "coordinator-libre-2026");
    let (car_bed, _, _) = free_beds(&db, "CAR", 1).await[0];
    let patient = create_patient(&ped);
    let now = chrono::Utc::now().to_rfc3339();
    let r = ped.post(
        "/api/stays/admit",
        json!({
            "patient_id": patient, "bed_id": car_bed, "planned_start": now,
            "acknowledge": [], "reason": "scope probe",
        }),
    );
    assert!(
        matches!(r.status, 403 | 409),
        "a PED coordinator must not land a patient in CAR, got {}: {}",
        r.status,
        r.raw
    );
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM stays WHERE patient_id = $1",
            &[patient]
        )
        .await,
        0,
        "the refused admission must not have written a stay"
    );

    // The event stream authenticates before it upgrades: no ticket, no feed.
    assert_eq!(ws_handshake_status(srv.port, "/ws"), 401);
    assert_eq!(
        ws_handshake_status(srv.port, "/ws?ticket=not-a-real-ticket"),
        401
    );
    // An anonymous caller cannot mint a ticket either — the endpoint is not a
    // public door into the feed.
    assert_eq!(
        Api::anonymous(&format!("http://127.0.0.1:{}", srv.port))
            .post_empty("/api/auth/ws-ticket")
            .status,
        401,
        "minting a ticket must require a session"
    );

    let admin = anon.login("demo-admin", "admin-libre-2026");
    let token = admin.token.clone().unwrap();
    // The raw session token in the URL is refused outright. It used to work, and
    // it was the whole reason the long-lived credential appeared in proxy logs
    // and browser history. A valid session is not enough here: the *form* of
    // the credential is what is rejected.
    assert_eq!(
        ws_handshake_status(srv.port, &format!("/ws?token={token}")),
        401,
        "a session token in the URL must no longer open the event stream"
    );

    // A minted ticket does — and only once.
    let minted = admin.post_empty("/api/auth/ws-ticket");
    assert_eq!(minted.status, 200, "ticket mint failed: {}", minted.raw);
    assert!(
        minted.json()["expires_in"].as_i64().unwrap_or(0) > 0,
        "the response must say how long the ticket lives"
    );
    let ticket = minted.json()["ticket"]
        .as_str()
        .expect("the endpoint mints a ticket")
        .to_owned();
    assert_ne!(
        ticket, token,
        "the ticket must not be the session token itself"
    );
    assert_eq!(
        ws_handshake_status(srv.port, &format!("/ws?ticket={ticket}")),
        101,
        "a live ticket must be allowed to upgrade"
    );
    assert_eq!(
        ws_handshake_status(srv.port, &format!("/ws?ticket={ticket}")),
        401,
        "a spent ticket must not open a second socket"
    );
    // And the minted ticket is not usable as a bearer credential for the rest
    // of the API: it is scoped to the handshake and nothing else.
    assert_eq!(
        admin.with_token(&ticket).get("/api/auth/me").status,
        401,
        "a handshake ticket must not authenticate ordinary API calls"
    );

    db.close().await;
}

/// Drive the WebSocket handshake exactly as a browser would and report the
/// HTTP status of the upgrade response (101 = switched).
fn ws_handshake_status(port: u16, path: &str) -> u16 {
    use std::io::Write;
    let mut s = TcpStream::connect(("127.0.0.1", port)).expect("server is up");
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    write!(
        s,
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nUpgrade: websocket\r\n\
         Connection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
         Sec-WebSocket-Version: 13\r\n\r\n"
    )
    .unwrap();
    let mut buf = [0u8; 128];
    let n = s.read(&mut buf).expect("handshake response");
    let line = String::from_utf8_lossy(&buf[..n]).to_owned();
    let status_word = line.split_whitespace().nth(1).unwrap_or_default();
    status_word.parse().unwrap_or(0)
}

// ---------------------------------------------------------------------------
// Scenario 4b — the cookie session, and the CSRF check that comes with it
// ---------------------------------------------------------------------------

/// The session moved from a script-readable token to an `HttpOnly` cookie.
/// That closes one hole (an XSS cannot read the credential) and opens another
/// (the browser attaches the cookie to requests the page never made). So the
/// cookie path must be proven to *require* the CSRF echo, and the Bearer path
/// proven to still work — it has no such exposure, and it is how every
/// non-browser client keeps running through the transition.
#[tokio::test]
async fn cookie_session_requires_the_csrf_echo_and_bearer_does_not() {
    if !db_configured_or_skip("cookie_session_requires_the_csrf_echo_and_bearer_does_not") {
        return;
    }
    let _serial = lock();
    let srv = server().await;
    let anon = Api::anonymous(&srv.base);

    let login = anon.post(
        "/api/auth/login",
        json!({ "username": "demo-admin", "password": "admin-libre-2026" }),
    );
    assert_eq!(login.status, 200, "login failed: {}", login.raw);

    // --- the cookie that is handed out is the one that was specified ---
    let cookie = login
        .set_cookie
        .iter()
        .find(|c| c.starts_with("pm_session="))
        .cloned()
        .unwrap_or_else(|| {
            panic!(
                "login must set the session cookie, got {:?}",
                login.set_cookie
            )
        });
    // HttpOnly is the whole reason for the change: script cannot read it.
    assert!(
        cookie.contains("HttpOnly"),
        "session cookie must be HttpOnly: {cookie}"
    );
    // SameSite=Strict is the first CSRF layer — a cross-site request does not
    // carry this cookie at all.
    assert!(
        cookie.contains("SameSite=Strict"),
        "session cookie must be SameSite=Strict: {cookie}"
    );
    assert!(cookie.contains("Path=/"), "{cookie}");
    let lc = cookie.to_ascii_lowercase();
    assert!(
        lc.contains("max-age=") && !lc.contains("max-age=0"),
        "{cookie}"
    );
    // The harness runs plain HTTP, so `Secure` must be absent: setting it there
    // makes the browser discard the cookie and nothing works at all.
    assert!(
        !cookie.contains("Secure"),
        "no Secure on an http run: {cookie}"
    );

    let session_value = cookie
        .split(';')
        .next()
        .and_then(|s| s.strip_prefix("pm_session="))
        .map(str::to_owned)
        .expect("the session cookie carries a value");

    let csrf = login.json()["csrf_token"]
        .as_str()
        .expect("login must issue a csrf token")
        .to_owned();
    let token = login.json()["token"].as_str().unwrap().to_owned();
    assert!(!csrf.is_empty());
    assert_ne!(csrf, token, "the csrf token must not be the session token");
    assert_ne!(csrf, auth_hash(&token), "and not its bare hash either");

    // A cookie-only client: exactly what the browser is now.
    let by_cookie = anon.with_cookie(&format!("pm_session={session_value}"));

    // Reads ride on the cookie alone, and re-issue the csrf token so a lost
    // local copy is recoverable from the session itself.
    let me = by_cookie.get("/api/auth/me");
    assert_eq!(
        me.status, 200,
        "a cookie must authenticate a read: {}",
        me.raw
    );
    assert_eq!(me.json()["username"].as_str(), Some("demo-admin"));
    assert_eq!(
        me.json()["csrf_token"].as_str(),
        Some(csrf.as_str()),
        "/me must re-issue the same csrf token"
    );

    // A write with the cookie and no token is refused. This is the CSRF door,
    // and it is the control that makes the cookie safe to send automatically.
    let no_token = by_cookie.post_empty("/api/auth/ws-ticket");
    assert_eq!(
        no_token.status, 403,
        "a cookie write without X-CSRF-Token must be refused, got {}: {}",
        no_token.status, no_token.raw
    );

    // A wrong token is refused with the same status: the response must not tell
    // an attacker how close they got.
    let wrong = by_cookie
        .with_header("x-csrf-token", "deadbeef")
        .post_empty("/api/auth/ws-ticket");
    assert_eq!(
        wrong.status, 403,
        "a wrong csrf token must be refused: {}",
        wrong.raw
    );

    // The right token lets it through.
    let ok = by_cookie
        .with_header("x-csrf-token", &csrf)
        .post_empty("/api/auth/ws-ticket");
    assert_eq!(
        ok.status, 200,
        "the correct csrf token must let the write through: {}",
        ok.raw
    );
    assert!(
        ok.json()["ticket"].as_str().is_some_and(|t| !t.is_empty()),
        "the write must actually have happened: {}",
        ok.raw
    );

    // Bearer needs no csrf echo: a browser will not attach that header to a
    // cross-site request on its own, so the transport has no CSRF exposure.
    let bearer = anon.with_token(&token);
    let via_bearer = bearer.post_empty("/api/auth/ws-ticket");
    assert_eq!(
        via_bearer.status, 200,
        "bearer must work with no csrf token: {}",
        via_bearer.raw
    );

    // And Bearer wins when both are present: a stray cookie must never shadow
    // the credential the caller actually presented.
    let both = bearer.with_cookie(&format!("pm_session={session_value}"));
    assert_eq!(
        both.post_empty("/api/auth/ws-ticket").status,
        200,
        "bearer must take precedence over a cookie"
    );

    // Logout clears the cookie with the same Path/SameSite identity it was set
    // with — a cookie is identified by that pair, so a mismatched clear
    // silently removes nothing.
    let out = bearer.post_empty("/api/auth/logout");
    assert_eq!(out.status, 200, "logout failed: {}", out.raw);
    let cleared = out
        .set_cookie
        .iter()
        .find(|c| c.starts_with("pm_session="))
        .cloned()
        .unwrap_or_else(|| panic!("logout must clear the cookie, got {:?}", out.set_cookie));
    assert!(cleared.contains("Max-Age=0"), "{cleared}");
    assert!(
        cleared.contains("Path=/") && cleared.contains("SameSite=Strict"),
        "{cleared}"
    );

    // And the old cookie is dead: the session behind it is revoked.
    let after = by_cookie.get("/api/auth/me");
    assert_eq!(
        after.status, 401,
        "a revoked session must not authenticate: {}",
        after.raw
    );
}

/// The server's own token hash, for asserting the csrf token is
/// domain-separated rather than just `sha256(session)`.
fn auth_hash(raw: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(raw.as_bytes());
    hex::encode(h.finalize())
}

// ---------------------------------------------------------------------------
// Scenario 4c — export is a granted privilege, bounded by the caller's units
// ---------------------------------------------------------------------------

/// Export is the one read that leaves the building, so it gets two controls the
/// screens do not: an explicit flag saying the account may export at all, and
/// the unit scope deciding *what* it may take. Before this, the UI hid the
/// export tab behind the admin role while the endpoint answered for any
/// session — a control that exists only where it cannot be enforced.
#[tokio::test]
async fn export_requires_the_flag_and_stays_inside_the_units_you_were_given() {
    if !db_configured_or_skip("export_requires_the_flag_and_stays_inside_the_units_you_were_given")
    {
        return;
    }
    let _serial = lock();
    let srv = server().await;
    let db = pool().await;
    let anon = Api::anonymous(&srv.base);

    let admin = anon.login("demo-admin", "admin-libre-2026");
    // car-coord sees CAR and MED, and nothing else.
    let coord = anon.login("demo-car-coord", "coordinator-libre-2026");

    let coord_id: Uuid = sqlx::query_scalar("SELECT id FROM users WHERE username = 'demo-car-coord'")
        .fetch_one(&db)
        .await
        .expect("the seeded car-coord account exists");

    // --- the flag is off by default: the door is shut, on every dataset ---
    for path in ["/api/export", "/api/export/patients", "/api/export/stays"] {
        let r = coord.get(path);
        assert_eq!(
            r.status, 403,
            "a fresh account must not export {path}, got {}: {}",
            r.status, r.raw
        );
    }
    // The refusal is about the account, not the dataset: a name that does not
    // exist must not answer differently, or 403-vs-400 becomes a free
    // enumeration of the registry for someone who was never let in.
    assert_eq!(
        coord.get("/api/export/definitely_not_a_dataset").status,
        403,
        "the flag must be checked before the dataset name is resolved"
    );

    // Admins hold it implicitly, with no row switched on anywhere.
    assert_eq!(
        admin.get("/api/export").status,
        200,
        "an administrator must reach the registry without being granted anything"
    );

    // --- two patients: one lands inside the coordinator's units, one outside ---
    let tag = Uuid::now_v7().simple().to_string();
    let tag = tag.get(..8).expect("a uuid is at least 8 chars").to_owned();
    let inside_ref = format!("M4IN-{tag}");
    let outside_ref = format!("M4OUT-{tag}");

    let inside = create_patient_with_ref(&admin, &inside_ref);
    let outside = create_patient_with_ref(&admin, &outside_ref);

    let (car_bed, _, car_unit) = free_beds(&db, "CAR", 1).await[0];
    let (ped_bed, _, ped_unit) = free_beds(&db, "PED", 1).await[0];
    admit(&admin, inside, car_bed);
    admit(&admin, outside, ped_bed);

    // Sanity: the two really are in different units, or the rest proves nothing.
    assert_ne!(car_unit, ped_unit, "CAR and PED must be distinct units");

    // --- grant it, as an administrator ---
    let grant = admin.put(
        &format!("/api/admin/users/{coord_id}/export"),
        json!({ "allowed": true }),
    );
    assert_eq!(grant.status, 200, "grant failed: {}", grant.raw);
    assert_eq!(grant.json()["export_allowed"], json!(true));

    // It takes effect on the very next request, on the session that was
    // already open — the flag is read from the database per request, so a
    // revoked account cannot keep riding on a cached copy.
    let scoped = coord.get("/api/export/patients");
    assert_eq!(
        scoped.status, 200,
        "a granted coordinator must be able to export: {}",
        scoped.raw
    );
    assert!(
        scoped.raw.contains(&inside_ref),
        "the patient admitted to CAR must be in CAR's coordinator's export"
    );
    assert!(
        !scoped.raw.contains(&outside_ref),
        "a patient whose only stay is in PED must NOT appear in a CAR/MED \
         coordinator's export — that is the whole requirement. File was:\n{}",
        &scoped.raw[..scoped.raw.len().min(2000)]
    );

    // Asking for the other unit by name is refused, not silently honoured and
    // not silently dropped: a file that looks like the one requested and is
    // not one of those three is the worst possible answer.
    let reach = coord.get(&format!("/api/export/patients?units={ped_unit}"));
    assert_eq!(
        reach.status, 403,
        "narrowing to a unit outside the caller's scope must be refused: {}",
        reach.raw
    );

    // Narrowing to a unit the caller *does* hold is fine, and still excludes
    // the outsider.
    let narrowed = coord.get(&format!("/api/export/patients?units={car_unit}"));
    assert_eq!(
        narrowed.status, 200,
        "narrowing inside the scope must work: {}",
        narrowed.raw
    );
    assert!(narrowed.raw.contains(&inside_ref));
    assert!(!narrowed.raw.contains(&outside_ref));

    // The administrator sees both — proof that the exclusion above came from
    // the scope, and not from a query that simply returns nothing.
    let whole = admin.get("/api/export/patients");
    assert_eq!(whole.status, 200, "admin export failed: {}", whole.raw);
    assert!(
        whole.raw.contains(&inside_ref),
        "admin must see the CAR patient"
    );
    assert!(
        whole.raw.contains(&outside_ref),
        "admin must see the PED patient"
    );

    // --- a coordinator cannot grant it to themselves, or to anyone ---
    let selfgrant = coord.put(
        &format!("/api/admin/users/{coord_id}/export"),
        json!({ "allowed": true }),
    );
    assert_eq!(
        selfgrant.status, 403,
        "only an administrator may move this flag: {}",
        selfgrant.raw
    );

    // --- revoking lands immediately too ---
    let revoke = admin.put(
        &format!("/api/admin/users/{coord_id}/export"),
        json!({ "allowed": false }),
    );
    assert_eq!(revoke.status, 200, "revoke failed: {}", revoke.raw);
    assert_eq!(revoke.json()["export_allowed"], json!(false));
    assert_eq!(
        coord.get("/api/export/patients").status,
        403,
        "a revoked account must be shut out on its very next request"
    );

    // --- an administrator cannot be "revoked" with this flag ---
    // They hold export implicitly, so writing false would change nothing; the
    // route refuses rather than letting someone believe they had revoked it.
    let admin_id: Uuid = sqlx::query_scalar("SELECT id FROM users WHERE username = 'demo-admin'")
        .fetch_one(&db)
        .await
        .expect("the seeded admin exists");
    let on_admin = admin.put(
        &format!("/api/admin/users/{admin_id}/export"),
        json!({ "allowed": false }),
    );
    assert_eq!(
        on_admin.status, 400,
        "the flag must refuse to pretend it restricted an administrator: {}",
        on_admin.raw
    );

    // And the grant is auditable: both moves left a row behind.
    let audited: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log WHERE action IN ('user.export.granted', 'user.export.revoked') \
           AND detail->>'username' = 'demo-car-coord'",
    )
    .fetch_one(&db)
    .await
    .expect("the audit log is readable");
    assert!(
        audited >= 2,
        "granting and revoking export must each leave an audit trail, got {audited}"
    );
}

/// The same patient the UI creates, with a reference the test can search for
/// in an exported CSV.
fn create_patient_with_ref(api: &Api, reference: &str) -> Uuid {
    let r = api.post(
        "/api/patients",
        json!({
            "external_ref": reference,
            "first_name": "Milestone",
            "last_name": "Four",
            "sex": "female",
            "birth_date": "1975-03-03",
            "mobility_level": "autonomous",
            "profile_tags": [],
        }),
    );
    assert_eq!(r.status, 200, "create patient failed: {}", r.raw);
    Uuid::parse_str(r.json()["id"].as_str().expect("patient id")).expect("patient uuid")
}

// ---------------------------------------------------------------------------
// Scenario 4e — the patient directory is scoped; the cross-unit lookup is audited
// ---------------------------------------------------------------------------

/// The screen sibling of M4. `GET /api/patients` is now unit-scoped like the
/// export, so a ward coordinator browses their own wards' patients rather than
/// paging through the whole registry. Reaching someone outside those wards — the
/// patient you are about to admit, who has no stay anywhere yet — is the separate
/// `/search` path: deliberately not scoped, but it requires a term and audits
/// every call. The bounded surface is silent; the crossing surface is watched.
#[tokio::test]
async fn the_patient_directory_is_scoped_and_the_cross_unit_lookup_is_audited() {
    if !db_configured_or_skip(
        "the_patient_directory_is_scoped_and_the_cross_unit_lookup_is_audited",
    ) {
        return;
    }
    let _serial = lock();
    let srv = server().await;
    let db = pool().await;
    let anon = Api::anonymous(&srv.base);

    let admin = anon.login("demo-admin", "admin-libre-2026");
    // car-coord is scoped to CAR and MED. PED is outside the scope.
    let coord = anon.login("demo-car-coord", "coordinator-libre-2026");

    let tag = Uuid::now_v7().simple().to_string();
    let tag = tag.get(..8).expect("a uuid is at least 8 chars").to_owned();
    let car_ref = format!("SC-{tag}");
    let ped_ref = format!("SP-{tag}");
    let fresh_ref = format!("SF-{tag}");

    let in_car = create_patient_with_ref(&admin, &car_ref);
    let in_ped = create_patient_with_ref(&admin, &ped_ref);
    let _no_stay = create_patient_with_ref(&admin, &fresh_ref);

    let (car_bed, _, car_unit) = free_beds(&db, "CAR", 1).await[0];
    let (ped_bed, _, ped_unit) = free_beds(&db, "PED", 1).await[0];
    assert_ne!(car_unit, ped_unit, "CAR and PED must be distinct units");
    admit(&admin, in_car, car_bed);
    admit(&admin, in_ped, ped_bed);

    // --- the directory: in scope yes, out of scope no, no-stay no ---
    let dir = coord.get("/api/patients");
    assert_eq!(dir.status, 200, "directory read failed: {}", dir.raw);
    assert!(
        dir.raw.contains(&car_ref),
        "the CAR patient must be in CAR's coordinator's directory"
    );
    assert!(
        !dir.raw.contains(&ped_ref),
        "a patient whose only stay is in PED must NOT appear in a CAR/MED directory:\n{}",
        &dir.raw[..dir.raw.len().min(1500)]
    );
    assert!(
        !dir.raw.contains(&fresh_ref),
        "a patient with no stay is not in a unit-scoped directory (they use /search)"
    );

    // A query on the *directory* is a filter inside the scope, not a way out of
    // it. This is the assertion that keeps `list` and `search` honest.
    let dir_query = coord.get(&format!("/api/patients?q={ped_ref}"));
    assert_eq!(dir_query.status, 200);
    assert!(
        !dir_query.raw.contains(&ped_ref),
        "GET /api/patients?q= must NOT cross into another unit — that is /search's job"
    );
    assert!(
        coord
            .get(&format!("/api/patients?q={car_ref}"))
            .raw
            .contains(&car_ref),
        "a query inside the scope still works"
    );

    // --- the audited lookup: it does cross units, on purpose ---
    let find_ped = coord.get(&format!("/api/patients/search?q={ped_ref}"));
    assert_eq!(
        find_ped.status, 200,
        "cross-unit lookup failed: {}",
        find_ped.raw
    );
    assert!(
        find_ped.raw.contains(&ped_ref),
        "search must find the out-of-unit patient"
    );

    let find_fresh = coord.get(&format!("/api/patients/search?q={fresh_ref}"));
    assert_eq!(find_fresh.status, 200);
    assert!(
        find_fresh.raw.contains(&fresh_ref),
        "search must find a brand-new patient with no stay — this is the admission case"
    );

    // But it is not an enumeration door: no term, no answer.
    assert_eq!(
        coord.get("/api/patients/search").status,
        400,
        "a blank search must be refused — this is a lookup, not a dump"
    );
    assert_eq!(
        coord.get("/api/patients/search?q=%20%20").status,
        400,
        "a whitespace-only search must be refused too"
    );

    // --- unscoped roles see the whole directory, no-stay patients included ---
    let all = admin.get("/api/patients");
    assert_eq!(all.status, 200);
    assert!(
        all.raw.contains(&car_ref) && all.raw.contains(&ped_ref) && all.raw.contains(&fresh_ref),
        "an administrator browses everyone, including the patient with no stay"
    );

    // --- and the cross-unit lookups left a trail ---
    let audited: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log WHERE action = 'patient.search' \
           AND detail->>'q' IN ($1, $2)",
    )
    .bind(&ped_ref)
    .bind(&fresh_ref)
    .fetch_one(&db)
    .await
    .expect("the audit log is readable");
    assert!(
        audited >= 2,
        "each cross-unit lookup must be audited with its term, got {audited}"
    );
}

// ---------------------------------------------------------------------------
// Scenario 5 — bulk export is accountable
// ---------------------------------------------------------------------------

#[tokio::test]
async fn export_download_is_audited() {
    if !db_configured_or_skip("export_download_is_audited") {
        return;
    }
    let _serial = lock();
    let srv = server().await;
    let db = pool().await;
    let admin = Api::anonymous(&srv.base).login("demo-admin", "admin-libre-2026");

    let before: i64 =
        sqlx::query_scalar("SELECT count(*) FROM audit_log WHERE action = 'export.downloaded'")
            .fetch_one(&db)
            .await
            .unwrap();

    let r = admin.get("/api/export/patients");
    assert_eq!(r.status, 200, "export failed: {}", r.raw);
    assert!(
        r.content_type.contains("text/csv"),
        "expected CSV, got {}",
        r.content_type
    );
    assert!(!r.raw.lines().next().unwrap_or_default().is_empty());

    let after: i64 =
        sqlx::query_scalar("SELECT count(*) FROM audit_log WHERE action = 'export.downloaded'")
            .fetch_one(&db)
            .await
            .unwrap();
    assert!(
        after > before,
        "every bulk CSV download must leave an export.downloaded audit row"
    );

    let detail: Value = sqlx::query_scalar(
        "SELECT detail FROM audit_log WHERE action = 'export.downloaded'
          ORDER BY created_at DESC LIMIT 1",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(detail["dataset"], "patients");
    assert!(detail["rows"].is_number());

    db.close().await;
}

// ---------------------------------------------------------------------------
// The Plan Blanc victim chain: triage → routing → the two approval gates
// ---------------------------------------------------------------------------

/// A PB victim from the seeded pool, by code.
async fn pb_patient(db: &PgPool, code: &str) -> Uuid {
    sqlx::query_scalar::<_, Uuid>("SELECT id FROM patients WHERE pb_code = $1")
        .bind(code)
        .fetch_one(db)
        .await
        .unwrap_or_else(|_| panic!("PB patient {code} should exist in the seed"))
}

async fn unit_id(db: &PgPool, code: &str) -> Uuid {
    sqlx::query_scalar::<_, Uuid>("SELECT id FROM units WHERE code = $1")
        .bind(code)
        .fetch_one(db)
        .await
        .unwrap_or_else(|_| panic!("unit {code} should exist in the seed"))
}

/// Lift any crisis left running by an earlier test, so the one-active-activation
/// rule never makes a fresh test fail for a reason that is not its own.
fn clear_active_crisis(api: &Api) {
    let cur = api.get("/api/plan-blanc/current");
    if let Some(id) = cur.json()["id"].as_str() {
        let _ = api.post(
            &format!("/api/plan-blanc/{id}/lift"),
            json!({ "reason": "test cleanup" }),
        );
    }
}

/// Start a crisis and return its id.
///
/// `beds_requested` is mandatory since the creation form made the bed target
/// part of the order: a plan blanc without a stated number is refused. The
/// helper asks for a modest eight, the same size the seeded demo crisis runs.
fn start_crisis(api: &Api) -> Uuid {
    let r = api.post(
        "/api/plan-blanc/activate",
        json!({ "reason": "user-flow victim chain", "beds_requested": 8 }),
    );
    assert_eq!(r.status, 200, "activate failed: {}", r.raw);
    Uuid::parse_str(
        r.json()["activation"]["id"]
            .as_str()
            .expect("activation id"),
    )
    .expect("activation uuid")
}

#[tokio::test]
async fn victim_chain_triage_routes_to_target_unit() {
    if !db_configured_or_skip("victim_chain_triage_routes_to_target_unit") {
        return;
    }
    let _serial = lock();
    let srv = server().await;
    let db = pool().await;
    let crisis = Api::anonymous(&srv.base).login("demo-crisis", "crise-libre-2026");
    clear_active_crisis(&crisis);
    let activation = start_crisis(&crisis);

    // U1's rule is stationnaire → ARH, the accueil renforcé unit. A victim
    // triaged at U1 must land there as a real crisis stay.
    let victim = pb_patient(&db, "PB4-001").await;
    let u1 = unit_id(&db, "U1").await;
    let arh = unit_id(&db, "ARH").await;

    let t = crisis.post(
        &format!("/api/plan-blanc/{activation}/triage"),
        json!({ "patient_id": victim, "crisis_unit_id": u1, "severity": "urgent" }),
    );
    assert_eq!(t.status, 200, "triage failed: {}", t.raw);
    assert_eq!(t.json()["status"], "activated");
    assert_eq!(t.json()["admission_kind"], "stationnaire");
    assert_eq!(t.json()["approval_state"], "routed");
    assert_eq!(
        t.json()["placed_unit_id"].as_str().unwrap(),
        arh.to_string(),
        "U1 must route to ARH"
    );

    let stay = Uuid::parse_str(t.json()["stay_id"].as_str().expect("stay_id")).expect("stay uuid");
    let (bcp, act_id): (bool, Uuid) =
        sqlx::query_as("SELECT bcp, activation_id FROM stays WHERE id = $1")
            .bind(stay)
            .fetch_one(&db)
            .await
            .unwrap();
    assert!(bcp, "a crisis stay must carry the bcp flag");
    assert_eq!(
        act_id, activation,
        "the stay must be owned by this activation"
    );

    // 'none' is a decision: U2A creates no stay, but the victim is still traced.
    let victim2 = pb_patient(&db, "PB4-002").await;
    let u2a = unit_id(&db, "U2A").await;
    let t2 = crisis.post(
        &format!("/api/plan-blanc/{activation}/triage"),
        json!({ "patient_id": victim2, "crisis_unit_id": u2a, "severity": "minor" }),
    );
    assert_eq!(t2.status, 200, "U2A triage failed: {}", t2.raw);
    assert_eq!(t2.json()["status"], "not_taken");
    assert!(
        t2.json()["stay_id"].is_null(),
        "'none' must not create a stay"
    );

    crisis.post(
        &format!("/api/plan-blanc/{activation}/lift"),
        json!({ "reason": "test done" }),
    );
    db.close().await;
}

#[tokio::test]
async fn victim_chain_deviation_raises_supervision_and_four_eyes() {
    if !db_configured_or_skip("victim_chain_deviation_raises_supervision_and_four_eyes") {
        return;
    }
    let _serial = lock();
    let srv = server().await;
    let db = pool().await;
    let crisis = Api::anonymous(&srv.base).login("demo-crisis", "crise-libre-2026");
    let supervisor = Api::anonymous(&srv.base).login("demo-supervision", "supervision-libre-2026");
    clear_active_crisis(&crisis);
    let activation = start_crisis(&crisis);

    // Place a U1 victim into PSY instead of the rule's ARH: a deviation.
    let victim = pb_patient(&db, "PB4-003").await;
    let u1 = unit_id(&db, "U1").await;
    let psy = unit_id(&db, "PSY").await;

    let t = crisis.post(
        &format!("/api/plan-blanc/{activation}/triage"),
        json!({
            "patient_id": victim,
            "crisis_unit_id": u1,
            "severity": "critical",
            "override_unit_id": psy,
        }),
    );
    assert_eq!(t.status, 200, "override triage failed: {}", t.raw);
    assert_eq!(
        t.json()["approval_state"],
        "pending",
        "an override must be flagged pending"
    );
    let req = Uuid::parse_str(
        t.json()["supervision_request_id"]
            .as_str()
            .expect("supervision request id"),
    )
    .expect("request uuid");

    // The person who raised the deviation cannot clear it themselves.
    let self_approve = crisis.post(
        &format!("/api/plan-blanc/{activation}/supervision/{req}/approve"),
        json!({ "note": "let me approve my own" }),
    );
    assert_eq!(
        self_approve.status, 403,
        "four-eyes must block self-approval: {}",
        self_approve.raw
    );

    // A crisis_manager is not a supervision approver either.
    let wrong_role = crisis.post(
        &format!("/api/plan-blanc/{activation}/supervision/{req}/approve"),
        json!({}),
    );
    assert_eq!(
        wrong_role.status, 403,
        "crisis_manager must not approve supervision"
    );

    // The supervision cell clears it.
    let ok = supervisor.post(
        &format!("/api/plan-blanc/{activation}/supervision/{req}/approve"),
        json!({ "note": "validated" }),
    );
    assert_eq!(ok.status, 200, "supervision approve failed: {}", ok.raw);

    let status = text(
        &db,
        "SELECT status FROM pb_supervision_requests WHERE id = $1",
        &[req],
    )
    .await;
    assert_eq!(status, "approved");

    crisis.post(
        &format!("/api/plan-blanc/{activation}/lift"),
        json!({ "reason": "test done" }),
    );
    db.close().await;
}

#[tokio::test]
async fn recoupement_reconciles_identity_and_preserves_birth_name() {
    if !db_configured_or_skip("recoupement_reconciles_identity_and_preserves_birth_name") {
        return;
    }
    let _serial = lock();
    let srv = server().await;
    let db = pool().await;
    let crisis = Api::anonymous(&srv.base).login("demo-crisis", "crise-libre-2026");
    let recoupeur = Api::anonymous(&srv.base).login("demo-recoupement", "recoupement-libre-2026");
    clear_active_crisis(&crisis);
    let activation = start_crisis(&crisis);

    let victim = pb_patient(&db, "PB4-004").await;
    let birth_name_before = text(
        &db,
        "SELECT birth_name FROM patients WHERE id = $1",
        &[victim],
    )
    .await;
    assert_eq!(
        birth_name_before, "PB4-004",
        "the pool seeds birth_name = the PB code"
    );

    // Propose the real identity.
    let prop = crisis.post(
        &format!("/api/plan-blanc/{activation}/corrections"),
        json!({
            "patient_id": victim,
            "first_name": "Jeanne",
            "last_name": "Moreau",
            "sex": "female",
            "birth_date": "1985-03-12",
        }),
    );
    assert_eq!(prop.status, 200, "propose correction failed: {}", prop.raw);
    let cid = Uuid::parse_str(
        prop.json()["correction_id"]
            .as_str()
            .expect("correction id"),
    )
    .unwrap();

    // The proposer cannot approve their own proposal.
    let self_approve = crisis.post(
        &format!("/api/plan-blanc/{activation}/corrections/{cid}/approve"),
        json!({}),
    );
    assert_eq!(
        self_approve.status, 403,
        "four-eyes must block self-approval: {}",
        self_approve.raw
    );

    // A supervision approver is not a recoupement officer.
    let supervisor = Api::anonymous(&srv.base).login("demo-supervision", "supervision-libre-2026");
    let wrong_role = supervisor.post(
        &format!("/api/plan-blanc/{activation}/corrections/{cid}/approve"),
        json!({}),
    );
    assert_eq!(
        wrong_role.status, 403,
        "supervision_approver must not reconcile identity"
    );

    // The recoupement cell approves: the identity changes, the birth name stays.
    let ok = recoupeur.post(
        &format!("/api/plan-blanc/{activation}/corrections/{cid}/approve"),
        json!({ "note": "papers verified" }),
    );
    assert_eq!(ok.status, 200, "recoupement approve failed: {}", ok.raw);

    let (first, last, status, birth_name): (String, String, String, String) = sqlx::query_as(
        "SELECT first_name, last_name, identity_status, birth_name FROM patients WHERE id = $1",
    )
    .bind(victim)
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(first, "Jeanne");
    assert_eq!(last, "Moreau");
    assert_eq!(status, "reconciled");
    assert_eq!(
        birth_name, "PB4-004",
        "nom de naissance must never change — it keeps the PB code forever"
    );

    crisis.post(
        &format!("/api/plan-blanc/{activation}/lift"),
        json!({ "reason": "test done" }),
    );
    db.close().await;
}

#[tokio::test]
async fn reconciliation_checklist_tracks_what_blocks_return_to_normal() {
    if !db_configured_or_skip("reconciliation_checklist_tracks_what_blocks_return_to_normal") {
        return;
    }
    let _serial = lock();
    let srv = server().await;
    let db = pool().await;
    let crisis = Api::anonymous(&srv.base).login("demo-crisis", "crise-libre-2026");
    let supervisor = Api::anonymous(&srv.base).login("demo-supervision", "supervision-libre-2026");
    clear_active_crisis(&crisis);
    let activation = start_crisis(&crisis);

    // A deviation leaves an unresolved Supervision item and a live crisis stay.
    let victim = pb_patient(&db, "PB4-005").await;
    let u1 = unit_id(&db, "U1").await;
    let psy = unit_id(&db, "PSY").await;
    let t = crisis.post(
        &format!("/api/plan-blanc/{activation}/triage"),
        json!({
            "patient_id": victim,
            "crisis_unit_id": u1,
            "severity": "urgent",
            "override_unit_id": psy,
        }),
    );
    assert_eq!(t.status, 200, "triage failed: {}", t.raw);
    let req = Uuid::parse_str(t.json()["supervision_request_id"].as_str().unwrap()).unwrap();

    let rec = crisis.get(&format!("/api/plan-blanc/{activation}/reconciliation"));
    assert_eq!(rec.status, 200, "reconciliation failed: {}", rec.raw);
    assert_eq!(rec.json()["pending_supervision"], 1);
    assert_eq!(rec.json()["active_crisis_stays"], 1);
    assert_eq!(
        rec.json()["ready"],
        false,
        "an open deviation blocks return to normal"
    );

    // Approving the deviation clears the supervision item (the stay still
    // stands, so `ready` is still false until the patient is discharged).
    let ok = supervisor.post(
        &format!("/api/plan-blanc/{activation}/supervision/{req}/approve"),
        json!({ "note": "ok" }),
    );
    assert_eq!(ok.status, 200, "approve failed: {}", ok.raw);

    let rec2 = crisis.get(&format!("/api/plan-blanc/{activation}/reconciliation"));
    assert_eq!(
        rec2.json()["pending_supervision"],
        0,
        "the deviation is now cleared"
    );
    assert_eq!(
        rec2.json()["active_crisis_stays"],
        1,
        "the stay still occupies a bed"
    );

    crisis.post(
        &format!("/api/plan-blanc/{activation}/lift"),
        json!({ "reason": "test done" }),
    );
    db.close().await;
}

#[tokio::test]
async fn form_engine_scores_a_braden_fiche_and_freezes_during_crisis() {
    if !db_configured_or_skip("form_engine_scores_a_braden_fiche_and_freezes_during_crisis") {
        return;
    }
    let _serial = lock();
    let srv = server().await;
    let db = pool().await;
    let admin = Api::anonymous(&srv.base).login("demo-admin", "admin-libre-2026");
    let crisis = Api::anonymous(&srv.base).login("demo-crisis", "crise-libre-2026");
    clear_active_crisis(&crisis);

    // The seeded Braden template is active.
    let list = admin.get("/api/forms/templates?code=diagramme_soins");
    assert_eq!(list.status, 200, "list templates failed: {}", list.raw);
    let bradens = list.json().as_array().cloned().unwrap_or_default();
    assert!(
        !bradens.is_empty(),
        "the Braden template should be seeded active"
    );
    let braden_id = Uuid::parse_str(bradens[0]["id"].as_str().unwrap()).unwrap();

    // A patient to attach the fiche to.
    let patient = create_patient(&admin);

    // All six Braden subscales at 2 → total 12 → band "modere".
    let submit = admin.post(
        "/api/forms/responses",
        json!({
            "template_id": braden_id,
            "patient_id": patient,
            "answers": {
                "sensory": 2, "moisture": 2, "activity": 2,
                "mobility": 2, "nutrition": 2, "friction": 2
            }
        }),
    );
    assert_eq!(submit.status, 200, "submit response failed: {}", submit.raw);
    assert_eq!(submit.json()["score"], 12.0);
    assert_eq!(submit.json()["score_band"], "modere");

    // The response snapshot carries the schema, so it stands alone.
    let rid = Uuid::parse_str(submit.json()["response_id"].as_str().unwrap()).unwrap();
    let snap_has_schema: bool = sqlx::query_scalar(
        "SELECT (template_schema ? 'scoring') FROM form_responses WHERE id = $1",
    )
    .bind(rid)
    .fetch_one(&db)
    .await
    .unwrap();
    assert!(
        snap_has_schema,
        "the response must snapshot the template schema"
    );

    // During a live crisis, activating a new template version is refused.
    let activation = start_crisis(&crisis);
    let draft = admin.post(
        "/api/forms/templates",
        json!({
            "code": "diagramme_soins",
            "title": "Diagramme v2",
            "schema": {"sections": []}
        }),
    );
    assert_eq!(draft.status, 200, "create draft failed: {}", draft.raw);
    let draft_id = Uuid::parse_str(draft.json()["id"].as_str().unwrap()).unwrap();

    let frozen = admin.post(
        &format!("/api/forms/templates/{draft_id}/activate"),
        json!({}),
    );
    assert_eq!(
        frozen.status, 409,
        "activation must be frozen during a crisis: {}",
        frozen.raw
    );

    crisis.post(
        &format!("/api/plan-blanc/{activation}/lift"),
        json!({ "reason": "test done" }),
    );
    db.close().await;
}
