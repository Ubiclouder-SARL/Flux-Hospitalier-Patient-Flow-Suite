# Flux Hospitalier — Patient Flow Suite

**In den meisten Stationen entscheidet sich das Bett am Telefon, in einer
gemeinsam genutzten Tabelle, die bei dem gesperrt ist, der sie geöffnet hat, und
bei der einen Person, die es einfach weiß.** Flux Hospitalier antwortet
stattdessen — *wo das Bett ist, wer hinein darf, wer es frei machen muss* — in
Echtzeit, auf der TV-Wand der Station wie auf dem Telefon der Koordinatorin.

*Non-clinical patient flow suite for hospitals: beds, meals, transport, services,
hygiene, equipment, visits and surge planning — one binary on the ward server.*

![Lizenz EUPL-1.2](https://img.shields.io/badge/Lizenz-EUPL--1.2-blue)
![CI](https://github.com/Ubiclouder-SARL/Flux-Hospitalier---Patient-Flow-Suite/actions/workflows/ci.yml/badge.svg)
![UI-Sprachen fr en de es it nl pl](https://img.shields.io/badge/UI--Sprachen-fr%20en%20de%20es%20it%20nl%20pl-blue)
![Abhängigkeiten 100 % permissiv](https://img.shields.io/badge/Abh%C3%A4ngigkeiten-100%25%20permissiv-green)
![Telemetrie keine](https://img.shields.io/badge/Telemetrie-keine-green)
![Module 8](https://img.shields.io/badge/Module-8-lightgrey)

![Betten-Cockpit — 129 Betten, 95 frei, 24 belegt, eine Kachel pro Zimmer und pro Bett](docs/images/cockpit-lits.jpg)

---

**Sprachen** — [Français](README.md) · [English](README.en.md) ·
**Deutsch** · [Español](README.es.md) · [Italiano](README.it.md) ·
[Nederlands](README.nl.md) · [Polski](README.pl.md)

**Inhaltsverzeichnis** — [Was es ersetzt](#was-es-ersetzt) ·
[Der Produktvertrag](#der-produktvertrag) ·
[Die Grenze](#die-grenze-ist-ein-vorteil-keine-einschr%C3%A4nkung) ·
[Module](#die-acht-module) ·
[Zahlen](#gepr%C3%BCft-statt-versprochen) ·
[Schnellstart](#schnellstart) · [Lizenz](#lizenz)

## Was es ersetzt

| Die Station, heute Morgen | Mit Flux Hospitalier |
|---|---|
| Eine gemeinsam genutzte Betttabelle, gesperrt bei dem, der sie geöffnet hat | Ein **berechneter** Bettenstatus, nie zweimal gespeichert |
| „Weißt du, ob ein Bett frei wird?“ am Telefon | Die TV-Wand sagt es, die Anwendung belegt es |
| Vor dem Mittagessen von Hand gezählte Tabletts | Die Zählung in Tabletts, pro Einheit und pro Mahlzeit |
| Das „freigegebene“ Zimmer, weil jemand es so entschieden hat | Freigabe durch einen **benannten Inspektor**, mit Zeitstempel |
| Der auf dem Flur improvisierte Plan Blanc (Notfallplan für Überkapazität) | Ein **deklariertes, umkehrbares, protokolliertes** Ereignis |

## Der Produktvertrag

**Ein Ordner / eine ausführbare Datei auf den Server der Station kopieren, und es
läuft** — unabhängig davon, wie viele Module aktiviert sind. Ein einziges Binary,
die UI darin eingebettet (`rust-embed`), eine PostgreSQL-Datenbank.

Kein Agent, der auf den Arbeitsplätzen installiert werden muss. Kein SaaS. Keine
Abhängigkeit von einem externen Dienst: Die TV-Wand der Station und das Telefon
der Koordinatorin sprechen mit demselben Server, und ein Internet-Ausfall ändert
nichts am Zustand der Betten.

## Die Grenze ist ein Vorteil, keine Einschränkung

Flux Hospitalier **kann** kein Patientendossier werden. Keine Diagnose, keine
Behandlung, keine Vitalwerte. Die Fachrichtung der Station ist das einzige Feld
mit Bezug zur Versorgung, und es dient dazu, die Patientenflüsse zu ordnen, nicht
zu behandeln.

Was diese Grenze einbringt — und was kein KIS-Modul einbringt:

- **Kein Systemarchitektur-Projekt.** Das Produkt fasst die Patientenakte nicht
  an: Es kollidiert weder mit dem Architekturkomitee, noch mit der Neuentwicklung
  der digitalen Patientenakte, noch mit dem achtzehnmonatigen Abnahmezyklus eines
  Krankenhausmoduls.
- **Keine Gesundheitsdaten, die gehostet werden müssen.** Was umläuft, ist
  logistisch: ein Bett, eine Mahlzeit, ein Zeitfenster, ein Zutrittsrecht.
- **Von der Station deploybar, nicht von der IT.** Ein Binary, eine Datenbank,
  ein Nachmittag.

Sie wird vom Produkt gehalten, nicht vom guten Willen des Betreibers:

| Im Umfang | Außerhalb des Umfangs |
|---|---|
| Welches Bett frei, reserviert, in Reinigung, gesperrt ist | Was der Patient hat |
| Wer in welchem Zimmer schläft, mit welcher Begleitperson | Vitalwerte, Behandlungen, Verordnungen |
| Wie viele Tabletts zu welcher Uhrzeit | Klinische Diät (die Diät ist eine Menüoption, keine Diagnose) |
| Wer eintreten darf, wer im Gebäude ist | Krankengeschichte |
| Welches Bett während einer Kapazitätskrise geöffnet wird | Die klinische Entscheidung, einen Patienten zu verlegen |
| Welche Fachrichtung welcher Einheit zugeordnet ist | Abrechnung, GHM/DRG |

**Nicht implementiert werden:** klinische Abrechnung, Apotheke, Bildgebung, Lohn
und Personal, Sterilgutversorgung (CSSD), biomedizinische Wartung. Ein
logistisches Feld, das zur Patientenakte wird, ist ein Bug, kein Feature.

## Die acht Module

| Modul | Was es beantwortet |
|---|---|
| **Betten** | Wer ist wo, welches Bett frei, reserviert, in Reinigung, gesperrt ist |
| **Verpflegung** | Bestellungen pro Patient und pro Mahlzeit, Tablettzählung für die Küche |
| **Transporte** | Warteschlange der Anfragen, Zuteilung auf Fahrzeuge, Zeitfenster |
| **Dienste** | Externe Dienstleister (Friseur, Seelsorge…), Termine, Miete und Verleih |
| **Hygiene** | Zimmerwechsel-Runden, Checkliste, Freigabe durch einen benannten Inspektor |
| **Geräte** | Geräteverzeichnis, Arbeitsaufträge, Wartungspläne |
| **Besuche** | Wer darf gerade eintreten, wer ist im Gebäude |
| **Plan Blanc** (Notfallplan bei Überkapazität) | Auslösung und Aufhebung der Überkapazität, namentliche Rückrufe, Protokoll |

**Kapazität ist kein Modul**: die Vorschau ist eine Sicht auf Betten. Der Plan
Blanc schon — er ist ein **Ereignis**, mit eigenen Tabellen, eigener Dauer und
eigener Umkehrbarkeit.

![TV-Wand der Station — „Service-Bildschirme“, eine Kachel pro Bett, reserviert in Blau, belegt in Rot, frei in Grün](docs/images/mur-tv-lits.jpg)

Drei übergreifende Muster sind **genau einmal** implementiert und werden von
mehreren Modulen genutzt: **Sperre** (ein Bett blockieren), **Runde** (ein
Durchgang, ein Mitarbeiter, ein Zeitstempel), **Begleitperson** (wer schläft mit
wem).

Hierarchie: `Krankenhaus → Gebäude → Bereich → Einheit → Zimmer → Bett`. Die
Zimmer sind Einzel-, Doppel- oder Open-Space-Zimmer. Die Bildschirme passen sich
an Desktop, Tablet und Telefon an.

![Verpflegung — Bestellungen der Station, eine Wahl pro Patient, gezählt in Tabletts](docs/images/repas-commandes.jpg)

## Geprüft statt versprochen

| Was gemessen wird | Wert |
|---|---|
| Gelieferte Module, nicht angekündigte | **8** |
| Automatisierte Tests — `cargo test --workspace` | **150** |
| Exportierbare Datensätze, Zeile für Zeile geprüfter Umfang | **33** |
| UI-Locales, per Skript auditiert, nicht mit dem Auge | **7** (fr / en / de / es / it / nl / pl) |
| Rust-Crates, Lizenz für Lizenz geprüft | **253**, 100 % permissiv |
| Binaries, die auf den Server der Station kopiert werden | **1** |

## Schnellstart

```bash
# Entwicklungsdatenbank
docker compose up -d          # Postgres 16 auf Port 5433

# Frontend (VOR dem Backend bauen — die UI ist ins Binary eingebettet)
cd apps/ui && npm ci && npx vite build && cd ../..

# Backend
docker build -t pm-builder -f docker/Dockerfile.build .
docker run --rm -v "${PWD}:/src" \
  -v pm-cargo-registry:/usr/local/cargo/registry \
  -v pm-cargo-target:/target \
  -w /src pm-builder cargo build -p pm-server --target x86_64-unknown-linux-gnu

# Schema + Demo-Datensatz
docker run --rm --add-host=host.docker.internal:host-gateway \
  -v "${PWD}:/src" -v pm-cargo-target:/target -w /src pm-builder \
  /target/x86_64-unknown-linux-gnu/debug/patient-management \
  --database-url "postgres://pm:pm-dev@host.docker.internal:5433/patientmgmt" \
  migrate && \
docker run --rm --add-host=host.docker.internal:host-gateway \
  -v "${PWD}:/src" -v pm-cargo-target:/target -w /src pm-builder \
  /target/x86_64-unknown-linux-gnu/debug/patient-management \
  --database-url "postgres://pm:pm-dev@host.docker.internal:5433/patientmgmt" \
  seed --demo --force
```

Dann **`https://localhost:8443`** (standardmäßig selbst signiertes TLS — das
lokale Zertifikat akzeptieren) — `admin` / `admin-libre-2026`. Der
Demo-Datensatz füllt das Krankenhaus mit 129 Betten und fiktiven Patienten: Die
Screenshots oben stammen daher, nichts ist für die Galerie simuliert.

> ⚠️ **`--demo` erzeugt 14 Konten mit bekanntem Passwort. Nur für die
> Entwicklung.** Die ausführbare Datei druckt sie beim Anlegen selbst aus.
> Niemals eine demo-geseedete Datenbank in einem Krankenhaus deployen. Siehe
> `SECURITY.md`.

⚠️ `--target x86_64-unknown-linux-gnu` ändert den Ausgabepfad:
`target/x86_64-unknown-linux-gnu/debug/patient-management`, **nicht**
`target/debug/patient-management`. Wer das zweite startet, führt ein veraltetes
Binary aus.

## Organisation

```
crates/pm-core      Domäne: Betten, Zimmer, Einheiten, RBAC, übergreifende Muster
crates/pm-server    HTTP- + WebSocket-API, ein Router pro Modul
apps/ui             siebensprachige React-SPA (fr / en / de / es / it / nl / pl)
apps/desktop        Tauri-Shell (in Arbeit)
docker/             Build-Image, Smoke-Skripte
scripts/            Build / Package / Kiosk / Harness auf der Windows-Seite
docs/               Designplan, Lizenzanalyse, Screenshots
```

Das Register `crates/pm-server/src/modules.rs` ist die **einzige Quelle der
Wahrheit** dafür, welche Module existieren. Auf der Frontend-Seite mappt
`apps/ui/src/modules/index.ts` nur eine `id` auf eine Komponente. Ein Modul
hinzufügen heißt, es ins Register schreiben, ohne den Kern anzufassen.

## Drei nicht verhandelbare Konventionen

- **Die Zeit ist die lokale Zeit des Krankenhauses**, nicht die des Browsers und
  nicht die des Servers. Alles läuft über `apps/ui/src/hospitalTime.ts`. Eine Uhr,
  die der Uhr der Station widerspricht, ist schlimmer als keine Uhr.
- **Eine Verfügbarkeit wird nie zweimal gespeichert.** Module setzen und lösen
  einen `bed_blocks` (Sperre); `beds.is_active` ist *nicht* der Wartungsschalter.
- **Eine Einheit ohne konfigurierte Öffnungszeiten ist geschlossen**, nicht offen.
  Stille großzügig zu lesen, ist die Antwort, die verletzt.

Weitere Regeln, jede einzelne aus einem echten Bug, stehen in
[`CONTRIBUTING.md`](CONTRIBUTING.md).

## Gates

Keines dieser Kommandos ist Dekoration; jedes hat schon einen echten Bug gefangen.

```bash
cargo test --workspace              # 150 Tests
node scripts/i18n-audit.mjs         # fehlende Schlüssel, verwaiste Schlüssel, Pluralpaare
npx tsc -b --force                  # 0 Typfehler
node scripts/harness.ps1            # CRUD-Harness auf einer Wegwerf-Datenbank
node scripts/import-test.mjs        # Harness für den Import der Referenzdaten
```

`i18n-audit.mjs` existiert, weil ein Browser-Rundgang nur die Zustände beweist,
die er erreicht hat: eine Fehlermeldung, die nur bei einem Konflikt ausgelöst
wird, kann monatelang unübersetzt bleiben.

Unter Windows wird natives `cargo` von Smart App Control blockiert
(`os error 4551`): Builds laufen über das `pm-builder`-Image, auch die Tests.

## Mitwirken

Ein Modul kommt **durch Deklaration** in `crates/pm-server/src/modules.rs`, nicht
durch Änderung des Kerns: Das ist der Abnahmetest dafür, ob die Plattform ihre
Versprechen hält. Die Code-Konventionen, die Gates und das Warum zu jedem stehen
in [`CONTRIBUTING.md`](CONTRIBUTING.md).

- Idee, Frage, Bug: ein [Issue](https://github.com/Ubiclouder-SARL/Flux-Hospitalier---Patient-Flow-Suite/issues) eröffnen
- Sicherheit: **`info@ubiclouder.com`**, siehe [`SECURITY.md`](SECURITY.md)

## Die Software ist frei. Sie am Laufen zu halten nicht.

Flux Hospitalier steht unter EUPL-1.2: Sie kopieren es, Sie nutzen es, Sie ändern
es, und Sie schulden uns nichts. Es gibt keine Lizenz zu kaufen — der Code gehört
Ihnen.

Aber ein Server der Station läuft zehn Jahre. Es braucht Sicherheitsupdates, den
Wiederanlauf nach einem Incident, die Weiterentwicklungen, die die Station
verlangt, und jemanden, den man um sechs Uhr morgens anruft, wenn die TV-Wand
schwarz ist.

**Ubiclouder** steht hinter dem Produkt: Deployment bei Ihnen, 100 % auf Ihrer
eigenen Infrastruktur, Wartung mit SLA, Support und Qualifizierung der Teams. Ein
Vertrag zur Aufrechterhaltung der Betriebsbereitschaft, wenn Sie einen wollen —
keine Pflicht, eine Option.

👉 **Angebot anfordern** — [www.ubiclouder.com](https://www.ubiclouder.com/)
· 📞 **+352 27 99 78 51** (Montag–Freitag, 9–18 Uhr)

## Lizenz

**[EUPL-1.2](LICENSE)** — European Union Public Licence v. 1.2.
Copyright (c) 2026 ubiclouder. *Licensed under the EUPL.*

Bewusste Wahl, kein Schicksal: Das Produkt wird durch das Kopieren eines Binaries
auf den Server der Station distribuiert, also greift das Copyleft bei jedem
Deployment; der Text ist in Französisch wie in 23 weiteren Sprachen maßgeblich,
was ändert, wie lange eine Akte vor der Rechtsabteilung einer Einrichtung liegt;
Artikel 2 gewährt die Patente des Lizenzgebers, was MIT nicht getan hätte; und
Artikel 5 öffnet die Kompatibilität zu GPL, AGPL, EPL, CeCILL, MPL und LiLiQ-R,
falls später ein Mischbedarf entsteht.

Es ist auch die Lizenz, die europäische Verwaltungen untereinander nutzen: Eine
öffentliche Einrichtung muss nicht verhandeln, was die Union bereits geschrieben
hat.

Der vollständige Vergleich mit MIT, Apache-2.0, BSD-3, MPL-2.0, GPL-3.0 und
AGPL-3.0 — geführt auf dem tatsächlichen Distributionsmodell und auf einem
Abhängigkeitsbaum, der auf 253 Crates gemessen ist, **100 % permissiv** — steht
in [`docs/license-analysis.md`](docs/license-analysis.md).

Die Drittanbieter-Hinweise, insbesondere die 21 Crates unter `Unicode-3.0`, deren
Text mit den Binaries reisen muss, stehen in [`NOTICE`](NOTICE).

## Sicherheit

Siehe [`SECURITY.md`](SECURITY.md): privater Meldekanal, Bedrohungsmodell
(Krankenhaus-LAN, keine Internet-Exposition), Härtung für ein echtes Deployment,
und was nicht als Schwachstelle zählt.

## Historische Anmerkung

Dieses Repository wird **nachträglich** initialisiert: Die Phasen A (Darstellung
der Betten), B (Plattform-Framework) und C (die sechs Module) wurden ohne
Historie entwickelt. Der Stand hier ist der verifiziert grüne Stand am Ende von
Phase C, plus das Modul Plan Blanc. Die Designhistorie selbst liegt in
[`docs/hospital-suite-plan.md`](docs/hospital-suite-plan.md).
