# Flux Hospitalier — Patient Flow Suite

**Nella maggior parte dei reparti, il letto si decide al telefono, in un foglio
di calcolo condiviso bloccato da chi l'ha aperto, e presso la persona che sa.**
Flux Hospitalier risponde al posto loro — *dov'è il letto, chi ci può andare,
chi deve liberarlo* — in tempo reale, sul muro TV del reparto come sul telefono
della coordinatrice.

*Suite logistica non clinica per ospedali: letti, pasti, trasporti, servizi,
igiene, attrezzature, visite e Plan Blanc (il piano di emergenza per la
sovracapacità) — un solo eseguibile sul server del reparto.*

![licenza EUPL-1.2](https://img.shields.io/badge/licenza-EUPL--1.2-blue)
![CI](https://github.com/Ubiclouder-SARL/Flux-Hospitalier---Patient-Flow-Suite/actions/workflows/ci.yml/badge.svg)
![lingue](https://img.shields.io/badge/lingue-fr%20en%20de%20es%20it%20nl%20pl-blue)
![dipendenze](https://img.shields.io/badge/dipendenze-100%25%20permissive-green)
![telemetria](https://img.shields.io/badge/telemetria-nessuna-green)
![moduli](https://img.shields.io/badge/moduli-8-lightgrey)

![Cockpit dei letti — 129 letti, 95 liberi, 24 occupati, uno per camera e per letto](docs/images/cockpit-lits.jpg)

---

**Lingue** — [Français](README.md) · [English](README.en.md) ·
[Deutsch](README.de.md) · [Español](README.es.md) · **Italiano** ·
[Nederlands](README.nl.md) · [Polski](README.pl.md)

**Indice** — [Cosa sostituisce](#cosa-sostituisce) ·
[Il contratto di prodotto](#il-contratto-di-prodotto) ·
[Il confine](#il-confine-%C3%A8-un-vantaggio-non-una-restrizione) ·
[Moduli](#gli-otto-moduli) ·
[Cifre](#ci%C3%B2-che-si-verifica-invece-di-prometterlo) ·
[Avvio](#avvio-rapido) · [Licenza](#licenza)

## Cosa sostituisce

| Il reparto, stamattina | Con Flux Hospitalier |
|---|---|
| Un foglio di calcolo dei letti condiviso, bloccato da chi l'ha aperto | Lo stato dei letti **calcolato**, mai salvato due volte |
| «Sai se si libera un letto?» al telefono | Il muro TV che lo dice, l'applicazione che lo dimostra |
| I vassoi contati a mano prima del pranzo | Il conteggio in vassoi, per unità e per pasto |
| La camera «liberata» perché qualcuno ha deciso così | Il rilascio di **un ispettore identificato per nome**, con timestamp |
| Un Plan Blanc improvvisato in un corridoio | Un evento **dichiarato, reversibile e tracciato a registro** |

## Il contratto di prodotto

**Copiare una cartella / un eseguibile sul server del reparto, e funziona** —
indipendentemente da quanti moduli sono attivi. Un solo eseguibile, la UI
integrata al suo interno (`rust-embed`), un database PostgreSQL.

Nessun agente da installare sulle postazioni di lavoro. Nessun SaaS. Nessuna
dipendenza da un servizio esterno: il muro TV del reparto e il telefono della
coordinatrice parlano allo stesso server, e un'interruzione di Internet non
cambia nulla nello stato dei letti.

## Il confine è un vantaggio, non una restrizione

Flux Hospitalier **non può** diventare una cartella paziente. Nessuna diagnosi,
nessuna cura, nessun parametro vitale. La specialità del reparto è l'unico campo
che tocca le cure, e serve a ordinare i flussi, non a curare.

Ciò che questo confine compra — e che nessun modulo del sistema informativo
ospedaliero compra:

- **Nessun progetto di urbanistica del SI.** Il prodotto non tocca la cartella
  clinica: non si scontra né con il comitato di architettura, né con la
  riscrittura della cartella clinica elettronica, né con i diciotto mesi di
  collaudo di un modulo ospedaliero.
- **Nessun dato sanitario da ospitare.** Ciò che circola è logistica: un letto,
  un pasto, una fascia oraria, un diritto d'accesso.
- **Deployabile dal reparto, non dall'IT.** Un eseguibile, un database, un
  pomeriggio.

Il confine è tenuto dal prodotto, non dalla buona volontà di chi lo gestisce:

| Nel perimetro | Fuori perimetro |
|---|---|
| Quale letto è libero, riservato, in pulizia, bloccato | Cosa ha il paziente |
| Chi dorme in quale camera, con quale accompagnatore | Parametri vitali, terapie, prescrizioni |
| Quanti vassoi a che ora | Dieta clinica (la dieta è un'opzione del menù, non una diagnosi) |
| Chi ha diritto di entrare, chi è nell'edificio | Precedenti clinici |
| Quale letto aprire durante una crisi di capienza | Decisione clinica di spostare un paziente altrove |
| Quale specialità è assegnata a quale unità | Fatturazione, GHM/DRG |

**Non saranno implementati:** fatturazione clinica, farmacia, diagnostica per
immagini, paghe e personale, CSSD, manutenzione biomedicale. Un campo logistico
che diventa una cartella clinica è un bug, non una funzionalità.

## Gli otto moduli

| Modulo | A cosa risponde |
|---|---|
| **Letti** | Chi è dove, quale letto è libero, riservato, in pulizia, bloccato |
| **Pasti** | Ordini per paziente e per pasto, conteggio in vassoi per la cucina |
| **Trasporti** | Coda di richieste, assegnazione ai veicoli, fasce orarie |
| **Servizi** | Fornitori esterni (parrucchiere, cappellania…), appuntamenti, noleggio e prestito |
| **Igiene** | Cambio camera, checklist, rilascio di un ispettore identificato per nome |
| **Attrezzature** | Registro delle attrezzature, ordini di lavoro, piani di manutenzione |
| **Visite** | Chi ha diritto di entrare adesso, chi è nell'edificio |
| **Plan Blanc** (piano di emergenza per la sovracapacità) | Attivazione e revoca della sovracapacità, richiami nominativi, registro |

**La capacità non è un modulo**: la previsione è una vista sui Letti. Il Plan
Blanc sì — è un **evento**, con le sue tabelle, la sua durata e la sua
reversibilità.

![Muro TV del reparto — «Schermi di servizio», una tessera per letto, riservato in blu, occupato in rosso, libero in verde](docs/images/mur-tv-lits.jpg)

Tre pattern trasversali sono implementati **una sola volta** e consumati da più
moduli: **Blocco** (bloccare un letto), **Giro** (un passaggio, un operatore,
un timestamp), **Accompagnatore** (chi dorme con chi).

Gerarchia: `Ospedale → Edificio → Dipartimento → Unità → Camera → Letto`. Le
camere sono singole, doppie o open space. Gli schermi si adattano a desktop,
tablet e telefono.

![Pasti — ordini del reparto, una scelta per paziente, conteggio in vassoi](docs/images/repas-commandes.jpg)

## Ciò che si verifica, invece di prometterlo

| Cosa viene misurato | Valore |
|---|---|
| Moduli consegnati, non annunciati | **8** |
| Test automatizzati — `cargo test --workspace` | **150** |
| Set di dati esportabili, perimetro controllato riga per riga | **33** |
| Localizzazioni UI verificate da script, non a occhio | **7** (fr / en / de / es / it / nl / pl) |
| Crate Rust, verificate licenza per licenza | **253**, 100 % permissive |
| Esecuibili da copiare sul server del reparto | **1** |

## Avvio rapido

```bash
# Database di sviluppo
docker compose up -d          # Postgres 16 sulla porta 5433

# Frontend (da costruire PRIMA del backend — la UI è integrata nell'eseguibile)
cd apps/ui && npm ci && npx vite build && cd ../..

# Backend
docker build -t pm-builder -f docker/Dockerfile.build .
docker run --rm -v "${PWD}:/src" \
  -v pm-cargo-registry:/usr/local/cargo/registry \
  -v pm-cargo-target:/target \
  -w /src pm-builder cargo build -p pm-server --target x86_64-unknown-linux-gnu

# Schema + dataset dimostrativo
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

Poi **`https://localhost:8443`** (TLS auto-firmato di default — accettare il
certificato locale) — `admin` / `admin-libre-2026`. Il dataset dimostrativo
riempie l'ospedale di 129 letti e di pazienti fittizi: gli screenshot qui sopra
vengono da lì, nulla è simulato per la galleria.

> ⚠️ **`--demo` crea 14 account con password nota. Riservato allo
> sviluppo.** L'eseguibile li stampa da sé quando li crea. Non distribuire mai
> in ospedale un database popolato in demo. Vedi `SECURITY.md`.

⚠️ `--target x86_64-unknown-linux-gnu` cambia il percorso di output:
`target/x86_64-unknown-linux-gnu/debug/patient-management`, **non**
`target/debug/patient-management`. Lanciare il secondo significa eseguire un
file obsoleto.

## Organizzazione

```
crates/pm-core      dominio: letti, camere, unità, RBAC, pattern trasversali
crates/pm-server    API HTTP + WebSocket, un router per modulo
apps/ui             SPA React in sette lingue (fr / en / de / es / it / nl / pl)
apps/desktop        shell Tauri (in corso)
docker/             immagine di build, script di smoke test
scripts/            build / package / kiosk / harness lato Windows
docs/               piano di progettazione, analisi delle licenze, screenshot
```

Il registro `crates/pm-server/src/modules.rs` è la **sorgente unica di verità**
di quali moduli esistono. Lato frontend, `apps/ui/src/modules/index.ts` si
limita a mappare un `id` su un componente. Aggiungere un modulo = scriverlo nel
registro, senza toccare il core.

## Tre convenzioni non negoziabili

- **L'ora è quella locale dell'ospedale**, non quella del browser né quella del
  server. Tutto passa da `apps/ui/src/hospitalTime.ts`. Un orologio che
  contraddice l'orario del reparto è peggio di non avere un orologio.
- **Una disponibilità non viene mai salvata due volte.** I moduli inseriscono e
  rimuovono un `bed_blocks` (Blocco); `beds.is_active` *non* è l'interruttore
  di manutenzione.
- **Un'unità senza orari configurati è chiusa**, non aperta. Leggere il silenzio
  in modo permissivo è la risposta che fa male.

Altre regole, tutte nate da bug reali, sono in
[`CONTRIBUTING.md`](CONTRIBUTING.md).

## Gate

Nessuno di questi comandi è decorativo; ognuno ha già scovato un bug reale.

```bash
cargo test --workspace              # 150 test
node scripts/i18n-audit.mjs         # chiavi mancanti, orfane, coppie di plurale
npx tsc -b --force                  # 0 errori di tipo
node scripts/harness.ps1            # harness CRUD su database usa e getta
node scripts/import-test.mjs        # harness di import dei dati di riferimento
```

`i18n-audit.mjs` esiste perché una scansione dal browser prova solo gli stati che
ha raggiunto: una stringa di errore che scatta solo in caso di conflitto può
restare grezza per mesi.

Su Windows, `cargo` nativo è bloccato da Smart App Control (`os error 4551`):
le build passano dall'immagine `pm-builder`, test inclusi.

## Contribuire

Un modulo arriva **per dichiarazione** in `crates/pm-server/src/modules.rs`, non
modificando il core: è questo il test di accettazione con cui la piattaforma
mantiene le sue promesse. Le convenzioni di codice, i gate e il perché di ciascuno
sono in [`CONTRIBUTING.md`](CONTRIBUTING.md).

- Idea, domanda, bug: aprite una [issue](https://github.com/Ubiclouder-SARL/Flux-Hospitalier---Patient-Flow-Suite/issues)
- Sicurezza: **`info@ubiclouder.com`**, vedi [`SECURITY.md`](SECURITY.md)

## Il software è libero. Mantenerlo in produzione costa.

Flux Hospitalier è sotto EUPL-1.2: lo copiate, lo usate, lo modificate, e non ci
dovete nulla. Non c'è una licenza da comprare — il codice è vostro.

Ma un server di reparto gira per dieci anni. Servono le correzioni di sicurezza,
il ripristino dopo un incidente, le evoluzioni che il reparto chiede, e qualcuno
da chiamare alle sei del mattino quando il muro TV è nero.

**Ubiclouder** garantisce il prodotto: installazione presso di voi, 100 % sulla
vostra infrastruttura, manutenzione con SLA, supporto e formazione dei team. Un
contratto di mantenimento in efficienza operativa, se lo volete — non un
obbligo, un'opzione.

👉 **Richiedete un preventivo** — [www.ubiclouder.com](https://www.ubiclouder.com/)
· 📞 **+352 27 99 78 51** (lunedì–venerdì, 9:00–18:00)

## Licenza

**[EUPL-1.2](LICENSE)** — European Union Public Licence v. 1.2.
Copyright (c) 2026 ubiclouder. *Licensed under the EUPL.*

Una scelta motivata, non subita: il prodotto si distribuisce copiando un
eseguibile sul server del reparto, quindi il copyleft ha presa su ogni
distribuzione; il testo fa fede in francese come in altre 23 lingue, il che
cambia il tempo che un fascicolo impiega davanti a un ufficio legale di un ente;
l'articolo 2 concede i brevetti del licenziante, cosa che MIT non avrebbe fatto;
e l'articolo 5 apre la compatibilità verso GPL, AGPL, EPL, CeCILL, MPL e LiLiQ-R
se in seguito nasce un'esigenza di mescolanza.

È anche la licenza che le amministrazioni europee usano tra loro: un ente
pubblico non deve negoziare ciò che l'Unione ha già scritto.

Il confronto completo con MIT, Apache-2.0, BSD-3, MPL-2.0, GPL-3.0 e AGPL-3.0 —
condotto sul modello di distribuzione reale e su un albero di dipendenze
misurato in 253 crate, **100 % permissive** — è in
[`docs/license-analysis.md`](docs/license-analysis.md).

Le menzioni dei terzi, in particolare le 21 crate sotto `Unicode-3.0` il cui
testo deve viaggiare con gli eseguibili, sono in [`NOTICE`](NOTICE).

## Sicurezza

Vedi [`SECURITY.md`](SECURITY.md): canale privato di segnalazione, modello di
minaccia (rete locale ospedaliera, nessuna esposizione a Internet), hardening per
una distribuzione reale, e ciò che non conta come vulnerabilità.

## Nota storica

Questo repository è inizializzato **a posteriori**: le fasi A (presentazione dei
letti), B (framework della piattaforma) e C (i sei moduli) sono state sviluppate
senza storico. Lo stato committato qui è lo stato verde verificato di fine fase
C, più il modulo Plan Blanc. Lo storico di progettazione, quello, è in
[`docs/hospital-suite-plan.md`](docs/hospital-suite-plan.md).
