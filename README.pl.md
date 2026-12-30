# Flux Hospitalier — Patient Flow Suite

**Nieklinczna** suite przepływu pacjentów dla szpitali: łóżka, posiłki, transport, usługi,
higiena, sprzęt, wizyty i plan kryzysowy. Jeden plik wykonywalny na serwerze oddziału, interfejs
w czasie rzeczywistym na stanowisku, telefonie i ekranie ściennym.

![licence EUPL-1.2](https://img.shields.io/badge/licence-EUPL--1.2-blue)
![CI](https://github.com/Ubiclouder-SARL/Flux-Hospitalier-Patient-Flow-Suite/actions/workflows/ci.yml/badge.svg)
![locales](https://img.shields.io/badge/locales-fr%20en%20de%20es%20it%20nl%20pl-blue)
![telemetria](https://img.shields.io/badge/telemetria-brak-green)

**Języki** — [Français](README.md) · [English](README.en.md) ·
[Deutsch](README.de.md) · [Español](README.es.md) · [Italiano](README.it.md) ·
[Nederlands](README.nl.md) · [Polski](README.pl.md)

![Kokpit łóżek](docs/images/cockpit-lits.jpg)

- **Szpital pilotażowy:** CH Val-de-Marne.
- **Licencja:** EUPL-1.2 — [LICENSE](LICENSE).
- **Luka w zabezpieczeniach:** [SECURITY.md](SECURITY.md), nie zakładaj publicznego issue.
- **Języki interfejsu:** fr · en · de · es · it · nl · pl.

## Co produkt obejmuje, a czego nie

| W zakresie | Poza zakresem |
|---|---|
| Tożsamość administracyjna, pokój, łóżko, przemieszczenia | Wywiad, alergie, parametry życiowe, leki |
| Zamówienia, przeniesienia, dostawy, plan kryzysowy | Recepty, dawkowanie |
| Posiłki, transport, higiena, sprzęt, wizyty, usługi | Obrazowanie, raporty kliniczne |

Bez diagnozy, bez leczenia, bez danych klinicznych.

## Moduły

| Moduł | Ekrany |
|---|---|
| **Łóżka** | Kokpit w czasie rzeczywistym, przyjęcia, wnioski o łóżko, negocjacje między oddziałami, rezerwacje, historia, dziennik |
| **Posiłki** | Zamówienia, kuchnia, menu |
| **Transport** | Kolejka, harmonogram, flota |
| **Usługi** | Wizyty, harmonogram tygodniowy, dostawcy, wynajem, katalog |
| **Higiena** | Tablica porządków, obchody |
| **Sprzęt** | Zlecenia, rejestr, plany |
| **Wizyty** | Recepcja, godziny odwiedzin |
| **Plan kryzysowy** | Uruchomienie, zdolność kryzysowa, wezwania, triaż, nadzór, karty dynamiczne, porównywanie, reconciliacja, dziennik, zakończenie |

Wszystkie osiem modułów znajduje się w pliku wykonywalnym, bez opcji płatnych. To, co widzi
użytkownik, zależy od jego roli i jego jednostek, a nie od licencji.

## Szybki start

Bez instalacji: program i jego dane mieszczą się w jednym katalogu, a katalog można przenieść.

```powershell
.\flux-hospitalier.exe migrate
.\flux-hospitalier.exe seed
.\flux-hospitalier.exe serve --embedded
```

Interfejs: **https://localhost:8443** — logowanie `demo-admin` / `admin-libre-2026`, **zmień je
natychmiast**.

- `seed` wprowadza konfigurację dostarczaną z produktem (jednostki, przedziały wiekowe, zasady, konta
  demonstracyjne). `seed --demo` dodaje dodatkowo fikcyjnych pacjentów, hospitalizacje i
  przemieszczenia — do demonstracji lub testu.
- `serve` stosuje migracje przy starcie, więc `migrate` jest potrzebne tylko raz.
- `--embedded` uruchamia dołączoną bazę PostgreSQL (tworzoną przy pierwszym uruchomieniu). Bez tej
  opcji aplikacja łączy się z bazą podaną w `pm.toml` lub w `PM_DATABASE_URL`.
- Aby zacząć od nowa: `seed --force` (kasuje istniejące dane).

Baza deweloperska (testy, wkład): `docker compose up -d` udostępnia PostgreSQL 16 na porcie **5433**,
zgodnie z domyślnym adresem `postgres://pm:pm-dev@localhost:5433/fluxhospitalier`.

## Polecenia

| Polecenie | Działanie |
|---|---|
| `migrate` | tworzy lub aktualizuje schemat |
| `seed` | wprowadza dostarczoną konfigurację — `--demo`: fikcyjni pacjenci, `--force`: najpierw wyczyść, `--no-demo-accounts`: dezaktywuje konta `demo-*` |
| `serve` | uruchamia serwer (domyślnie HTTPS, automatyczne migracje) |
| `serve --embedded` | używa dołączonego klastra PostgreSQL |
| `serve --http` | zwykłe HTTP — tylko w zaufanej sieci |
| `serve --host <nazwa\|IP>` | dodaje nazwę lub IP do certyfikatu TLS (powtarzalne) |
| `serve --no-migrate` | uruchomienie bez stosowania migracji |
| `backup -o <plik>` | zapisuje bazę danych do pliku |
| `restore -i <plik> [--yes]` | przywraca kopię zapasową |
| `db init \| start \| stop \| status \| url` | obsługa dołączonego klastra |
| `ca show` | wyświetla certyfikat wewnętrznej instytucji certyfikującej |
| `ca trust-script [-o <plik>]` | zapisuje skrypt Windows instalujący tę instytucję w magazynie zaufanych certyfikatów |
| `update check \| apply` | aktualizuje z pliku umieszczonego w katalogu `update/` |
| `version` | wyświetla wersję |

Certyfikat i wewnętrzna instytucja certyfikująca są tworzone przy pierwszym `serve`. Aby stanowiska
klienckie nie wyświetlały ostrzeżeń: uruchom `ca trust-script`, a następnie wygenerowany skrypt na
każdym stanowisku. `--host` jest potrzebne, gdy serwer jest osiągany pod inną nazwą lub adresem IP niż
`localhost`, `127.0.0.1` lub `::1` — te trzy są zawsze objęte certyfikatem.

## Konfiguracja

Plik `pm.toml` położony **obok pliku wykonywalnego**, jeden klucz w linii. Kolejność pierwszeństwa:
zmienne środowiskowe, potem `pm.toml`, potem wartości domyślne.

| Klucz | Domyślnie | Rola |
|---|---|---|
| `database_url` | `postgres://pm:pm-dev@localhost:5433/fluxhospitalier` | baza PostgreSQL |
| `bind_addr` | `0.0.0.0:8443` | adres i port nasłuchu |
| `data_dir` | katalog programu | dane, kopie zapasowe, certyfikaty |
| `tls` | `true` | HTTPS z wewnętrzną instytucją certyfikującą |
| `session_ttl_hours` | `12` | czas trwania sesji |
| `max_failed_logins` | `8` | nieudane próby przed zablokowaniem konta |
| `lockout_minutes` | `15` | czas blokady |
| `max_failed_logins_per_ip` | `30` | nieudane próby tolerowane na adres IP przed ograniczeniem |
| `login_throttle_minutes` | `5` | okno zliczania nieudanych prób na IP |
| `request_sla_minutes` | `45` | czas na odpowiedź oddziału przed eskalacją wniosku o łóżko |
| `pg_port` | `15433` | port dołączonego klastra (tylko pętla lokalna) |
| `pg_bin_dir` | obok programu, potem `PATH` | miejsce `initdb`, `pg_dump`, `psql` |
| `gtm_id` | *(pusty)* | identyfikator kontenera Google Tag Manager. Pusty = nic nie jest ładowane od stron trzecich |

Zmienne środowiskowe: `PM_DATABASE_URL`, `PM_BIND`, `PM_DATA_DIR`, `PM_TLS`, `PM_GTM_ID`,
`PM_PG_PORT`, `PM_PG_BIN`.

Elementy tworzone obok programu: `postgres/` (dołączony klaster), `backups/`, `db_password` (hasło
dołączonego klastra — traktuj je jako sekret), `logs/` oraz `update/` na aktualizację offline.
Importowane zdjęcia są ograniczone do 4 na kartę i 5 MB przy wysyłce, a następnie skalowane.

## Konta, role i uprawnienia

Konto ma **jedną rolę globalną**, **jedną rolę na moduł** oraz **listę jednostek**. Pusta lista
jednostek oznacza cały szpital; w przeciwnym razie użytkownik widzi tylko swoje jednostki i pacjentów,
którzy są w nich prowadzeni.

| Rola | Uprawnienie |
|---|---|
| `viewer` | odczyt w swoim zakresie |
| `unit_coordinator` | przydziela łóżka, zamawia, prowadzi swoje jednostki; o resztę musi wnioskować |
| `bed_manager` | widzi i rozstrzyga w całym szpitalu, zatwierdza odstępstwa |
| `admin` | konsola administracji, konta, struktura, zasady, importy |

**Eksport CSV:** to odrębne uprawnienie, **domyślnie wyłączone**, przyznawane użytkownik po
użytkowniku w Administracja → Użytkownicy (kolumna „Eksport dozwolony”). Administratorzy mają je
automatycznie, a ich pole nie jest edytowalne. Eksport nigdy nie zwraca więcej wierszy niż widzi
wywołujący.

**Wyszukiwanie poza zakresem:** koordynator listuje tylko pacjentów swoich jednostek. Znalezienie kogoś
innego — przyjęcia, transportu z innego miejsca — odbywa się przez wyszukiwanie, które **wymaga frazy i
jest audytowane** (`patient.search`, z frazą i liczbą wyników).

## Konsola administracji

Administracja (tylko administratorzy): **Identyfikacja wizualna**, **Zasady**, **Struktura** (pule,
jednostki, pokoje, łóżka, specjalizacje), **Przedziały wiekowe**, **Zgodność profili**,
**Użytkownicy**, **Powody zablokowania**, **Typy pokoi**, **Profile oddziałów**, **Dane** (zestawy
danych do eksportu i importu, zależnie od konta), **Dziennik audytu**.

Silnik przydziałów nigdy nikogo nie przydziela: porządkuje wszystkie łóżka i wyjaśnia każdą blokadę,
podając uprawnienie wymagane do jej zdjęcia. Powody zablokowania, typy pokoi i profile oddziałów ustawia
się w tej konsoli.

Akceptowane importy: tylko słowniki i pacjenci. Hospitalizacje, porządki i zamówienia nie są
importowalne — to ślad tego, co się wydarzyło.

## Wyświetlanie i dostęp

- **Ekran ścienny oddziału:** `scripts\kiosk.ps1` otwiera tablicę na pełny ekran, bez pasków i kart, z
  już zainstalowaną przeglądarką (Edge lub Chrome). Nic do zainstalowania.
- **Stanowisko i telefon:** stronę można zainstalować jako PWA (Chrome, Edge, Safari).
- **Dedykowany serwer wyświetlania** (`apps/desktop`, Tauri 2): opcjonalnie, zobacz
  [apps/desktop/README.md](apps/desktop/README.md).
  Krok obowiązkowy przed instalacją `.exe` na stanowisku:
  `Set-AuthenticodeSignature -Certificate (Get-PfxCertificate .\code-signing.pfx) …`, w przeciwnym razie
  Smart App Control zablokuje plik.

## Bezpieczeństwo w eksploatacji

- HTTPS z wewnętrzną instytucją certyfikującą od pierwszego uruchomienia; `--http` jest wyraźnie
  zastrzeżone dla zaufanej sieci.
- Nagłówki bezpieczeństwa i ścisła Content-Security-Policy w każdej odpowiedzi.
- Sesja w ciasteczku `httpOnly`; token WebSocket jest jednorazowy.
- Blokada kont i ograniczenie na adres IP, konfigurowalne w `pm.toml`.
- Eksport wymaga jawnego uprawnienia i jest ograniczony zakresem jednostek wywołującego.
- Dzienniki audytu dostępne w konsoli; telemetria domyślnie: **brak**.

Pełną listę mechanizmów kontrolnych, utwardzania konfiguracji i tego, co nie jest uważane za lukę,
zawiera [SECURITY.md](SECURITY.md).

## Wdrożenie produkcyjne (Coolify)

Obraz produkcyjny budowany jest za pomocą `docker/Dockerfile.prod` (bundle UI + binaria Rust w
obrazie `debian-slim`) i wdrażany za pomocą `docker-compose.coolify.yml`: dwie usługi,
aplikacja i PostgreSQL. Coolify kończy TLS i kieruje Państwa domenę do usługi `app` na
porcie 8443; sama aplikacja odpowiada zwykłym HTTP (`serve --http`).

1. W Coolify: nowy projekt → typ zasobu *Docker Compose* → to repozytorium, plik
   `docker-compose.coolify.yml`.
2. Uzupełnijcie w środowisku Coolify: `POSTGRES_PASSWORD`, `PM_PUBLIC_URL` (publiczna origin,
   np. `https://demo.example.com`), następnie relay SMTP: `SMTP_HOST`, `SMTP_PORT` (`465` = TLS
   implikowany, `587` = STARTTLS), `SMTP_USER`, `SMTP_PASS` i `LEAD_TO_EMAIL` (skrzynka
   zespołu, domyślnie `info@ubiclouder.com`).
3. Wdróżcie. Aplikacja migruje bazę przy starcie i pokazuje konta demonstracyjne (`demo-*`),
   dopóki tryb produkcyjny nie zostanie włączony.

### Przejście do produkcji (nieodwracalne)

Przełącznik demonstracja → produkcja to jawne polecenie — i jest ostateczne:

    docker compose exec app flux-hospitalier promote --production

Usuwa dane i konta demonstracyjne, kasuje wszystkie bazy demo hostedowe (`demo_*`), tworzy
bezpiecznego administratora zdefiniowanego przez `PM_ADMIN_USERNAME` / `PM_ADMIN_PASSWORD`
(minimum 12 znaków) i zapisuje marker produkcji. Potem nic już nie reaktywuje zbierania
prospektów ani kont demonstracyjnych.

## Dokumentacja

- [SECURITY.md](SECURITY.md) — zgłaszanie luki, utwardzanie konfiguracji eksploatacji, wspierane wersje.
- [docs/security-release-2026-12-02.md](docs/security-release-2026-12-02.md) — mechanizmy zastosowane w
  ostatnim przeglądzie bezpieczeństwa oraz punkty pozostałe do obserwacji.
- [apps/desktop/README.md](apps/desktop/README.md) — budowa i wdrożenie serwera wyświetlania.
- [CONTRIBUTING.md](CONTRIBUTING.md) — tylko jeśli zmieniasz kod.
