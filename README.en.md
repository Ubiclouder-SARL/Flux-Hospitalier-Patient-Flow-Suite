# Flux Hospitalier — Patient Flow Suite

**In most wards, the bed is decided over the phone, in a shared spreadsheet
locked by whoever opened it first, and by the one person who just knows.**
Flux Hospitalier answers that instead — *where the bed is, who may go in it, who
has to clear it* — in real time, on the ward's TV wall and on the coordinator's
phone.

*Une suite de pilotage logistique non médicale pour hôpital : lits, repas,
transports, services, hygiène, matériel, visites et plan blanc — un seul binaire
sur le serveur du service.*

![EUPL-1.2 licence](https://img.shields.io/badge/license-EUPL--1.2-blue)
![CI](https://github.com/Ubiclouder-SARL/Flux-Hospitalier---Patient-Flow-Suite/actions/workflows/ci.yml/badge.svg)
![locales](https://img.shields.io/badge/locales-fr%20en%20de%20es%20it%20nl%20pl-blue)
![dependencies](https://img.shields.io/badge/dependencies-100%25%20permissive-green)
![telemetry](https://img.shields.io/badge/telemetry-none-green)
![modules](https://img.shields.io/badge/modules-8-lightgrey)

![Bed cockpit — 129 beds, 95 free, 24 occupied, one tile per room and per bed](docs/images/cockpit-lits.jpg)

---

**Languages** — [Français](README.md) · [English](README.en.md) ·
[Deutsch](README.de.md) · [Español](README.es.md) · [Italiano](README.it.md) ·
[Nederlands](README.nl.md) · [Polski](README.pl.md)

## What it replaces

| The ward, this morning | With Flux Hospitalier |
|---|---|
| A shared bed spreadsheet, locked by whoever opened it | A bed status that is **computed**, never stored twice |
| "Do you know if a bed is coming free?" over the phone | The TV wall says it, the application proves it |
| Meal trays counted by hand before lunch | Tray counts, per unit and per meal |
| A room "cleared" because somebody said so | Release by a **named inspector**, timestamped |
| A surge plan improvised in a corridor | A **declared, reversible, journalled event** |

## The product contract

**Copy one folder / one executable onto the ward server and it runs** — no matter
how many modules are enabled. A single binary with the UI embedded inside it
(`rust-embed`), and a PostgreSQL database.

No agent to install on workstations. No SaaS. No dependency on any external
service: the ward's TV wall and the coordinator's phone talk to the same server,
and an internet outage changes nothing about the state of the beds.

## The boundary is an advantage, not a restriction

Flux Hospitalier **cannot** become a patient record. No diagnosis, no care, no
vital signs. The unit's clinical specialty is the only care-adjacent field, and it
is there to order the flows, not to treat anyone.

What that boundary buys — and no EMR module buys it:

- **No systems-architecture project.** The product never touches the medical
  record, so it does not collide with the architecture board, the EMR rewrite, or
  the eighteen-month acceptance cycle of a hospital module.
- **No health data to host.** What travels is logistics: a bed, a meal, a time
  slot, an entry right.
- **Deployable by the ward, not by IT.** One binary, one database, one afternoon.

The line is held by the product, not by the operator's goodwill:

| In scope | Out of scope |
|---|---|
| Which bed is free, reserved, being cleaned, blocked | What the patient has |
| Who sleeps in which room, with which companion | Vitals, treatments, prescriptions |
| How many trays at what time | Clinical diet (a diet is a menu option, not a diagnosis) |
| Who may enter, who is inside the building | Medical history |
| Which bed to open during a capacity crisis | The clinical decision to offload a patient |
| Which specialty is assigned to which unit | Billing, DRG |

**Will not be implemented:** clinical billing, pharmacy, imaging, payroll and HR,
CSSD, biomedical maintenance. A logistics field that turns into a medical record
is a bug, not a feature.

## The eight modules

| Module | What it answers |
|---|---|
| **Beds** | Who is where; which bed is free, reserved, being cleaned, blocked |
| **Meals** | Orders per patient and per meal, tray counts for the kitchen |
| **Transport** | Request queue, vehicle assignment, time slots |
| **Services** | External providers (hairdresser, chaplaincy…), appointments, rental and loan |
| **Hygiene** | Room turnover rounds, checklists, release by a named inspector |
| **Equipment** | Asset register, work orders, maintenance plans |
| **Visits** | Who may enter right now, who is inside the building |
| **Plan Blanc** | Triggering and lifting surge capacity, named recalls, journal |

**Capacity is not a module**: the forecast is a view over Beds. Plan Blanc is —
it is an **event**, with its own tables, its duration and its reversibility.

![Ward TV wall — "Service screens", one tile per bed, reserved in blue, occupied in red, free in green](docs/images/mur-tv-lits.jpg)

Three cross-cutting patterns are implemented **exactly once** and consumed by
several modules: **Lock** (block a bed), **Round** (one pass, one agent, one
timestamp), **Companion** (who sleeps with whom).

Hierarchy: `Hospital → Building → Division → Unit → Room → Bed`. Rooms are
single, double or open-space. Screens adapt to desktop, tablet and phone.

![Meals — ward orders, one choice per patient, counted in trays](docs/images/repas-commandes.jpg)

## Measured rather than promised

| What is measured | Value |
|---|---|
| Modules shipped, not announced | **8** |
| Automated tests — `cargo test --workspace` | **150** |
| Exportable datasets, scope checked row by row | **33** |
| UI locales audited by script, not by eye | **7** (fr / en / de / es / it / nl / pl) |
| Rust crates, checked licence by licence | **253**, 100 % permissive |
| Binaries to copy onto the ward server | **1** |

## Quick start

```bash
# Development database
docker compose up -d          # Postgres 16 on port 5433

# Front end (build it BEFORE the back end — the UI is embedded in the binary)
cd apps/ui && npm ci && npx vite build && cd ../..

# Back end
docker build -t pm-builder -f docker/Dockerfile.build .
docker run --rm -v "${PWD}:/src" \
  -v pm-cargo-registry:/usr/local/cargo/registry \
  -v pm-cargo-target:/target \
  -w /src pm-builder cargo build -p pm-server --target x86_64-unknown-linux-gnu

# Schema + demo dataset
docker run --rm --add-host=host.docker.internal:host-gateway \
  -v "${PWD}:/src" -v pm-cargo-target:/target -w /src pm-builder \
  /target/x86_64-unknown-linux-gnu/debug/flux-hospitalier \
  --database-url "postgres://pm:pm-dev@host.docker.internal:5433/fluxhospitalier" \
  migrate && \
docker run --rm --add-host=host.docker.internal:host-gateway \
  -v "${PWD}:/src" -v pm-cargo-target:/target -w /src pm-builder \
  /target/x86_64-unknown-linux-gnu/debug/flux-hospitalier \
  --database-url "postgres://pm:pm-dev@host.docker.internal:5433/fluxhospitalier" \
  seed --demo --force
```

Then **`https://localhost:8443`** (self-signed TLS by default — accept the local
certificate) — `admin` / `admin-libre-2026`. The demo dataset fills the hospital
with 129 beds and fictional patients: the screenshots above come from it, nothing
is staged for the gallery.

> ⚠️ **`--demo` creates 14 accounts with known passwords. Development only.**
> The executable prints them as it creates them. Never deploy a demo-seeded
> database in a hospital. See `SECURITY.md`.

⚠️ `--target x86_64-unknown-linux-gnu` changes the output path:
`target/x86_64-unknown-linux-gnu/debug/flux-hospitalier`, **not**
`target/debug/flux-hospitalier`. Running the second one runs a stale binary.

## Layout

```
crates/pm-core      domain: beds, rooms, units, RBAC, cross-cutting patterns
crates/pm-server    HTTP + WebSocket API, one router per module
apps/ui             seven-language React SPA (fr / en / de / es / it / nl / pl)
apps/desktop        Tauri shell (in progress)
docker/             build image, smoke scripts
scripts/            build / package / kiosk / harness on the Windows side
docs/               design plan, licence analysis, screenshots
```

The registry `crates/pm-server/src/modules.rs` is the **single source of truth**
for which modules exist. On the front end, `apps/ui/src/modules/index.ts` only
maps an `id` to a component. Adding a module means writing it into the registry,
without touching the core.

## Three non-negotiable conventions

- **Time is the hospital's local time**, not the browser's and not the server's.
  Everything goes through `apps/ui/src/hospitalTime.ts`. A clock that
  contradicts the ward's clock is worse than no clock at all.
- **Availability is never stored twice.** Modules lay and lift a `bed_blocks`
  (Lock); `beds.is_active` is *not* the maintenance switch.
- **A unit with no configured hours is closed**, not open. Reading silence
  permissively is the answer that hurts.

Other rules, every one of them born from a real bug, are in
[`CONTRIBUTING.md`](CONTRIBUTING.md).

## Gates

None of these commands is decorative; each one has already caught a real bug.

```bash
cargo test --workspace              # 150 tests
node scripts/i18n-audit.mjs         # missing keys, orphan keys, plural pairs
npx tsc -b --force                  # 0 type errors
node scripts/harness.ps1            # CRUD harness on a throwaway database
node scripts/import-test.mjs        # registry import harness
```

`i18n-audit.mjs` exists because a browser sweep only proves the states it
reached: an error string that only fires on a conflict can stay raw for months.

On Windows, native `cargo` is blocked by Smart App Control (`os error 4551`):
builds go through the `pm-builder` image, tests included.

## Contributing

A module arrives **by declaration** in `crates/pm-server/src/modules.rs`, not by
modifying the core: that is the acceptance test for whether the platform keeps its
promises. Code conventions, the gates and the reason for each are in
[`CONTRIBUTING.md`](CONTRIBUTING.md).

- Idea, question, bug: open an [issue](https://github.com/Ubiclouder-SARL/Flux-Hospitalier---Patient-Flow-Suite/issues)
- Security: **`info@ubiclouder.com`**, see [`SECURITY.md`](SECURITY.md)

## The software is free. Keeping it running is not.

Flux Hospitalier is EUPL-1.2: you copy it, you use it, you modify it, and you
owe us nothing. There is no licence to buy — the code is yours.

But a ward server runs for ten years. It needs security fixes, recovery after an
incident, the changes the ward asks for, and somebody to call at six in the
morning when the TV wall goes dark.

**Ubiclouder** stands behind the product: deployment on your premises, 100 % on
your own infrastructure, maintenance under an SLA, support and staff enablement.
A maintenance-and-availability contract, if you want one — not an obligation, an
option.

👉 **Request a quote** — [www.ubiclouder.com](https://www.ubiclouder.com/)
· ☎ **+352 27 99 78 51** (Monday–Friday, 9:00–18:00)

## Licence

**[EUPL-1.2](LICENSE)** — European Union Public Licence v. 1.2.
Copyright (c) 2026 ubiclouder. *Licensed under the EUPL.*

A chosen licence, not a default one: the product ships by copying a binary onto
the ward server, so the copyleft bites on every deployment; the text is authentic
in French and in 23 other languages, which changes how long a file takes to pass
in front of a hospital's legal department; Article 2 grants the licensor's
patents, which MIT would not have done; and Article 5 opens compatibility towards
GPL, AGPL, EPL, CeCILL, MPL and LiLiQ-R should a mixing need appear later.

It is also the licence European public administrations use with one another: a
public institution does not have to renegotiate what the Union has already
written.

The full comparison with MIT, Apache-2.0, BSD-3, MPL-2.0, GPL-3.0 and AGPL-3.0 —
run against the actual distribution model and against a dependency tree measured
at 253 crates, **100 % permissive** — is in
[`docs/license-analysis.md`](docs/license-analysis.md).

Third-party notices, including the 21 crates under `Unicode-3.0` whose text must
travel with the binaries, are in [`NOTICE`](NOTICE).

## Security

See [`SECURITY.md`](SECURITY.md): private reporting channel, threat model
(hospital LAN, no internet exposure), hardening for a real deployment, and what
does not count as a vulnerability.

## Historical note

This repository was initialised **after the fact**: phases A (bed presentation),
B (platform framework) and C (the six modules) were developed without history.
The state committed here is the verified-green end of phase C, plus the Plan Blanc
module. The design history itself is in
[`docs/hospital-suite-plan.md`](docs/hospital-suite-plan.md).
