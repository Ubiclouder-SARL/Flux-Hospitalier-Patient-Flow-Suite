# Flux Hospitalier — Patient Flow Suite

**W większości oddziałów o łóżku decyduje telefon, wspólny arkusz kalkulacyjny
zablokowany przez tego, kto pierwszy go otworzył, i ta jedna osoba, która po
prostu wie.** Flux Hospitalier odpowiada zamiast tego — *gdzie jest łóżko, kto
może do niego trafić, kto ma je zwolnić* — w czasie rzeczywistym, na ścianie TV
oddziału i w telefonie koordynatorki.

*Niekliniczny pakiet do zarządzania przepływem pacjentów w szpitalu: łóżka,
posiłki, transport, usługi, higiena, sprzęt, wizyty i planowanie nadwyżki łóżek
(Plan Blanc — francuski plan awaryjny nadkapacytarny) — jeden plik binarny na
serwerze oddziału.*

![licencja EUPL-1.2](https://img.shields.io/badge/licencja-EUPL--1.2-blue)
![CI](https://github.com/Ubiclouder-SARL/Flux-Hospitalier---Patient-Flow-Suite/actions/workflows/ci.yml/badge.svg)
![języki interfejsu](https://img.shields.io/badge/j%C4%99zyki-fr%20en%20de%20es%20it%20nl%20pl-blue)
![zależności](https://img.shields.io/badge/zale%C5%BCno%C5%9Bci-100%25%20permisywne-green)
![telemetria](https://img.shields.io/badge/telemetria-brak-green)
![moduły](https://img.shields.io/badge/modu%C5%82y-8-lightgrey)

![Kokpit łóżek — 129 łóżek, 95 wolnych, 24 zajęte, jedna płytka na salę i na łóżko](docs/images/cockpit-lits.jpg)

---

**Języki** — [Français](README.md) · [English](README.en.md) ·
[Deutsch](README.de.md) · [Español](README.es.md) · [Italiano](README.it.md) ·
[Nederlands](README.nl.md) · **Polski**

**Spis treści** — [Co zastępuje](#co-to-zastępuje) ·
[Kontrakt produktowy](#kontrakt-produktowy) ·
[Granica](#granica-to-atut-nie-ograniczenie) ·
[Moduły](#osiem-modułów) ·
[Liczby](#to-co-się-weryfikuje-zamiast-obiecywać) ·
[Start](#szybki-start) · [Licencja](#licencja)

## Co to zastępuje

| Oddział, dziś rano | Z Flux Hospitalier |
|---|---|
| Wspólny arkusz łóżek, zablokowany przez tego, kto pierwszy go otworzył | Stan łóżek **obliczany**, nigdy trzymany dwa razy |
| „Wiesz, czy coś się zwalnia?" przez telefon | Ściana TV mówi to, aplikacja to uzasadnia |
| Tace liczone ręcznie przed obiadem | Odliczanie w tacach, według jednostki i posiłku |
| Sala „zwolniona", bo ktoś tak zadecydował | Zwolnienie przez **wyznaczonego z imienia inspektora**, ze stemplem czasowym |
| Plan Blanc improwizowany na korytarzu | Zdarzenie **zgłoszone, odwracalne i zapisane w dzienniku** |

## Kontrakt produktowy

**Skopiować jeden folder / jeden plik wykonywalny na serwer oddziału i to
działa** — niezależnie od liczby włączonych modułów. Jeden plik binarny
z wbudowanym interfejsem (`rust-embed`) i jedna baza PostgreSQL.

Żadnych agentów do instalowania na stanowiskach. Żadnego SaaS. Żadnej zależności
od usługi zewnętrznej: ściana TV oddziału i telefon koordynatorki rozmawiają
z tym samym serwerem, a awaria internetu nic nie zmienia w stanie łóżek.

## Granica to atut, nie ograniczenie

Flux Hospitalier **nie może** stać się kartą pacjenta. Żadnej diagnozy, żadnego
świadczenia zdrowotnego, żadnych parametrów życiowych. Specjalizacja kliniczna
oddziału to jedyne pole dotykające opieki i służy porządkowaniu przepływów, nie
leczeniu.

To, co ta granica daje — a nie daje jej żaden moduł HIS (szpitalnego systemu
informatycznego):

- **Żadnego projektu urbanistyki systemów.** Produkt nie dotyka dokumentacji
  medycznej: nie rozbija się o komitet architektoniczny, o przebudowę EDM, ani o
  osiemnastomiesięczny cykl odbiorów modułu szpitalnego.
- **Brak danych o zdrowiu do hostowania.** To, co krąży, jest logistyczne:
  łóżko, posiłek, slot czasowy, uprawnienie wejścia.
- **Wdrażalne przez oddział, nie przez IT.** Jeden plik binarny, jedna baza,
  jedno popołudnie.

Trzyma ją produkt, a nie dobra wola eksploatującego:

| W zakresie | Poza zakresem |
|---|---|
| Które łóżko jest wolne, zarezerwowane, w trakcie sprzątania, zablokowane | Co pacjent ma |
| Kto śpi w której sali, z jaką osobą towarzyszącą | Parametry życiowe, leczenie, zlecenia |
| Ile tac o której godzinie | Dieta kliniczna (dieta to opcja menu, nie diagnoza) |
| Kto ma prawo wejść, kto jest w budynku | Historia chorób |
| Które łóżko otworzyć w kryzysie wydajności | Kliniczna decyzja o przeniesieniu chorego |
| Która specjalizacja przypisana do której jednostki | Rozliczenia, GHM/DRG |

**Nie zostaną zaimplementowane:** rozliczenia kliniczne, apteka, diagnostyka
obrazowa, płace i kadry, CSSD, utrzymanie biomedyczne. Pole logistyczne, które
staje się dokumentacją medyczną, jest błędem, nie funkcją.

## Osiem modułów

| Moduł | Na co odpowiada |
|---|---|
| **Łóżka** | Kto gdzie jest, które łóżko jest wolne, zarezerwowane, w sprzątaniu, zablokowane |
| **Posiłki** | Zamówienia na pacjenta i na posiłek, odliczanie w tacach dla kuchni |
| **Transport** | Kolejka zgłoszeń, przydział do pojazdów, sloty czasowe |
| **Usługi** | Dostawcy zewnętrzni (fryzjer, kapelan…), wizyty, wynajem i wypożyczanie |
| **Higiena** | Obchody sal, listy kontrolne, zwolnienie przez wyznaczonego z imienia inspektora |
| **Sprzęt** | Rejestr wyposażenia, zlecenia pracy, plany przeglądów |
| **Wizyty** | Kto ma prawo wejść teraz, kto jest w budynku |
| **Plan Blanc** (plan awaryjny nadwyżki łóżek) | Włączenie i odwołanie nadkapacji, imienne wezwania, dziennik |

**Zdolność łóżkowa to nie moduł**: prognoza to widok na Łóżka. Plan Blanc —
tak, to jest **zdarzenie**, z własnymi tabelami, czasem trwania i
odwracalnością.

![Ściana TV oddziału — „Ekrany oddziałowe", jedna płytka na łóżko, zarezerwowane na niebiesko, zajęte na czerwono, wolne na zielono](docs/images/mur-tv-lits.jpg)

Trzy wzorce poprzeczne zaimplementowano **dokładnie raz** i używa ich kilka
modułów: **Blokada** (zablokuj łóżko), **Obchód** (jedno przejście, jeden
pracownik, jeden znacznik czasu), **Osoba towarzysząca** (kto z kim śpi).

Hierarchia: `Szpital → Budynek → Blok → Jednostka → Sala → Łóżko`. Sale są
jednoosobowe, dwuosobowe lub typu open space. Ekrany dostosowują się do
desktopu, tabletu i telefonu.

![Posiłki — zamówienia oddziału, jeden wybór na pacjenta, liczone w tacach](docs/images/repas-commandes.jpg)

## To, co się weryfikuje, zamiast obiecywać

| Co zmierzono | Wartość |
|---|---|
| Moduły dostarczone, nie ogłoszone | **8** |
| Testy zautomatyzowane — `cargo test --workspace` | **150** |
| Eksportowalne zbiory danych, zakres sprawdzany wiersz po wierszu | **33** |
| Locale interfejsu audytowane skryptem, nie okiem | **7** (fr / en / de / es / it / nl / pl) |
| Crate'y Rust, sprawdzane licencja po licencji | **253**, 100 % permisywne |
| Pliki binarne do skopiowania na serwer oddziału | **1** |

## Szybki start

```bash
# Baza deweloperska
docker compose up -d          # Postgres 16 na porcie 5433

# Frontend (zbudować PRZED backendem — interfejs jest wbudowany w plik binarny)
cd apps/ui && npm ci && npx vite build && cd ../..

# Backend
docker build -t pm-builder -f docker/Dockerfile.build .
docker run --rm -v "${PWD}:/src" \
  -v pm-cargo-registry:/usr/local/cargo/registry \
  -v pm-cargo-target:/target \
  -w /src pm-builder cargo build -p pm-server --target x86_64-unknown-linux-gnu

# Schemat + zestaw demonstracyjny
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

Potem **`https://localhost:8443`** (domyślnie TLS self-signowany — zaakceptuj
certyfikat lokalny) — `admin` / `admin-libre-2026`. Zestaw demonstracyjny
zapełnia szpital 129 łóżkami i fikcyjnymi pacjentami: powyższe zrzuty ekranu
pochodzą stamtąd, nic nie jest symulowane na potrzeby galerii.

> ⚠️ **`--demo` tworzy 14 kont o znanych hasłach. Wyłącznie do środowiska
> deweloperskiego.** Program wykonywalny sam je wypisuje w momencie tworzenia.
> Nigdy nie wdrażaj bazy z danymi demo w szpitalu. Zobacz `SECURITY.md`.

⚠️ `--target x86_64-unknown-linux-gnu` zmienia ścieżkę wyjściową:
`target/x86_64-unknown-linux-gnu/debug/patient-management`, **nie**
`target/debug/patient-management`. Uruchomienie tej drugiej to uruchomienie
przestarzałego pliku binarnego.

## Organizacja

```
crates/pm-core      domena: łóżka, sale, jednostki, RBAC, wzorce poprzeczne
crates/pm-server    API HTTP + WebSocket, jeden router na moduł
apps/ui             siedmiojęzyczna SPA React (fr / en / de / es / it / nl / pl)
apps/desktop        powłoka Tauri (w trakcie)
docker/             obraz buildu, skrypty smoke
scripts/            build / pakietowanie / kiosk / harness po stronie Windows
docs/               plan projektowy, analiza licencji, zrzuty ekranu
```

Rejestr `crates/pm-server/src/modules.rs` jest **jedynym źródłem prawdy** o
tym, jakie moduły istnieją. Po stronie frontendu `apps/ui/src/modules/index.ts`
tylko mapuje `id` na komponent. Dodanie modułu = wpisanie go do rejestru, bez
dotykania rdzenia.

## Trzy konwencje nienegocjowalne

- **Czas jest czasem lokalnym szpitala**, nie przeglądarki ani serwera.
  Wszystko przechodzi przez `apps/ui/src/hospitalTime.ts`. Zegar, który przeczy
  zegarowi oddziału, jest gorszy niż brak zegara.
- **Dostępność nigdy nie jest zapisywana dwa razy.** Moduły zakładają i zdejmują
  `bed_blocks` (Blokadę); `beds.is_active` to *nie* przełącznik konserwacji.
- **Jednostka bez skonfigurowanych godzin jest zamknięta**, nie otwarta.
  Pobłażliwe czytanie ciszy to odpowiedź, która rani.

Inne zasady, wszystkie zrodzone z realnych błędów, są w
[`CONTRIBUTING.md`](CONTRIBUTING.md).

## Bramki

Żadne z tych poleceń nie jest dekoracją; każde już złapało realny błąd.

```bash
cargo test --workspace              # 150 testów
node scripts/i18n-audit.mjs         # brakujące klucze, klucze osierocone, pary liczby mnogiej
npx tsc -b --force                  # 0 błędów typów
node scripts/harness.ps1            # harness CRUD na bazie jednorazowej
node scripts/import-test.mjs        # harness importu danych referencyjnych
```

`i18n-audit.mjs` istnieje, bo skanowanie w przeglądarce dowodzi tylko tych
stanów, które osiągnęło: komunikat błędu odpalający się tylko przy konflikcie
może miesiącami pozostawać surowy.

W systemie Windows natywne `cargo` jest blokowane przez Smart App Control
(`os error 4551`): buildy idą przez obraz `pm-builder`, testy włącznie.

## Wkład

Moduł pojawia się **przez deklarację** w `crates/pm-server/src/modules.rs`, nie
przez modyfikację rdzenia: to jest test odbiorowy tego, czy platforma dotrzymuje
obietnic. Konwencje kodowe, bramki i powód każdej z nich są w
[`CONTRIBUTING.md`](CONTRIBUTING.md).

- Pomysł, pytanie, błąd: otwórz [issue](https://github.com/Ubiclouder-SARL/Flux-Hospitalier---Patient-Flow-Suite/issues)
- Bezpieczeństwo: **`info@ubiclouder.com`**, zobacz [`SECURITY.md`](SECURITY.md)

## Oprogramowanie jest wolne. Utrzymanie go w produkcji kosztuje.

Flux Hospitalier jest na licencji EUPL-1.2: kopiujesz go, używasz, modyfikujesz
i nic nam nie jesteś winien. Nie ma licencji do kupienia — kod jest twój.

Ale serwer oddziału działa dziesięć lat. Trzeba poprawek bezpieczeństwa,
odbudowy po awarii, zmian, o które oddział prosi, i kogoś, do kogo zadzwoni się
o szóstej rano, gdy ściana TV jest czarna.

**Ubiclouder** bierze produkt na siebie: wdrożenie u ciebie, 100 % na twojej
własnej infrastrukturze, utrzymanie ze SLA, wsparcie i wdrażanie zespołów.
Kontrakt utrzymania gotowości operacyjnej, jeśli chcesz — nie obowiązek, opcja.

👉 **Zamów wycenę** — [www.ubiclouder.com](https://www.ubiclouder.com/)
· 📞 **+352 27 99 78 51** (poniedziałek–piątek, 9:00–18:00)

## Licencja

**[EUPL-1.2](LICENSE)** — European Union Public Licence v. 1.2.
Copyright (c) 2026 ubiclouder. *Licensed under the EUPL.*

Wybór przemyślany, nie przymuszony: produkt rozpowszechnia się przez
skopiowanie pliku binarnego na serwer oddziału, więc copyleft sięga każdego
wdrożenia; tekst jest autentyczny po francusku i w 23 innych językach, co
zmienia czas, jaki sprawa spędza przed działem prawnym placówki; artykuł 2
udziela patentów licencjodawcy, czego MIT by nie zrobiło; a artykuł 5 otwiera
kompatybilność ku GPL, AGPL, EPL, CeCILL, MPL i LiLiQ-R, jeśli później pojawi
się potrzeba mieszania.

To także licencja, którą europejskie administracje publiczne posługują się
między sobą: placówka publiczna nie musi renegocjować tego, co Unia już
napisała.

Pełne porównanie z MIT, Apache-2.0, BSD-3, MPL-2.0, GPL-3.0 i AGPL-3.0 —
przeprowadzone na realnym modelu dystrybucji i na drzewie zależności
zmierzonym na 253 crate'y, **100 % permisywne** — jest w
[`docs/license-analysis.md`](docs/license-analysis.md).

Klauzule dotyczące stron trzecich, w tym 21 crate'ów pod `Unicode-3.0`, których
tekst musi wędrować razem z plikami binarnymi, są w [`NOTICE`](NOTICE).

## Bezpieczeństwo

Zobacz [`SECURITY.md`](SECURITY.md): prywatny kanał zgłaszania, model zagrożeń
(szpitalna sieć lokalna, brak ekspozycji do internetu), utwardzenie pod realne
wdrożenie i to, co nie jest traktowane jako podatność.

## Uwaga historyczna

To repozytorium zainicjowano **po fakcie**: fazy A (prezentacja łóżek),
B (szkielet platformy) i C (sześć modułów) rozwijano bez historii. Stan
zacommitowany tutaj to zweryfikowana na zielono końcówka fazy C plus moduł Plan
Blanc. Historia projektowa sama jest w
[`docs/hospital-suite-plan.md`](docs/hospital-suite-plan.md).
