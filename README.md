# Flux Hospitalier — Patient Flow Suite

**Dans la plupart des services, le lit se décide au téléphone, dans un tableur
partagé verrouillé chez celui qui l'a ouvert, et auprès de la personne qui sait.**
Flux Hospitalier répond à la place — *où est le lit, à qui il peut aller, qui
doit le libérer* — en temps réel, sur le mur TV du service comme sur le
téléphone de la coordinatrice.

*Non-clinical patient flow suite for hospitals: beds, meals, transport, services,
hygiene, equipment, visits and surge planning — one binary on the ward server.*

![licence EUPL-1.2](https://img.shields.io/badge/licence-EUPL--1.2-blue)
![CI](https://github.com/Ubiclouder-SARL/Flux-Hospitalier---Patient-Flow-Suite/actions/workflows/ci.yml/badge.svg)
![locales](https://img.shields.io/badge/locales-fr%20en%20de%20es%20it%20nl%20pl-blue)
![dépendances](https://img.shields.io/badge/d%C3%A9pendances-100%25%20permissives-green)
![télémétrie](https://img.shields.io/badge/t%C3%A9l%C3%A9m%C3%A9trie-aucune-green)
![modules](https://img.shields.io/badge/modules-8-lightgrey)

![Cockpit des lits — 129 lits, 95 libres, 24 occupés, un par chambre et par lit](docs/images/cockpit-lits.jpg)

---

**Langues** — [Français](README.md) · [English](README.en.md) ·
[Deutsch](README.de.md) · [Español](README.es.md) · [Italiano](README.it.md) ·
[Nederlands](README.nl.md) · [Polski](README.pl.md)

**Sommaire** — [Ce que ça remplace](#ce-que-ça-remplace) ·
[Le contrat produit](#le-contrat-produit) ·
[La frontière](#la-fronti%C3%A8re-est-un-avantage-pas-une-restriction) ·
[Modules](#les-huit-modules) ·
[Chiffres](#ce-qui-se-v%C3%A9rifie-plut%C3%B4t-que-de-se-promettre) ·
[Démarrage](#d%C3%A9marrage-rapide) · [Licence](#licence)

## Ce que ça remplace

| Le service, ce matin | Avec Flux Hospitalier |
|---|---|
| Un tableur de lits partagé, verrouillé chez celui qui l'a ouvert | Un état des lits **calculé**, jamais stocké deux fois |
| « Tu sais si un lit se libère ? » par téléphone | Le mur TV qui le dit, l'application qui le justifie |
| Les plateaux comptés à la main avant le déjeuner | Le comptage en plateaux, par unité et par repas |
| La chambre « libérée » parce que quelqu'un l'a décidé | La libération par **un inspecteur nommé**, horodatée |
| Le plan blanc improvisé dans un couloir | Un événement **déclaré, réversible et journalisé** |

## Le contrat produit

**Copier un dossier / un exécutable sur le serveur du service, et ça tourne** —
quel que soit le nombre de modules activés. Un seul binaire, la UI embarquée
dedans (`rust-embed`), une base PostgreSQL.

Pas d'agent à installer sur les postes. Pas de SaaS. Pas de dépendance à un
service externe : le mur TV du service et le téléphone de la coordinatrice
parlent au même serveur, et une coupure d'Internet ne change rien à l'état des
lits.

## La frontière est un avantage, pas une restriction

Flux Hospitalier **ne peut pas** devenir un dossier patient. Aucun diagnostic,
aucun soin, aucune constante vitale. La spécialité du service est le seul champ
qui touche aux soins, et elle sert à ordonner les flux, pas à traiter.

Ce que cette frontière achète — et qu'aucun module SIH n'achète :

- **Pas de projet d'urbanisme du SI.** Le produit ne touche pas le dossier
  médical : il ne se heurte ni au comité d'architecture, ni à la refonte du DPI,
  ni aux dix-huit mois de recette d'un module hospitalier.
- **Pas de données de santé à héberger.** Ce qui circule est logistique : un lit,
  un repas, un créneau, un droit d'entrée.
- **Déployable par le service, pas par la DSI.** Un binaire, une base, une
  après-midi.

Elle est tenue par le produit, pas par la bonne volonté de l'exploitant :

| Dans le périmètre | Hors périmètre |
|---|---|
| Quel lit est libre, réservé, en nettoyage, bloqué | Ce que le patient a |
| Qui dort dans quelle chambre, avec quel accompagnant | Constantes, traitements, prescriptions |
| Combien de plateaux à quelle heure | Régime clinique (le régime est une option de menu, pas un diagnostic) |
| Qui a le droit d'entrer, qui est dans le bâtiment | Antécédents |
| Quel lit ouvrir pendant une crise de capacité | Décision clinique de délestage |
| Quelle spécialité est affectée à quelle unité | Facturation, GHM/DRG |

**Ne seront pas implémentés :** facturation clinique, pharmacie, imagerie, paie et
RH, CSSD, maintenance biomédicale. Un champ logistique qui devient un dossier
médical est un bug, pas une fonctionnalité.

## Les huit modules

| Module | Ce que ça répond |
|---|---|
| **Lits** | Qui est où, quel lit est libre, réservé, en nettoyage, bloqué |
| **Repas** | Commandes par patient et par repas, comptage en plateaux pour la cuisine |
| **Transports** | File de demandes, affectation aux véhicules, créneaux |
| **Services** | Prestataires (coiffeur, aumônerie…), rendez-vous, location et prêt |
| **Hygiène** | Tournages de chambre, checklist, libération par un inspecteur nommé |
| **Matériel** | Registre des équipements, ordres de travail, plans de maintenance |
| **Visites** | Qui a le droit d'entrer maintenant, qui est dans le bâtiment |
| **Plan blanc** | Déclenchement et levée de la surcapacité, rappels nominatifs, journal |

**Capacité n'est pas un module** : la prévision est une vue sur Lits. Le plan
blanc, si — c'est un **événement**, avec ses tables, sa durée et sa
réversibilité.

![Mur TV du service — « Écrans de service », une tuile par lit, réservé en bleu, occupé en rouge, libre en vert](docs/images/mur-tv-lits.jpg)

Trois motifs transverses sont implémentés **une seule fois** et consommés par
plusieurs modules : **Verrou** (bloquer un lit), **Tournée** (un passage, un
agent, un horodatage), **Accompagnant** (qui dort avec qui).

Hiérarchie : `Hôpital → Bâtiment → Pôle → Unité → Chambre → Lit`. Les chambres
sont simples, doubles ou open space. Les écrans s'adaptent au desktop, à la
tablette et au téléphone.

![Repas — commandes du service, un choix par patient, comptage en plateaux](docs/images/repas-commandes.jpg)

## Ce qui se vérifie plutôt que de se promettre

| Ce qui est mesuré | Valeur |
|---|---|
| Modules livrés, pas annoncés | **8** |
| Tests automatisés — `cargo test --workspace` | **150** |
| Jeux de données exportables, périmètre contrôlé ligne à ligne | **33** |
| Locales auditées par script, pas à l'œil | **7** (fr / en / de / es / it / nl / pl) |
| Crates Rust, vérifiées licence par licence | **253**, 100 % permissives |
| Binaire à copier sur le serveur du service | **1** |

## Démarrage rapide

```bash
# Base de développement
docker compose up -d          # Postgres 16 sur le port 5433

# Front (à construire AVANT le back — la UI est embarquée dans le binaire)
cd apps/ui && npm ci && npx vite build && cd ../..

# Back
docker build -t pm-builder -f docker/Dockerfile.build .
docker run --rm -v "${PWD}:/src" \
  -v pm-cargo-registry:/usr/local/cargo/registry \
  -v pm-cargo-target:/target \
  -w /src pm-builder cargo build -p pm-server --target x86_64-unknown-linux-gnu

# Schéma + jeu de démonstration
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

Puis **`https://localhost:8443`** (TLS auto-signé par défaut — accepter le
certificat local) — `admin` / `admin-libre-2026`. Le jeu de démonstration
remplit l'hôpital de 129 lits et de patients fictifs : les captures ci-dessus
viennent de là, rien n'est simulé pour la galerie.

> ⚠️ **`--demo` crée 14 comptes à mot de passe connu. Réservé au
> développement.** L'exécutable l'imprime lui-même en les créant. Ne jamais
> déployer une base seedée en démo dans un hôpital. Voir `SECURITY.md`.

⚠️ `--target x86_64-unknown-linux-gnu` change le chemin de sortie :
`target/x86_64-unknown-linux-gnu/debug/flux-hospitalier`, **pas**
`target/debug/flux-hospitalier`. Lancer le second exécute un binaire périmé.

## Organisation

```
crates/pm-core      domaine : lits, chambres, unités, RBAC, motifs transverses
crates/pm-server    API HTTP + WebSocket, un router par module
apps/ui             SPA React sept langues (fr / en / de / es / it / nl / pl)
apps/desktop        coquille Tauri (en cours)
docker/             image de build, scripts de smoke
scripts/            build / package / kiosk / harnais côté Windows
docs/               plan de conception, analyse de licence, captures d'écran
```

Le registre `crates/pm-server/src/modules.rs` est la **source de vérité unique**
de ce qui existe comme module. Côté front, `apps/ui/src/modules/index.ts` ne fait
que mapper un `id` vers un composant. Ajouter un module = l'écrire dans le
registre, sans toucher au cœur.

## Trois conventions qui ne sont pas négociables

- **L'heure est locale à l'hôpital**, pas celle du navigateur ni celle du serveur.
  Tout passe par `apps/ui/src/hospitalTime.ts`. Une montre qui contredit
  l'horloge du service est pire que pas de montre.
- **Une disponibilité n'est jamais stockée deux fois.** Les modules posent et
  lèvent un `bed_blocks` (Verrou) ; `beds.is_active` n'est *pas* l'interrupteur
  de maintenance.
- **Une unité sans horaires configurés est fermée**, pas ouverte. La lecture
  permissive du silence est la réponse qui blesse.

D'autres règles, toutes issues de bugs réels, sont dans
[`CONTRIBUTING.md`](CONTRIBUTING.md).

## Gates

Aucune de ces commandes n'est décorative ; chacune a déjà attrapé un bug réel.

```bash
cargo test --workspace              # 150 tests
node scripts/i18n-audit.mjs         # clés manquantes, orphelines, paires de pluriel
npx tsc -b --force                  # 0 erreur de type
node scripts/harness.ps1            # harnais CRUD sur base jetable
node scripts/import-test.mjs        # harnais d'import des référentiels
```

`i18n-audit.mjs` existe parce qu'un balayage navigateur ne prouve que les états
qu'il a atteints : une chaîne d'erreur qui ne se déclenche qu'en conflit peut
rester brute pendant des mois.

Sous Windows, `cargo` natif est bloqué par Smart App Control (`os error 4551`) :
les builds passent par l'image `pm-builder`, y compris pour les tests.

## Contribuer

Un module arrive **par déclaration** dans `crates/pm-server/src/modules.rs`, pas
en modifiant le cœur : c'est le test d'acceptation que la plateforme tient ses
promesses. Les conventions de code, les gates et le pourquoi de chacune sont dans
[`CONTRIBUTING.md`](CONTRIBUTING.md).

- Idée, question, bug : ouvrez une [issue](https://github.com/Ubiclouder-SARL/Flux-Hospitalier---Patient-Flow-Suite/issues)
- Sécurité : **`info@ubiclouder.com`**, voir [`SECURITY.md`](SECURITY.md)

## Le logiciel est libre. Le garder en production a un prix.

Flux Hospitalier est sous EUPL-1.2 : vous le copiez, vous l'utilisez, vous le
modifiez, et vous ne nous devez rien. Il n'y a pas de licence à acheter — le code
est à vous.

Mais un serveur de service tourne dix ans. Il faut les correctifs de sécurité, la
reprise après incident, les évolutions que le service demande, et quelqu'un à
appeler à six heures du matin quand le mur TV est noir.

**Ubiclouder** assure le produit : déploiement chez vous, 100 % sur votre
infrastructure, maintenance avec SLA, support et montée en compétence des
équipes. Un contrat de maintien en condition opérationnelle, si vous en voulez un
— pas une obligation, une option.

👉 **Demander un devis** — [www.ubiclouder.com](https://www.ubiclouder.com/)
· 📞 **+352 27 99 78 51** (lundi–vendredi, 9h–18h)

## Licence

**[EUPL-1.2](LICENSE)** — European Union Public Licence v. 1.2.
Copyright (c) 2026 ubiclouder. *Licensed under the EUPL.*

Choix motivé, pas subi : le produit se distribue par copie d'un binaire sur le
serveur du service, donc le copyleft a prise sur chaque déploiement ; le texte
fait foi en français comme en 23 autres langues, ce qui change le temps que prend
un dossier devant un service juridique d'établissement ; l'article 2 accorde les
brevets du concédant, ce que MIT n'aurait pas fait ; et l'article 5 ouvre la
compatibilité vers GPL, AGPL, EPL, CeCILL, MPL et LiLiQ-R si un besoin de
mélange apparaît plus tard.

C'est aussi la licence que les administrations européennes utilisent entre elles :
un établissement public n'a pas à négocier ce que l'Union a déjà écrit.

La comparaison complète avec MIT, Apache-2.0, BSD-3, MPL-2.0, GPL-3.0 et
AGPL-3.0 — conduite sur le modèle de distribution réel et sur un arbre de
dépendances mesuré à 253 crates, **100 % permissifs** — est dans
[`docs/license-analysis.md`](docs/license-analysis.md).

Les mentions des tiers, notamment les 21 crates sous `Unicode-3.0` dont le texte
doit voyager avec les binaires, sont dans [`NOTICE`](NOTICE).

## Sécurité

Voir [`SECURITY.md`](SECURITY.md) : canal privé de signalement, modèle de menace
(réseau local hospitalier, pas d'exposition Internet), durcissement pour un
déploiement réel, et ce qui ne compte pas comme vulnérabilité.

## Note d'historique

Ce dépôt est initialisé **après coup** : les phases A (présentation des lits),
B (framework plateforme) et C (les six modules) ont été développées sans
historique. L'état commité ici est l'état vérifié vert de fin de phase C, plus
le module plan blanc. L'historique de conception, lui, est dans
[`docs/hospital-suite-plan.md`](docs/hospital-suite-plan.md).
