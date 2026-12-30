# Flux Hospitalier — Patient Flow Suite

Suite di flusso pazienti **non clinica** per ospedali: letti, pasti, trasporti, servizi, igiene,
attrezzature, visite e piano di emergenza. Un solo eseguibile sul server del reparto, interfaccia in
tempo reale sul posto di lavoro, sul telefono e sul maxischermo del reparto.

![licence EUPL-1.2](https://img.shields.io/badge/licence-EUPL--1.2-blue)
![CI](https://github.com/Ubiclouder-SARL/Flux-Hospitalier-Patient-Flow-Suite/actions/workflows/ci.yml/badge.svg)
![locales](https://img.shields.io/badge/locales-fr%20en%20de%20es%20it%20nl%20pl-blue)
![telemetria](https://img.shields.io/badge/telemetria-nessuna-green)

**Lingue** — [Français](README.md) · [English](README.en.md) ·
[Deutsch](README.de.md) · [Español](README.es.md) · [Italiano](README.it.md) ·
[Nederlands](README.nl.md) · [Polski](README.pl.md)

![Cockpit dei letti](docs/images/cockpit-lits.jpg)

- **Struttura pilota:** CH Val-de-Marne.
- **Licenza:** EUPL-1.2 — [LICENSE](LICENSE).
- **Vulnerabilità di sicurezza:** [SECURITY.md](SECURITY.md), non aprire una issue pubblica.
- **Lingue dell'interfaccia:** fr · en · de · es · it · nl · pl.

## Cosa copre il prodotto e cosa no

| Nell'ambito | Fuori ambito |
|---|---|
| Identità amministrativa, camera, letto, movimenti | Anamnesi, allergie, parametri vitali, farmaci |
| Ordini, trasferimenti, consegne, piano di emergenza | Prescrizione, dosaggio |
| Pasti, trasporti, igiene, attrezzature, visite, servizi | Imaging, referti clinici |

Nessuna diagnosi, nessuna cura, nessun dato clinico.

## Moduli

| Modulo | Schermate |
|---|---|
| **Letti** | Cockpit in tempo reale, ricovero, richieste di letto, negoziazione tra reparti, prenotazioni, storico, registro |
| **Pasti** | Ordini, cucina, menù |
| **Trasporti** | Coda, pianificazione, parco mezzi |
| **Servizi** | Appuntamenti, pianificazione settimanale, fornitori, noleggio, catalogo |
| **Igiene** | Quadro pulizie, giri |
| **Attrezzature** | Ordini di lavoro, registro, piani |
| **Visite** | Accoglienza, orari di visita |
| **Piano di emergenza** | Attivazione, capacità di crisi, richiami, triage, supervisione, schede dinamiche, riscontro, riconciliazione, registro, chiusura |

Tutti e otto i moduli sono nell'eseguibile, senza opzioni a pagamento. Ciò che un utente vede
dipende dal suo ruolo e dalle sue unità, non da una licenza.

## Avvio rapido

Nessuna installazione: l'eseguibile e i suoi dati stanno in una cartella, e la cartella si sposta.

```powershell
.\flux-hospitalier.exe migrate
.\flux-hospitalier.exe seed
.\flux-hospitalier.exe serve --embedded
```

Interfaccia: **https://localhost:8443** — accesso `demo-admin` / `admin-libre-2026`, **da cambiare
subito**.

- `seed` inserisce la configurazione fornita (unità, fasce d'età, regole, account dimostrativi).
  `seed --demo` aggiunge anche pazienti, degenze e movimenti fittizi, per una demo o una prova.
- `serve` applica le migrazioni all'avvio: `migrate` serve una volta sola.
- `--embedded` avvia il PostgreSQL integrato (creato al primo avvio). Senza questa opzione
  l'applicazione si connette al database indicato in `pm.toml` o in `PM_DATABASE_URL`.
- Per ripartire da zero: `seed --force` (cancella i dati esistenti).

Database di sviluppo (test, contributi): `docker compose up -d` fornisce PostgreSQL 16 sulla porta
**5433**, conforme all'URL predefinita `postgres://pm:pm-dev@localhost:5433/fluxhospitalier`.

## Comandi

| Comando | Effetto |
|---|---|
| `migrate` | crea o aggiorna lo schema |
| `seed` | inserisce la configurazione fornita — `--demo`: pazienti fittizi, `--force`: cancella prima, `--no-demo-accounts`: disattiva gli account `demo-*` |
| `serve` | avvia il server (HTTPS per impostazione predefinita, migrazioni automatiche) |
| `serve --embedded` | usa il cluster PostgreSQL integrato |
| `serve --http` | HTTP semplice — solo su una rete fidata |
| `serve --host <nome\|IP>` | aggiunge un nome o un IP al certificato TLS (ripetibile) |
| `serve --no-migrate` | avviare senza applicare le migrazioni |
| `backup -o <file>` | salva il database in un file |
| `restore -i <file> [--yes]` | ripristina un backup |
| `db init \| start \| stop \| status \| url` | gestisce il cluster integrato |
| `ca show` | mostra il certificato dell'autorità interna |
| `ca trust-script [-o <file>]` | scrive lo script Windows che installa l'autorità nell'archivio certificati fidati |
| `update check \| apply` | aggiorna a partire da un binario depositato nella cartella `update/` |
| `version` | mostra la versione |

Il certificato e l'autorità interna sono generati al primo `serve`. Perché i client non mostrino
avvisi: eseguire `ca trust-script` e poi lo script generato su ogni postazione. `--host` serve quando
il server è raggiunto con un nome o un IP diverso da `localhost`, `127.0.0.1` o `::1`; questi tre
sono sempre coperti dal certificato.

## Configurazione

File `pm.toml` collocato **accanto all'eseguibile**, una chiave per riga. Precedenza: variabili
d'ambiente, poi `pm.toml`, poi i valori predefiniti.

| Chiave | Predefinito | Funzione |
|---|---|---|
| `database_url` | `postgres://pm:pm-dev@localhost:5433/fluxhospitalier` | database PostgreSQL |
| `bind_addr` | `0.0.0.0:8443` | indirizzo e porta di ascolto |
| `data_dir` | cartella dell'eseguibile | dati, backup, certificati |
| `tls` | `true` | HTTPS con l'autorità interna |
| `session_ttl_hours` | `12` | durata di una sessione |
| `max_failed_logins` | `8` | tentativi falliti prima del blocco dell'account |
| `lockout_minutes` | `15` | durata del blocco |
| `max_failed_logins_per_ip` | `30` | tentativi falliti tollerati per indirizzo IP prima della limitazione |
| `login_throttle_minutes` | `5` | finestra di conteggio dei tentativi per IP |
| `request_sla_minutes` | `45` | termine di risposta di un reparto prima dell'escalation di una richiesta di letto |
| `pg_port` | `15433` | porta del cluster integrato (solo loopback) |
| `pg_bin_dir` | accanto all'eseguibile, poi `PATH` | dove si trovano `initdb`, `pg_dump`, `psql` |
| `gtm_id` | *(vuoto)* | identificatore contenitore Google Tag Manager. Vuoto = non viene caricato nulla da terzi |

Variabili d'ambiente: `PM_DATABASE_URL`, `PM_BIND`, `PM_DATA_DIR`, `PM_TLS`, `PM_GTM_ID`,
`PM_PG_PORT`, `PM_PG_BIN`.

Elementi creati accanto all'eseguibile: `postgres/` (cluster integrato), `backups/`, `db_password`
(password del cluster integrato, da trattare come un segreto), `logs/` e `update/` per un aggiornamento
offline. Le foto importate sono limitate a 4 per scheda e 5 MB per invio, poi ridimensionate.

## Account, ruoli e permessi

Un account ha **un ruolo globale**, **un ruolo per modulo** e **un elenco di unità**. Un elenco di
unità vuoto significa tutto l'ospedale; altrimenti l'utente vede solo le proprie unità e i pazienti
assistiti al loro interno.

| Ruolo | Permesso |
|---|---|
| `viewer` | consultazione nel proprio ambito |
| `unit_coordinator` | assegna letti, effettua ordini, gestisce le sue unità; per il resto deve fare richiesta |
| `bed_manager` | vede e arbitra tutto l'ospedale, approva le deroghe |
| `admin` | console di amministrazione, account, struttura, regole, importazioni |

**Esportazione CSV:** è un permesso distinto, **disattivato per impostazione predefinita**, concesso
utente per utente in Amministrazione → Utenti (colonna «Esportazione consentita»). Gli amministratori
lo hanno e la loro casella non è modificabile. Un'esportazione non restituisce mai più righe di quante
l'autore della richiesta ne veda a schermo.

**Ricerca fuori ambito:** un coordinatore elenca solo i pazienti delle proprie unità. Trovare altri —
un ricovero, un trasporto in arrivo da altrove — passa dalla ricerca, che **richiede un termine ed è
tracciata** (`patient.search`, con il termine e il numero di risultati).

## Console di amministrazione

Amministrazione (solo amministratori): **Marchio**, **Regole**, **Struttura** (poli, unità, camere,
letti, specialità), **Fasce d'età**, **Compatibilità dei profili**, **Utenti**, **Motivi di blocco**,
**Tipi di camera**, **Profili di servizio**, **Dati** (insiemi esportabili e importabili, secondo
l'account), **Registro di audit**.

Il motore di assegnazione non assegna mai nessuno: ordina tutti i letti e spiega ogni blocco,
indicando l'autorità necessaria per sollevarlo. Motivi di blocco, tipi di camera e profili di servizio
si regolano in questa console.

Importazioni accettate: solo anagrafiche e pazienti. Degenze, pulizie e ordini non sono importabili:
sono la traccia di ciò che è avvenuto.

## Visualizzazione e accesso

- **Maxischermo del reparto:** `scripts\kiosk.ps1` apre il quadro a schermo intero, senza barre né
  schede, con il browser già installato (Edge o Chrome). Nulla da installare.
- **Postazione e telefono:** il sito è installabile come PWA (Chrome, Edge, Safari).
- **Server di visualizzazione dedicato** (`apps/desktop`, Tauri 2): opzionale, vedere
  [apps/desktop/README.md](apps/desktop/README.md).
  Passaggio indispensabile prima di installare un `.exe` su una postazione:
  `Set-AuthenticodeSignature -Certificate (Get-PfxCertificate .\code-signing.pfx) …`, altrimenti
  Smart App Control blocca il file.

## Sicurezza in esercizio

- HTTPS con autorità interna dal primo avvio; `--http` è espressamente riservato a una rete fidata.
- Header di sicurezza e Content-Security-Policy rigorosa su tutte le risposte.
- Sessione in un cookie `httpOnly`; il token WebSocket è a uso singolo.
- Blocco degli account e limitazione per indirizzo IP, configurabili in `pm.toml`.
- L'esportazione richiede un permesso esplicito e resta nell'ambito delle unità del richiedente.
- Registri di audit consultabili in console; telemetria predefinita: **nessuna**.

Il dettaglio dei controlli, dell'irrobustimento e di ciò che non è considerato una vulnerabilità è in
[SECURITY.md](SECURITY.md).

## Deploy in produzione (Coolify)

L'immagine di produzione si costruisce con `docker/Dockerfile.prod` (bundle UI + binario Rust in
un'immagine `debian-slim`) e si deploya con `docker-compose.coolify.yml`: due servizi,
l'applicazione e PostgreSQL. Coolify termina il TLS e instrada il vostro dominio verso il
servizio `app` sulla porta 8443; l'applicazione stessa risponde in HTTP semplice
(`serve --http`).

1. In Coolify: nuovo progetto → tipo di risorsa *Docker Compose* → questo repository, file
   `docker-compose.coolify.yml`.
2. Impostate nell'ambiente Coolify: `POSTGRES_PASSWORD`, `PM_PUBLIC_URL` (origine pubblica, ad
   es. `https://demo.example.com`), poi il relay SMTP: `SMTP_HOST`, `SMTP_PORT` (`465` = TLS
   implicito, `587` = STARTTLS), `SMTP_USER`, `SMTP_PASS` e `LEAD_TO_EMAIL` (casella del team,
   `info@ubiclouder.com`).
3. Deployate. L'applicazione migra il database all'avvio e mostra gli account di dimostrazione
   (`demo-*`) finché la modalità produzione non è stata attivata.

### Passaggio a produzione (irreversibile)

L'interruttore dimostrazione → produzione è un comando esplicito, ed è definitivo:

    docker compose exec app flux-hospitalier promote --production

Cancella i dati e gli account di dimostrazione, elimina tutti i database delle demo ospitate
(`demo_*`), crea l'amministratore sicuro definito da `PM_ADMIN_USERNAME` /
`PM_ADMIN_PASSWORD` (minimo 12 caratteri) e scrive il marcatore di produzione. Da lì, nulla
riattiva la raccolta dei prospect né gli account di dimostrazione.

## Documentazione

- [SECURITY.md](SECURITY.md) — segnalare una falla, irrobustimento in esercizio, versioni supportate.
- [docs/security-release-2026-12-02.md](docs/security-release-2026-12-02.md) — controlli applicati
  nell'ultima revisione di sicurezza e punti rimanenti da sorvegliare.
- [apps/desktop/README.md](apps/desktop/README.md) — costruire e distribuire il server di
  visualizzazione.
- [CONTRIBUTING.md](CONTRIBUTING.md) — solo se si modifica il codice.
