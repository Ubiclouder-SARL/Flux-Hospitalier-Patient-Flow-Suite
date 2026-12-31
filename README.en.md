# Flux Hospitalier — Patient Flow Suite

A **non-clinical** patient flow suite for hospitals: beds, meals, transport, services, hygiene,
equipment, visits and surge planning. One executable on the ward server, a real-time interface on
the desktop, the phone and the ward's wall display.

![licence EUPL-1.2](https://img.shields.io/badge/licence-EUPL--1.2-blue)
![CI](https://github.com/Ubiclouder-SARL/Flux-Hospitalier-Patient-Flow-Suite/actions/workflows/ci.yml/badge.svg)
![locales](https://img.shields.io/badge/locales-fr%20en%20de%20es%20it%20nl%20pl-blue)
![telemetry](https://img.shields.io/badge/telemetry-none-green)

**Languages** — [Français](README.md) · [English](README.en.md) ·
[Deutsch](README.de.md) · [Español](README.es.md) · [Italiano](README.it.md) ·
[Nederlands](README.nl.md) · [Polski](README.pl.md)

![Bed cockpit](docs/images/cockpit-lits.jpg)

- **Pilot site:** CH Val-de-Marne.
- **Licence:** EUPL-1.2 — [LICENSE](LICENSE).
- **Security vulnerability:** [SECURITY.md](SECURITY.md), do not open a public issue.
- **Interface languages:** fr · en · de · es · it · nl · pl.

## What the product covers, and what it does not

| In scope | Out of scope |
|---|---|
| Administrative identity, room, bed, movements | Medical history, allergies, vitals, medication |
| Orders, transfers, deliveries, surge plan | Prescription, dosing |
| Meals, transport, hygiene, equipment, visits, services | Imaging, clinical reports |

No diagnosis, no care, no clinical data.

## Modules

| Module | Screens |
|---|---|
| **Beds** | Real-time cockpit, admission, bed requests, inter-ward negotiation, bookings, history, journal |
| **Meals** | Orders, kitchen, menus |
| **Transport** | Queue, schedule, fleet |
| **Services** | Appointments, weekly schedule, providers, rentals, catalog |
| **Hygiene** | Housekeeping board, rounds |
| **Equipment** | Work orders, register, plans |
| **Visits** | Reception lobby, visiting hours |
| **Surge plan** | Trigger, surge capacity, recalls, triage, supervision, dynamic forms, cross-checking, reconciliation, journal, stand-down |

All eight modules ship in the executable, with no paid option. What a user sees depends on their
role and their units, not on a licence.

## Quick start

No installation: the executable and its data fit in one folder, and the folder moves.

```powershell
.\flux-hospitalier.exe migrate
.\flux-hospitalier.exe seed
.\flux-hospitalier.exe serve --embedded
```

Interface: **https://localhost:8443** — sign in as `demo-admin` / `admin-libre-2026`, **change it
immediately**.

- `seed` inserts the shipped configuration (units, age bands, rules, demonstration accounts).
  `seed --demo` additionally adds fictional patients, stays and movements — for a demo or a test.
  `seed --no-demo-accounts` deactivates every `demo-*` account — `demo-admin` included — and drops
  their reminders from the login page. The only way in becomes the hospital's own administrator
  account; the seed creates one if the database has none. This is final: nothing reactivates the
  demo accounts.
- `serve` applies migrations at startup, so `migrate` is only needed once.
- `--embedded` starts the bundled PostgreSQL (created on first run). Without it, the application
  connects to the database given in `pm.toml` or `PM_DATABASE_URL`.
- To start over: `seed --force` (erases existing data).

Development database (testing, contributing): `docker compose up -d` provides PostgreSQL 16 on
port **5433**, matching the default URL `postgres://pm:pm-dev@localhost:5433/fluxhospitalier`.

## Commands

| Command | Effect |
|---|---|
| `migrate` | creates or updates the schema |
| `seed` | inserts the shipped configuration — `--demo`: fictional patients, `--force`: erase first, `--no-demo-accounts`: deactivate the `demo-*` accounts for good |
| `serve` | starts the server (HTTPS by default, automatic migrations) |
| `serve --embedded` | uses the bundled PostgreSQL cluster |
| `serve --http` | plain HTTP — trusted network only |
| `serve --host <name\|IP>` | adds a name or IP to the TLS certificate (repeatable) |
| `serve --no-migrate` | start without applying migrations |
| `backup -o <file>` | save the database to a file |
| `restore -i <file> [--yes]` | restore a backup |
| `db init \| start \| stop \| status \| url` | manage the bundled cluster |
| `ca show` | print the internal certificate authority's certificate |
| `ca trust-script [-o <file>]` | write the Windows script that installs that authority in the trust store |
| `update check \| apply` | update from a binary staged in the `update/` folder |
| `version` | print the version |

The certificate and the internal authority are generated on the first `serve`. To stop client
machines showing a warning: run `ca trust-script`, then run the generated script on each machine.
`--host` is needed when the server is reached by a name or IP other than `localhost`, `127.0.0.1`
or `::1`, which are always covered by the certificate.

## Configuration

A `pm.toml` file placed **next to the executable**, one key per line. Precedence: environment
variables, then `pm.toml`, then the defaults.

| Key | Default | Purpose |
|---|---|---|
| `database_url` | `postgres://pm:pm-dev@localhost:5433/fluxhospitalier` | PostgreSQL database |
| `bind_addr` | `0.0.0.0:8443` | listen address and port |
| `data_dir` | the executable's folder | data, backups, certificates |
| `tls` | `true` | HTTPS with the internal authority |
| `session_ttl_hours` | `12` | session lifetime |
| `max_failed_logins` | `8` | failures before an account is locked |
| `lockout_minutes` | `15` | lockout duration |
| `max_failed_logins_per_ip` | `30` | failures tolerated per IP address before throttling |
| `login_throttle_minutes` | `5` | counting window for per-IP failures |
| `request_sla_minutes` | `45` | how long a ward may take to answer a bed request before it escalates |
| `pg_port` | `15433` | bundled cluster port (loopback only) |
| `pg_bin_dir` | next to the executable, then `PATH` | where `initdb`, `pg_dump`, `psql` live |
| `gtm_id` | *(empty)* | Google Tag Manager container id. Empty = nothing is loaded from any third party |

Environment variables: `PM_DATABASE_URL`, `PM_BIND`, `PM_DATA_DIR`, `PM_TLS`, `PM_GTM_ID`,
`PM_PG_PORT`, `PM_PG_BIN`.

Created next to the executable: `postgres/` (bundled cluster), `backups/`, `db_password` (the
bundled cluster's password — treat it as a secret), `logs/`, and `update/` for an offline update.
Imported photos are limited to 4 per record and 5 MB per upload, then resized.

## Accounts, roles and permissions

An account has **one global role**, **one role per module** and **a list of units**. An empty unit
list means the whole hospital; otherwise the user only sees their own units and the patients they
care for.

| Role | Permission |
|---|---|
| `viewer` | read-only within their scope |
| `unit_coordinator` | places beds, places orders, runs their units; must request anything else |
| `bed_manager` | sees and arbitrates the whole hospital, approves deviations |
| `admin` | administration console, accounts, structure, rules, imports |

**CSV export:** a separate permission, **disabled by default**, granted user by user in
Administration → Users (the "Export allowed" column). Administrators hold it, and their checkbox
cannot be changed. An export never returns more rows than the caller can see on screen.

**Out-of-scope search:** a coordinator only lists patients of their own units. Finding anyone else
— an admission, a transport arriving from elsewhere — goes through search, which **requires a term
and is audited** (`patient.search`, with the term and the number of results).

## Administration console

Administration (administrators only): **Branding**, **Rules**, **Structure** (poles, units, rooms,
beds, specialties), **Age bands**, **Profile compatibility**, **Users**, **Block reasons**,
**Room types**, **Unit profiles**, **Data** (exportable and importable datasets, per account),
**Audit log**.

The placement engine never places anyone: it ranks every bed and explains each block, together with
the authority required to lift it. Block reasons, room types and unit profiles are set in this
console.

Accepted imports: reference data and patients only. Stays, housekeeping and orders are not
importable — they are the record of what happened.

## Display and access

- **Ward wall display**: `scripts\kiosk.ps1` opens the board full-screen, no chrome, no tabs, using
  the browser already installed (Edge or Chrome). Nothing to install.
- **Desktop and phone**: the site installs as a PWA (Chrome, Edge, Safari).
- **Dedicated display server** (`apps/desktop`, Tauri 2): optional, see
  [apps/desktop/README.md](apps/desktop/README.md).
  The step you must not skip before installing an `.exe` on a machine:
  `Set-AuthenticodeSignature -Certificate (Get-PfxCertificate .\code-signing.pfx) …`, otherwise
  Smart App Control blocks the file.

## Operational security

- HTTPS with an internal certificate authority from the first start; `--http` is explicitly
  reserved for a trusted network.
- Security headers and a strict Content-Security-Policy on every response.
- Session in an `httpOnly` cookie; the WebSocket token is single-use.
- Account lockout and per-IP throttling, configurable in `pm.toml`.
- Export requires an explicit permission and is bounded by the caller's unit scope.
- Audit logs readable in the console; telemetry by default: **none**.

The full list of controls, hardening steps and what is not considered a vulnerability is in
[SECURITY.md](SECURITY.md).

## Production deployment (Coolify)

The production image is built with `docker/Dockerfile.prod` (UI bundle + Rust binary in a
`debian-slim` image) and deployed with `docker-compose.coolify.yml`: two services, the app and
PostgreSQL. Coolify terminates TLS and routes your domain to the `app` service on port 8443;
the app itself answers plain HTTP (`serve --http`).

1. In Coolify: new project → resource type *Docker Compose* → this repository, file
   `docker-compose.coolify.yml`.
2. Set these in the Coolify environment: `POSTGRES_PASSWORD`, `PM_PUBLIC_URL` (the public
   origin, e.g. `https://demo.example.com`), then the SMTP relay: `SMTP_HOST`, `SMTP_PORT`
   (`465` = implicit TLS, `587` = STARTTLS), `SMTP_USER`, `SMTP_PASS`, and `LEAD_TO_EMAIL`
   (the team recipient, `info@ubiclouder.com` by default).
3. Deploy. The app migrates the database on start and shows the demo accounts (`demo-*`) until
   production mode has been switched on.

### Switching to production (irreversible)

The demo → production switch is an explicit command, and it is final:

    docker compose exec app flux-hospitalier promote --production

It wipes the demo data and demo accounts, drops every hosted demo database (`demo_*`), creates
the secure administrator defined by `PM_ADMIN_USERNAME` / `PM_ADMIN_PASSWORD` (12 characters
minimum) and writes the production marker. After that, nothing reactivates prospect collection
or the demo accounts.

## Documentation

- [docs/documentation-logistique.en.md](docs/documentation-logistique.en.md) — day-to-day use:
  beds, meals, transports, services, hygiene, equipment, visits.
- [docs/documentation-plan-blanc.en.md](docs/documentation-plan-blanc.en.md) — crisis management:
  triggering, capacity, call-ins, triage, cells, log, lifting.
- [docs/README.md](docs/README.md) — user documentation index (French and English).
- [SECURITY.md](SECURITY.md) — reporting a vulnerability, operational hardening, supported versions.
- [docs/security-release-2026-12-02.md](docs/security-release-2026-12-02.md) — controls applied in
  the latest security review, and the remaining items to watch.
- [apps/desktop/README.md](apps/desktop/README.md) — building and deploying the display server.
- [CONTRIBUTING.md](CONTRIBUTING.md) — only if you change the code.
