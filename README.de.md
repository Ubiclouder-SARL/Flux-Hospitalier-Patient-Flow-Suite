# Flux Hospitalier — Patient Flow Suite

**Nicht-klinische** Patient-Flow-Suite für Krankenhäuser: Betten, Verpflegung, Transporte,
Dienstleistungen, Hygiene, Material, Besuche und Krisenplanung. Eine einzige Datei auf dem
Server der Station, Echtzeit-Oberfläche am Arbeitsplatz, auf dem Telefon und an der Wandtafel.

![licence EUPL-1.2](https://img.shields.io/badge/licence-EUPL--1.2-blue)
![CI](https://github.com/Ubiclouder-SARL/Flux-Hospitalier-Patient-Flow-Suite/actions/workflows/ci.yml/badge.svg)
![locales](https://img.shields.io/badge/locales-fr%20en%20de%20es%20it%20nl%20pl-blue)
![telemetry](https://img.shields.io/badge/telemetrie-keine-green)

**Sprachen** — [Français](README.md) · [English](README.en.md) ·
[Deutsch](README.de.md) · [Español](README.es.md) · [Italiano](README.it.md) ·
[Nederlands](README.nl.md) · [Polski](README.pl.md)

![Betten-Cockpit](docs/images/cockpit-lits.jpg)

- **Pilothaus:** CH Val-de-Marne.
- **Lizenz:** EUPL-1.2 — [LICENSE](LICENSE).
- **Sicherheitslücke:** [SECURITY.md](SECURITY.md), kein öffentliches Issue eröffnen.
- **Oberflächensprachen:** fr · en · de · es · it · nl · pl.

## Was die Produkt abdeckt und was nicht

| Im Umfang | Außerhalb |
|---|---|
| Administrative Identität, Zimmer, Bett, Bewegungen | Vorgeschichte, Allergien, Vitalwerte, Medikamente |
| Bestellungen, Verlegungen, Lieferungen, Krisenplan | Verordnung, Dosierung |
| Verpflegung, Transport, Hygiene, Material, Besuche, Dienste | Bildgebung, Arztbriefe |

Keine Diagnose, keine Behandlung, keine klinischen Daten.

## Module

| Modul | Bildschirmen |
|---|---|
| **Betten** | Echtzeit-Cockpit, Aufnahme, Bettenanfragen, Abstimmung zwischen Stationen, Reservierungen, Verlauf, Protokoll |
| **Verpflegung** | Bestellungen, Küche, Menüs |
| **Transport** | Warteschlange, Planung, Fuhrpark |
| **Dienste** | Termine, Wochenplan, Anbieter, Vermietung, Katalog |
| **Hygiene** | Reinigungs-Tafel, Runden |
| **Material** | Aufträge, Register, Pläne |
| **Besuche** | Empfangshalle, Besuchszeiten |
| **Krisenplan** | Auslösung, Krisenkapazität, Aufgebote, Triage, Aufsicht, dynamische Formulare, Identitätsabgleich, Rückkehr zum Normalbetrieb, Protokoll, Aufhebung |

Alle acht Module sind in der Datei enthalten, ohne kostenpflichtige Option. Was ein Nutzer sieht,
hängt von seiner Rolle und seinen Einheiten ab, nicht von einer Lizenz.

## Schnelleinstieg

Keine Installation: Programm und Daten liegen in einem Ordner, und dieser Ordner ist verschiebbar.

```powershell
.\flux-hospitalier.exe migrate
.\flux-hospitalier.exe seed
.\flux-hospitalier.exe serve --embedded
```

Oberfläche: **https://localhost:8443** — Anmeldung `demo-admin` / `admin-libre-2026`, **sofort ändern**.

- `seed` einspielt die Auslieferungskonfiguration (Einheiten, Altersgruppen, Regeln,
  Demonstrationskonten). `seed --demo` fügt zusätzlich erfundene Patienten, Aufenthalte und
  Bewegungen hinzu — für eine Demo oder einen Test.
- `serve` wendet die Migrationen beim Start an: `migrate` ist nur einmal nötig.
- `--embedded` startet das mitgelieferte PostgreSQL (beim ersten Lauf angelegt). Ohne diese Option
  verbindet sich die Anwendung mit der in `pm.toml` oder `PM_DATABASE_URL` angegebenen Datenbank.
- Neustart bei Null: `seed --force` (löscht vorhandene Daten).

Datenbank für die Entwicklung (Tests, Mitarbeit): `docker compose up -d` stellt PostgreSQL 16 auf
Port **5433** bereit, entsprechend der Standard-URL
`postgres://pm:pm-dev@localhost:5433/fluxhospitalier`.

## Befehle

| Befehl | Wirkung |
|---|---|
| `migrate` | erstellt oder aktualisiert das Schema |
| `seed` | spielt die Auslieferungskonfiguration ein — `--demo`: erfundene Patienten, `--force`: vorher löschen, `--no-demo-accounts`: `demo-*`-Konten deaktivieren |
| `serve` | startet den Server (standardmäßig HTTPS, automatische Migrationen) |
| `serve --embedded` | nutzt das mitgelieferte PostgreSQL-Cluster |
| `serve --http` | einfaches HTTP — nur in einem vertrauenswürdigen Netz |
| `serve --host <Name\|IP>` | ergänzt einen Namen oder eine IP im TLS-Zertifikat (wiederholbar) |
| `serve --no-migrate` | starten ohne Migrationen |
| `backup -o <Datei>` | sichert die Datenbank in eine Datei |
| `restore -i <Datei> [--yes]` | spielt eine Sicherung ein |
| `db init \| start \| stop \| status \| url` | verwaltet das mitgelieferte Cluster |
| `ca show` | zeigt das Zertifikat der internen Zertifizierungsstelle |
| `ca trust-script [-o <Datei>]` | schreibt das Windows-Skript, das diese Stelle in den Vertrauensspeicher einträgt |
| `update check \| apply` | aktualisiert anhand einer im Ordner `update/` abgelegten Datei |
| `version` | zeigt die Version |

Zertifikat und interne Zertifizierungsstelle werden beim ersten `serve` erzeugt. Damit die
Arbeitsplätze keine Warnung anzeigen: `ca trust-script` ausführen und das Skript auf jedem
Arbeitsplatz starten. `--host` wird benötigt, wenn der Server über einen anderen Namen oder eine
andere IP als `localhost`, `127.0.0.1` oder `::1` erreicht wird — diese drei sind immer abgedeckt.

## Konfiguration

Die Datei `pm.toml` liegt **neben dem Programm**, ein Schlüssel pro Zeile. Reihenfolge:
Umgebungsvariablen, dann `pm.toml`, dann die Standardwerte.

| Schlüssel | Standard | Zweck |
|---|---|---|
| `database_url` | `postgres://pm:pm-dev@localhost:5433/fluxhospitalier` | PostgreSQL-Datenbank |
| `bind_addr` | `0.0.0.0:8443` | Listen-Adresse und Port |
| `data_dir` | Ordner des Programms | Daten, Sicherungen, Zertifikate |
| `tls` | `true` | HTTPS mit der internen Zertifizierungsstelle |
| `session_ttl_hours` | `12` | Sitzungsdauer |
| `max_failed_logins` | `8` | Fehlversuche vor der Kontosperrung |
| `lockout_minutes` | `15` | Dauer der Sperrung |
| `max_failed_logins_per_ip` | `30` | Fehlversuche pro IP-Adresse vor der Drosselung |
| `login_throttle_minutes` | `5` | Zählfenster der Fehlversuche pro IP |
| `request_sla_minutes` | `45` | Antwortfrist einer Station vor der Eskalation einer Bettenanfrage |
| `pg_port` | `15433` | Port des mitgelieferten Clusters (nur Loopback) |
| `pg_bin_dir` | neben dem Programm, dann `PATH` | Speicherort von `initdb`, `pg_dump`, `psql` |
| `gtm_id` | *(leer)* | Google-Tag-Manager-Behälterkennung. Leer = nichts wird von Dritten geladen |

Umgebungsvariablen: `PM_DATABASE_URL`, `PM_BIND`, `PM_DATA_DIR`, `PM_TLS`, `PM_GTM_ID`,
`PM_PG_PORT`, `PM_PG_BIN`.

Neben dem Programm angelegt: `postgres/` (mitgeliefertes Cluster), `backups/`, `db_password`
(Passwort des mitgelieferten Clusters — wie ein Geheimnis behandeln), `logs/` und `update/` für
ein Offline-Update. Hochgeladene Fotos sind auf 4 pro Datensatz und 5 MB beim Senden begrenzt und
werden neu skaliert.

## Konten, Rollen und Rechte

Ein Konto hat **eine globale Rolle**, **eine Rolle je Modul** und **eine Liste von Einheiten**.
Eine leere Einheitenliste bedeutet das ganze Krankenhaus; sonst sieht der Nutzer nur seine eigenen
Einheiten und die dort betreuten Patienten.

| Rolle | Recht |
|---|---|
| `viewer` | Lesen im eigenen Umfang |
| `unit_coordinator` | vergibt Betten, bestellt, führt seine Einheiten; alles andere muss angefragt werden |
| `bed_manager` | sieht und entscheidet für das ganze Krankenhaus, genehmigt Abweichungen |
| `admin` | Administrationskonsole, Konten, Struktur, Regeln, Importe |

**CSV-Export:** ein gesondertes Recht, **standardmäßig deaktiviert**, einzeln in Administration →
Benutzer zu vergeben (Spalte „Export erlaubt“). Administratoren haben es, ihr Ankreuzfeld ist nicht
änderbar. Ein Export liefert niemals mehr Zeilen, als der Aufrufende auf dem Bildschirm sieht.

**Suche außerhalb des Umfangs:** ein Koordinator listet nur Patienten der eigenen Einheiten. Wer
anderes finden will — eine Aufnahme, ein Transport von anderswo — nutzt die Suche, die einen
Begriff **erfordert und protokolliert wird** (`patient.search`, mit Begriff und Trefferzahl).

## Administrationskonsole

Administration (nur Administratoren): **Marke**, **Regeln**, **Struktur** (Pole, Einheiten,
Zimmer, Betten, Spezialgebiete), **Altersgruppen**, **Profilkompatibilität**, **Benutzer**,
**Sperrgründe**, **Zimmertypen**, **Profildienste**, **Daten** (exportier- und importierbare
Datensätze, je Konto), **Audit-Protokoll**.

Die Belegungsengine setzt niemanden: sie ordnet alle Betten und erklärt jede Sperre samt der
Berechtigung, die zu ihrer Aufhebung nötig ist. Sperrgründe, Zimmertypen und Profildienste werden
hier gepflegt.

Akzeptierte Importe: nur Stammdaten und Patienten. Aufenthalte, Reinigungen und Bestellungen sind
nicht importierbar — sie sind der Nachweis dessen, was geschehen ist.

## Anzeige und Zugriff

- **Wandtafel der Station:** `scripts\kiosk.ps1` öffnet die Tafel vollflächig, ohne Leiste und Tabs,
  mit dem bereits installierten Browser (Edge oder Chrome). Nichts zu installieren.
- **Arbeitsplatz und Telefon:** die Seite ist als PWA installierbar (Chrome, Edge, Safari).
- **Dedizierter Anzeigeserver** (`apps/desktop`, Tauri 2): optional, siehe
  [apps/desktop/README.md](apps/desktop/README.md).
  Der Schritt, der vor der Installation einer `.exe` nicht fehlen darf:
  `Set-AuthenticodeSignature -Certificate (Get-PfxCertificate .\code-signing.pfx) …`, sonst blockiert
  Smart App Control die Datei.

## Sicherheit im Betrieb

- HTTPS mit interner Zertifizierungsstelle ab dem ersten Start; `--http` ausdrücklich nur für ein
  vertrauenswürdiges Netz.
- Sicherheits-Header und strenge Content-Security-Policy auf jeder Antwort.
- Sitzung in einem `httpOnly`-Cookie; das WebSocket-Token ist einmalig gültig.
- Kontosperrung und Drosselung pro IP-Adresse, in `pm.toml` einstellbar.
- Export erfordert ein ausdrückliches Recht und bleibt im Einheitenumfang des Aufrufenden.
- Audit-Protokolle in der Konsole einsehbar; Telemetrie standardmäßig: **keine**.

Die vollständige Liste der Kontrollen, der Härtung und dessen, was nicht als Sicherheitslücke gilt,
steht in [SECURITY.md](SECURITY.md).

## Produktionsbetrieb (Coolify)

Das Produktions-Image wird mit `docker/Dockerfile.prod` gebaut (UI-Bundle + Rust-Binary in einem
`debian-slim`-Image) und mit `docker-compose.coolify.yml` deployed: zwei Dienste, die App und
PostgreSQL. Coolify terminiert TLS und leitet Ihre Domain zum Dienst `app` auf Port 8443; die
App selbst antwortet auf schlichtem HTTP (`serve --http`).

1. In Coolify: neues Projekt → Ressourcentyp *Docker Compose* → dieses Repository, Datei
   `docker-compose.coolify.yml`.
2. Tragen Sie in der Coolify-Umgebung ein: `POSTGRES_PASSWORD`, `PM_PUBLIC_URL` (öffentliche
   Origin, z. B. `https://demo.example.com`), dann den SMTP-Relay: `SMTP_HOST`, `SMTP_PORT`
   (`465` = implizites TLS, `587` = STARTTLS), `SMTP_USER`, `SMTP_PASS` und `LEAD_TO_EMAIL`
   (Team-Postfach, standardmäßig `info@ubiclouder.com`).
3. Deployen. Die App migriert die Datenbank beim Start und zeigt die Demo-Konten (`demo-*`),
   bis der Produktionsmodus aktiviert wurde.

### Umschaltung auf Produktion (irreversibel)

Der Schalter Demo → Produktion ist ein expliziter Befehl — und endgültig:

    docker compose exec app flux-hospitalier promote --production

Er löscht Demo-Daten und Demo-Konten, verwirft alle gehosteten Demo-Datenbanken (`demo_*`),
erstellt den sicheren Administrator aus `PM_ADMIN_USERNAME` / `PM_ADMIN_PASSWORD` (mindestens
12 Zeichen) und schreibt den Produktions-Marker. Danach reaktiviert nichts mehr die
Prospecten-Erfassung oder die Demo-Konten.

## Dokumentation

- [SECURITY.md](SECURITY.md) — Meldung einer Schwachstelle, Betriebshärtung, unterstützte Versionen.
- [docs/security-release-2026-12-02.md](docs/security-release-2026-12-02.md) — in der letzten
  Sicherheitsprüfung umgesetzte Kontrollen und verbleibende Beobachtungspunkte.
- [apps/desktop/README.md](apps/desktop/README.md) — Bau und Bereitstellung des Anzeigeservers.
- [CONTRIBUTING.md](CONTRIBUTING.md) — nur bei Änderungen am Code.
