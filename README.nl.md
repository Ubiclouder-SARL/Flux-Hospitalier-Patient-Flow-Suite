# Flux Hospitalier — Patient Flow Suite

**In de meeste afdelingen wordt een bed per telefoon beslist, in een gedeelde
spreadsheet die op slot zit bij wie hem als eerste opende, bij de persoon die het
gewoon weet.** Flux Hospitalier neemt dat over — *waar het bed is, wie erin mag,
wie het moet vrijgeven* — in realtime, op de TV-wall van de afdeling en op de
telefoon van de coördinator.

*Niet-klinieke suite voor patiëntflow in ziekenhuizen: bedden, maaltijden,
transporten, diensten, hygiëne, materieel, bezoeken en Plan Blanc (het noodplan
voor overcapaciteit) — één binary op de server van de afdeling.*

![licentie EUPL-1.2](https://img.shields.io/badge/licentie-EUPL--1.2-blue)
![CI](https://github.com/Ubiclouder-SARL/Flux-Hospitalier---Patient-Flow-Suite/actions/workflows/ci.yml/badge.svg)
![talen](https://img.shields.io/badge/talen-fr%20en%20de%20es%20it%20nl%20pl-blue)
![afhankelijkheden](https://img.shields.io/badge/afhankelijkheden-100%25%20permissief-green)
![telemetrie](https://img.shields.io/badge/telemetrie-geen-green)
![modules](https://img.shields.io/badge/modules-8-lightgrey)

![Bedcockpit — 129 bedden, 95 vrij, 24 bezet, één tegel per kamer en per bed](docs/images/cockpit-lits.jpg)

---

**Talen** — [Français](README.md) · [English](README.en.md) ·
[Deutsch](README.de.md) · [Español](README.es.md) · [Italiano](README.it.md) ·
**Nederlands** · [Polski](README.pl.md)

**Inhoud** — [Wat het vervangt](#wat-het-vervangt) ·
[Het productcontract](#het-productcontract) ·
[De grens is een voordeel, geen beperking](#de-grens-is-een-voordeel-geen-beperking) ·
[Modules](#de-acht-modules) ·
[Cijfers](#wat-meetbaar-is-in-plaats-van-beloofd) ·
[Snel starten](#snel-starten) · [Licentie](#licentie)

## Wat het vervangt

| De afdeling, vanochtend | Met Flux Hospitalier |
|---|---|
| Een gedeelde bedspreadsheet, op slot bij wie hem opende | Een bedstatus die **berekend** is, nooit twee keer opgeslagen |
| "Weet jij of er een bed vrijkomt?" per telefoon | De TV-wall zegt het, de applicatie onderbouwt het |
| De schotels voor de lunch met de hand geteld | De telling in schotels, per eenheid en per maaltijd |
| De kamer "vrijgegeven" omdat iemand dat besloot | Vrijgave door een **genoemde inspecteur**, met tijdstempel |
| Een Plan Blanc dat in een gang wordt geïmproviseerd | Een **aangemeld, omkeerbaar en gelogd** evenement |

## Het productcontract

**Kopieer één map / één executable op de server van de afdeling, en het
draait** — ongeacht het aantal modules dat aanstaat. Eén binary, met de UI erin
ingesloten (`rust-embed`), één PostgreSQL-database.

Geen agent te installeren op de werkplekken. Geen SaaS. Geen afhankelijkheid van
een externe dienst: de TV-wall van de afdeling en de telefoon van de coördinator
praten tegen dezelfde server, en een internetstoring verandert niets aan de staat
van de bedden.

## De grens is een voordeel, geen beperking

Flux Hospitalier **kan** geen patiëntendossier worden. Geen diagnose, geen zorg,
geen vitale functies. De medische specialisatie van de afdeling is het enige veld
dat de zorg raakt, en het is er om de stromen te ordenen, niet om te behandelen.

Wat die grens oplevert — en geen enkele HIS-module oplevert:

- **Geen SI-urbanisatieproject.** Het product komt niet aan het medisch dossier:
  het botst niet met het architectuurcomité, niet met de herbouw van het EPD,
  niet met de achttien maanden durende acceptatiecyclus van een ziekenhuismodule.
- **Geen gezondheidsgegevens om te hosten.** Wat eromgaat is logistiek: een bed,
  een maaltijd, een tijdslot, een toegangsrecht.
- **In te zetten door de afdeling, niet door de IT.** Eén binary, één database,
  één middag.

De grens wordt door het product gehouden, niet door de goede wil van de exploitant:

| In het perimeter | Buiten het perimeter |
|---|---|
| Welk bed vrij, gereserveerd, in reiniging, geblokkeerd is | Wat de patiënt heeft |
| Wie in welke kamer slaapt, met welke begeleider | Vitalen, behandelingen, voorschriften |
| Hoeveel schotels, hoe laat | Klinisch dieet (een dieet is een menu-optie, geen diagnose) |
| Wie naar binnen mag, wie zich in het gebouw bevindt | Medische voorgeschiedenis |
| Welk bed er tijdens een capaciteitscrisis opengaat | De klinische beslissing om een patiënt te verleggen |
| Welke specialisatie aan welke eenheid is toegewezen | Facturatie, GHM/DRG |

**Wordt niet geïmplementeerd:** klinische facturatie, apotheek, beeldvorming,
salarisadministratie en HR, CSSD, biomedisch onderhoud. Een logistiek veld dat
een medisch dossier wordt, is een bug, geen functie.

## De acht modules

| Module | Waar het antwoord op geeft |
|---|---|
| **Bedden** | Wie waar is; welk bed vrij, gereserveerd, in reiniging, geblokkeerd is |
| **Maaltijden** | Bestellingen per patiënt en per maaltijd, telling in schotels voor de keuken |
| **Transporten** | Wachtrij van aanvragen, toewijzing aan voertuigen, tijdsloten |
| **Diensten** | Externe dienstverleners (kapper, zielzorg…), afspraken, verhuur en uitlenen |
| **Hygiëne** | Kamerrondes, checklist, vrijgave door een genoemde inspecteur |
| **Materieel** | Register van apparatuur, werkopdrachten, onderhoudsplannen |
| **Bezoeken** | Wie nu naar binnen mag, wie zich in het gebouw bevindt |
| **Plan Blanc** (noodplan voor overcapaciteit) | Activeren en opheffen van overcapaciteit, nominale oproepingen, logboek |

**Capaciteit is geen module**: de prognose is een weergave van Bedden. Plan Blanc
wel — dat is een **evenement**, met eigen tabellen, een duur en omkeerbaarheid.

![TV-wall van de afdeling — "Serviceschermen", één tegel per bed, gereserveerd in het blauw, bezet in het rood, vrij in het groen](docs/images/mur-tv-lits.jpg)

Drie transversale patronen zijn **slechts één keer** geïmplementeerd en worden
door meerdere modules gebruikt: **Verriegeling** (een bed blokkeren), **Ronde**
(één doorgang, één medewerker, één tijdstempel), **Begeleider** (wie bij wie
slaapt).

Hiërarchie: `Ziekenhuis → Gebouw → Cluster → Eenheid → Kamer → Bed`. De kamers
zijn eenpersoons, tweepersoons of open ruimte. De schermen passen zich aan
desktop, tablet en telefoon aan.

![Maaltijden — bestellingen van de afdeling, één keuze per patiënt, telling in schotels](docs/images/repas-commandes.jpg)

## Wat meetbaar is in plaats van beloofd

| Wat gemeten wordt | Waarde |
|---|---|
| Modules opgeleverd, niet aangekondigd | **8** |
| Geautomatiseerde tests — `cargo test --workspace` | **150** |
| Exporteerbare datasets, regel voor regel gecontroleerd op perimeter | **33** |
| UI-locales geauditieerd via script, niet met het oog | **7** (fr / en / de / es / it / nl / pl) |
| Rust-crates, licentie per licentie gecontroleerd | **253**, 100 % permissief |
| Binary om op de server van de afdeling te kopiëren | **1** |

## Snel starten

```bash
# Ontwikkelingsdatabase
docker compose up -d          # Postgres 16 op poort 5433

# Front (bouwen VÓÓR het back — de UI zit in de binary ingebed)
cd apps/ui && npm ci && npx vite build && cd ../..

# Back
docker build -t pm-builder -f docker/Dockerfile.build .
docker run --rm -v "${PWD}:/src" \
  -v pm-cargo-registry:/usr/local/cargo/registry \
  -v pm-cargo-target:/target \
  -w /src pm-builder cargo build -p pm-server --target x86_64-unknown-linux-gnu

# Schema + demodataset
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

Daarna **`https://localhost:8443`** (standaard zelfondertekende TLS — accepteer
het lokale certificaat) — `admin` / `admin-libre-2026`. De demodataset vult het
ziekenhuis met 129 bedden en fictieve patiënten: de screenshots hierboven komen
daarvandaan, er wordt niets gesimuleerd voor de galerij.

> ⚠️ **`--demo` maakt 14 accounts met bekend wachtwoord aan. Alleen voor
> ontwikkeling.** Het programma print ze zelf bij het aanmaken. Zet nooit een
> demo-geseede database in een ziekenhuis. Zie `SECURITY.md`.

⚠️ `--target x86_64-unknown-linux-gnu` verandert het uitvoerpad:
`target/x86_64-unknown-linux-gnu/debug/patient-management`, **niet**
`target/debug/patient-management`. Wie de tweede start, draait een verouderde
binary.

## Indeling

```
crates/pm-core      domein: bedden, kamers, eenheden, RBAC, transversale patronen
crates/pm-server    HTTP- + WebSocket-API, één router per module
apps/ui             zeventalige React SPA (fr / en / de / es / it / nl / pl)
apps/desktop        Tauri-shell (in uitvoering)
docker/             build-image, smoke-scripts
scripts/            build / package / kiosk / harness aan de Windows-kant
docs/               ontwerpplan, licentie-analyse, screenshots
```

Het register `crates/pm-server/src/modules.rs` is de **enige waarheidsbron** van
wat er als module bestaat. Aan de front-kant mapt `apps/ui/src/modules/index.ts`
alleen een `id` naar een component. Een module toevoegen = het in het register
schrijven, zonder het hart aan te raken.

## Drie conventies die niet onderhandelbaar zijn

- **De tijd is de lokale tijd van het ziekenhuis**, niet die van de browser en
  niet die van de server. Alles loopt via `apps/ui/src/hospitalTime.ts`. Een klok
  die ingaat tegen de klok van de afdeling is erger dan geen klok.
- **Beschikbaarheid wordt nooit twee keer opgeslagen.** Modules leggen een
  `bed_blocks` (Verriegeling) neer en halen hem weer weg; `beds.is_active` is
  *niet* de onderhoudsschakelaar.
- **Een eenheid zonder geconfigureerde openingstijden is gesloten**, niet open.
  Stilte permissief lezen is het antwoord dat pijn doet.

Andere regels, allemaal uit echte bugs, staan in
[`CONTRIBUTING.md`](CONTRIBUTING.md).

## Gates

Geen van deze commando's is decoratief; elk heeft al een echte bug gevangen.

```bash
cargo test --workspace              # 150 tests
node scripts/i18n-audit.mjs         # ontbrekende keys, weesjes, meervoudparen
npx tsc -b --force                  # 0 typefouten
node scripts/harness.ps1            # CRUD-harness op een wegwerpdatabase
node scripts/import-test.mjs        # import-harness voor de referentiedata
```

`i18n-audit.mjs` bestaat omdat een browser-sweep alleen de staten bewijst die hij
heeft bereikt: een foutmelding die alleen bij een conflict afgaat, kan maanden
onvertaald blijven.

Onder Windows wordt native `cargo` geblokkeerd door Smart App Control
(`os error 4551`): builds lopen via de `pm-builder`-image, tests inbegrepen.

## Bijdragen

Een module komt **door declaratie** in `crates/pm-server/src/modules.rs`, niet
door het hart te wijzigen: dat is de acceptatietest of het platform zijn
beloften houdt. De codeconventies, de gates en het waarom van elk staan in
[`CONTRIBUTING.md`](CONTRIBUTING.md).

- Idee, vraag, bug: open een [issue](https://github.com/Ubiclouder-SARL/Flux-Hospitalier---Patient-Flow-Suite/issues)
- Beveiliging: **`info@ubiclouder.com`**, zie [`SECURITY.md`](SECURITY.md)

## De software is vrij. Hem in productie houden kost geld.

Flux Hospitalier staat onder EUPL-1.2: u kopieert hem, u gebruikt hem, u
wijzigt hem, en u bent ons niets verschuldigd. Er is geen licentie te kopen — de
code is van u.

Maar een afdelingsserver draait tien jaar. Het heeft security-patches nodig,
herstel na een incident, de aanpassingen die de afdeling vraagt, en iemand om om
zes uur 's ochtends te bellen als de TV-wall zwart is.

**Ubiclouder** staat achter het product: implementatie bij u, 100 % op uw eigen
infrastructuur, onderhoud met SLA, support en opleiding van de teams. Een
contract voor het operationeel houden, als u er een wilt — geen verplichting,
een optie.

👉 **Vraag een offerte aan** — [www.ubiclouder.com](https://www.ubiclouder.com/)
· 📞 **+352 27 99 78 51** (maandag–vrijdag, 9:00–18:00)

## Licentie

**[EUPL-1.2](LICENSE)** — European Union Public Licence v. 1.2.
Copyright (c) 2026 ubiclouder. *Licensed under the EUPL.*

Een bewuste keuze, geen noodgedwongen: het product wordt verspreid door een
binary te kopiëren op de server van de afdeling, dus de copyleft grijpt bij elke
uitrol; de tekst is authentiek in het Frans en in 23 andere talen, wat de tijd
verandert die een dossier bij de juridische dienst van een instelling kost;
artikel 2 verleent de octrooien van de licentiegever, wat MIT niet zou hebben
gedaan; en artikel 5 opent compatibiliteit richting GPL, AGPL, EPL, CeCILL, MPL
en LiLiQ-R als er later een mengbehoefte ontstaat.

Het is ook de licentie die Europese overheidsdiensten onderling gebruiken: een
publieke instelling hoeft niet te onderhandelen over wat de Unie al heeft
geschreven.

De volledige vergelijking met MIT, Apache-2.0, BSD-3, MPL-2.0, GPL-3.0 en
AGPL-3.0 — uitgevoerd op het echte distributiemodel en op een
afhankelijkheidsboom van gemeten 253 crates, **100 % permissief** — staat in
[`docs/license-analysis.md`](docs/license-analysis.md).

De vermeldingen van derden, waaronder de 21 crates onder `Unicode-3.0` waarvan
de tekst met de binaries mee moet reizen, staan in [`NOTICE`](NOTICE).

## Beveiliging

Zie [`SECURITY.md`](SECURITY.md): privékanaal voor meldingen, dreigemodel
(lokaal ziekenhuisnetwerk, geen blootstelling aan internet), hardening voor een
echte uitrol, en wat niet als kwetsbaarheid telt.

## Historische noot

Deze repository is **achteraf** geïnitialiseerd: de fasen A (presentatie van de
bedden), B (platform-framework) en C (de zes modules) zijn zonder historie
ontwikkeld. De staat die hier is vastgelegd, is de groen geverifieerde eindstaat
van fase C, plus de Plan Blanc-module. De ontwerpgeschiedenis zelf staat in
[`docs/hospital-suite-plan.md`](docs/hospital-suite-plan.md).
