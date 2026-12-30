# Flux Hospitalier — Patient Flow Suite

**Niet-klinieke** patiëntflow-suite voor ziekenhuizen: bedden, maaltijden, transport, diensten,
hygiëne, materiaal, bezoeken en crisisplanning. Eén uitvoerbaar bestand op de server van de afdeling,
met realtime-interface op het werkstation, de telefoon en het muurscherm.

![licence EUPL-1.2](https://img.shields.io/badge/licence-EUPL--1.2-blue)
![CI](https://github.com/Ubiclouder-SARL/Flux-Hospitalier-Patient-Flow-Suite/actions/workflows/ci.yml/badge.svg)
![locales](https://img.shields.io/badge/locales-fr%20en%20de%20es%20it%20nl%20pl-blue)
![telemetrie](https://img.shields.io/badge/telemetrie-geen-green)

**Talen** — [Français](README.md) · [English](README.en.md) ·
[Deutsch](README.de.md) · [Español](README.es.md) · [Italiano](README.it.md) ·
[Nederlands](README.nl.md) · [Polski](README.pl.md)

![Bedden-cockpit](docs/images/cockpit-lits.jpg)

- **Pilootziekenhuis:** CH Val-de-Marne.
- **Licentie:** EUPL-1.2 — [LICENSE](LICENSE).
- **Beveiligingskwetsbaarheid:** [SECURITY.md](SECURITY.md), geen openbare issue openen.
- **Interfacetalen:** fr · en · de · es · it · nl · pl.

## Wat het product dekt en wat niet

| In de scope | Buiten de scope |
|---|---|
| Administratieve identiteit, kamer, bed, verplaatsingen | Voorgeschiedenis, allergieën, vitale parameters, medicatie |
| Bestellingen, overdrachten, leveringen, crisisplan | Voorschrift, dosering |
| Maaltijden, transport, hygiëne, materiaal, bezoeken, diensten | Beeldvorming, ontslagbrieven |

Geen diagnose, geen behandeling, geen klinische gegevens.

## Modules

| Module | Schermen |
|---|---|
| **Bedden** | Realtime-cockpit, opname, bedaanvragen, onderlinge afstemming tussen afdelingen, reserveringen, historiek, journaal |
| **Maaltijden** | Bestellingen, keuken, menu's |
| **Transport** | Wachtrij, planning, wagenpark |
| **Diensten** | Afspraken, weekplanning, leveranciers, verhuur, catalogus |
| **Hygiëne** | Schoonmaakbord, rondes |
| **Materiaal** | Werkorders, register, plannen |
| **Bezoeken** | Onthaal, bezoekuren |
| **Crisisplan** | Activering, crisiscapaciteit, oproepingen, triage, supervisie, dynamische formulieren, kruiscontrole, reconciliatie, journaal, opheffing |

Alle acht modules zitten in het uitvoerbare bestand, zonder betaalde optie. Wat een gebruiker ziet,
hangt af van zijn rol en zijn eenheden, niet van een licentie.

## Snel starten

Geen installatie: het programma en zijn gegevens passen in één map, en die map is verplaatsbaar.

```powershell
.\flux-hospitalier.exe migrate
.\flux-hospitalier.exe seed
.\flux-hospitalier.exe serve --embedded
```

Interface: **https://localhost:8443** — aanmelden met `demo-admin` / `admin-libre-2026`, **meteen
wijzigen**.

- `seed` plaatst de meegeleverde configuratie (eenheden, leeftijdsklassen, regels,
  demonstratieaccounts). `seed --demo` voegt bovendien verzonnen patiënten, opnames en verplaatsingen
  toe — voor een demo of een test.
- `serve` past de migraties op bij het opstarten: `migrate` is dus slechts één keer nodig.
- `--embedded` start de ingesloten PostgreSQL (aangemaakt bij de eerste run). Zonder deze optie
  verbindt de toepassing zich met de database in `pm.toml` of `PM_DATABASE_URL`.
- Op nul herstarten: `seed --force` (wist de bestaande gegevens).

Ontwikkelingsdatabase (tests, bijdragen): `docker compose up -d` geeft PostgreSQL 16 op poort
**5433**, conform de standaard-URL `postgres://pm:pm-dev@localhost:5433/fluxhospitalier`.

## Commando's

| Commando | Effect |
|---|---|
| `migrate` | maakt of vernieuwt het schema |
| `seed` | plaatst de meegeleverde configuratie — `--demo`: verzonnen patiënten, `--force`: eerst wissen, `--no-demo-accounts`: schakelt `demo-*`-accounts uit |
| `serve` | start de server (standaard HTTPS, automatische migraties) |
| `serve --embedded` | gebruikt het ingesloten PostgreSQL-cluster |
| `serve --http` | gewone HTTP — alleen op een vertrouwd netwerk |
| `serve --host <naam\|IP>` | voegt een naam of IP toe aan het TLS-certificaat (herhaalbaar) |
| `serve --no-migrate` | opstarten zonder de migraties toe te passen |
| `backup -o <bestand>` | slaat de database op in een bestand |
| `restore -i <bestand> [--yes]` | herstelt een back-up |
| `db init \| start \| stop \| status \| url` | beheert het ingesloten cluster |
| `ca show` | toont het certificaat van de interne certificeringsinstantie |
| `ca trust-script [-o <bestand>]` | schrijft het Windows-script dat die instantie in de vertrouwensopslag plaatst |
| `update check \| apply` | werkt bij vanaf een binair bestand in de map `update/` |
| `version` | toont de versie |

Het certificaat en de interne certificeringsinstantie worden aangemaakt bij de eerste `serve`.
Werkstations tonen dan geen waarschuwing meer: voer `ca trust-script` uit en daarna het gegenereerde
script op elke werkplek. `--host` is nodig wanneer de server via een andere naam of IP dan `localhost`,
`127.0.0.1` of `::1` bereikt wordt — die drie zijn altijd gedekt door het certificaat.

## Configuratie

Bestand `pm.toml` **naast het uitvoerbare bestand**, één sleutel per regel. Volgorde:
omgevingsvariabelen, daarna `pm.toml`, daarna de standaardwaarden.

| Sleutel | Standaard | Doel |
|---|---|---|
| `database_url` | `postgres://pm:pm-dev@localhost:5433/fluxhospitalier` | PostgreSQL-database |
| `bind_addr` | `0.0.0.0:8443` | luisteradres en poort |
| `data_dir` | map van het programma | gegevens, back-ups, certificaten |
| `tls` | `true` | HTTPS met de interne certificeringsinstantie |
| `session_ttl_hours` | `12` | duur van een sessie |
| `max_failed_logins` | `8` | mislukte pogingen vóór een accountvergrendeling |
| `lockout_minutes` | `15` | duur van de vergrendeling |
| `max_failed_logins_per_ip` | `30` | mislukte pogingen per IP-adres vóór afremming |
| `login_throttle_minutes` | `5` | meetvenster voor mislukte pogingen per IP |
| `request_sla_minutes` | `45` | reactietermijn van een afdeling vóór escalatie van een bedaanvraag |
| `pg_port` | `15433` | poort van het ingesloten cluster (alleen loopback) |
| `pg_bin_dir` | naast het programma, daarna `PATH` | waar `initdb`, `pg_dump`, `psql` staan |
| `gtm_id` | *(leeg)* | Google Tag Manager-container-id. Leeg = er wordt niets van derden geladen |

Omgevingsvariabelen: `PM_DATABASE_URL`, `PM_BIND`, `PM_DATA_DIR`, `PM_TLS`, `PM_GTM_ID`,
`PM_PG_PORT`, `PM_PG_BIN`.

Aangemaakt naast het programma: `postgres/` (ingesloten cluster), `backups/`, `db_password`
(wachtwoord van het ingesloten cluster — beschouw het als een geheim), `logs/` en `update/` voor een
offline-update. Geïmporteerde foto's zijn beperkt tot 4 per fiche en 5 MB bij het versturen, en worden
verkleind.

## Accounts, rollen en rechten

Een account heeft **één globale rol**, **één rol per module** en **een lijst van eenheden**. Een lege
eenhedenlijst betekent het hele ziekenhuis; anders ziet de gebruiker alleen zijn eigen eenheden en de
patiënten die daar verzorgd worden.

| Rol | Recht |
|---|---|
| `viewer` | raadplegen binnen zijn scope |
| `unit_coordinator` | plaatst bedden, bestelt, beheert zijn eenheden; voor de rest moet hij aanvragen |
| `bed_manager` | ziet en arbitreert het hele ziekenhuis, keurt afwijkingen goed |
| `admin` | administratieconsole, accounts, structuur, regels, imports |

**CSV-export:** een apart recht, **standaard uitgeschakeld**, per gebruiker toegekend in
Administratie → Gebruikers (kolom "Export toegestaan"). Beheerders hebben het en hun vakje is niet
aanpasbaar. Een export geeft nooit meer rijen dan de aanvrager op het scherm ziet.

**Zoeken buiten de scope:** een coördinator somt alleen patiënten van zijn eigen eenheden op. Iemand
anders vinden — een opname, een transport van elders — loopt via het zoeken, dat **een term verplicht
is en wordt gelogd** (`patient.search`, met de term en het aantal resultaten).

## Administratieconsole

Administratie (alleen beheerders): **Huisstijl**, **Regels**, **Structuur** (polen, eenheden, kamers,
bedden, specialismen), **Leeftijdsklassen**, **Profielcompatibiliteit**, **Gebruikers**,
**Blokkeerredenen**, **Kamertypes**, **Dienstprofielen**, **Gegevens** (exporteer- en importeerbare
datasets, per account), **Auditjournaal**.

De plaatsingsengine plaatst nooit iemand zelf: ze rangschikt alle bedden en legt elke blokkade uit,
met de bevoegdheid die nodig is om ze op te heffen. Blokkeerredenen, kamertypes en dienstprofielen
worden in deze console ingesteld.

Aanvaarde imports: alleen referentietabellen en patiënten. Opnames, schoonmaak en bestellingen zijn
niet importeerbaar: ze zijn het spoor van wat er gebeurd is.

## Weergave en toegang

- **Muurscherm van de afdeling:** `scripts\kiosk.ps1` opent het bord volledig scherm, zonder balken of
  tabbladen, met de reeds geïnstalleerde browser (Edge of Chrome). Niets te installeren.
- **Werkstation en telefoon:** de site is installeerbaar als PWA (Chrome, Edge, Safari).
- **Weergaveserver voor het muurscherm** (`apps/desktop`, Tauri 2): optioneel, zie
  [apps/desktop/README.md](apps/desktop/README.md).
  Stap die niet mag ontbreken vóór installatie van een `.exe` op een werkstation:
  `Set-AuthenticodeSignature -Certificate (Get-PfxCertificate .\code-signing.pfx) …`, anders blokkeert
  Smart App Control het bestand.

## Beveiliging in exploitatie

- HTTPS met interne certificeringsinstantie vanaf de eerste start; `--http` is uitdrukkelijk
  voorbehouden aan een vertrouwd netwerk.
- Beveiligingsheaders en een strikte Content-Security-Policy op elk antwoord.
- Sessie in een `httpOnly`-cookie; het WebSocket-token is eenmalig.
- Accountvergrendeling en afremming per IP-adres, instelbaar in `pm.toml`.
- Export vereist een uitdrukkelijk recht en blijft binnen de eenheden-scope van de aanvrager.
- Auditjournaals raadpleegbaar in de console; telemetrie standaard: **geen**.

De volledige lijst van controles, hardening en wat niet als kwetsbaarheid geldt, staat in
[SECURITY.md](SECURITY.md).

## Productiedeploy (Coolify)

Het productie-image wordt gebouwd met `docker/Dockerfile.prod` (UI-bundle + Rust-binary in een
`debian-slim`-image) en gedeployed met `docker-compose.coolify.yml`: twee services, de app en
PostgreSQL. Coolify beeindigt TLS en routeert uw domein naar de service `app` op poort
8443; de app zelf antwoordt op gewone HTTP (`serve --http`).

1. In Coolify: nieuw project → resource type *Docker Compose* → deze repository, bestand
   `docker-compose.coolify.yml`.
2. Vul in de Coolify-omgeving in: `POSTGRES_PASSWORD`, `PM_PUBLIC_URL` (publieke origin, bijv.
   `https://demo.example.com`), dan de SMTP-relay: `SMTP_HOST`, `SMTP_PORT` (`465` = impliciet
   TLS, `587` = STARTTLS), `SMTP_USER`, `SMTP_PASS` en `LEAD_TO_EMAIL` (teampostvak,
   standaard `info@ubiclouder.com`).
3. Deploy. De app migreert de database bij start en toont de demo-accounts (`demo-*`) totdat de
   productiestand is ingeschakeld.

### Overschakelen naar productie (onomkeerbaar)

De schakelaar demo → productie is een expliciete opdracht, en zij is definitief:

    docker compose exec app flux-hospitalier promote --production

Ze wist de demo-gegevens en demo-accounts, verwijdert alle gehoste demo-databases (`demo_*`),
maakt de veilige beheerder gedefinieerd door `PM_ADMIN_USERNAME` / `PM_ADMIN_PASSWORD` (minimaal
12 tekens) en schrijft de productiemarker. Daarna reactiveert niets meer de prospectverzameling
of de demo-accounts.

## Documentatie

- [SECURITY.md](SECURITY.md) — een kwetsbaarheid melden, hardening van de exploitatie, ondersteunde
  versies.
- [docs/security-release-2026-12-02.md](docs/security-release-2026-12-02.md) — controles uit de laatste
  beveiligingsreview en wat er nog op te volgen staat.
- [apps/desktop/README.md](apps/desktop/README.md) — de display-server bouwen en uitrollen.
- [CONTRIBUTING.md](CONTRIBUTING.md) — alleen als u de code wijzigt.
