# Poinsignon Care — Non Medical Patient Management

**Suite de pilotage logistique pour hôpital. Non médicale : aucun diagnostic,
aucun soin, aucune constante vitale.** La spécialité du service est le seul champ
qui touche aux soins, et elle sert à ordonner les flux, pas à traiter des
patients.

![licence EUPL-1.2](https://img.shields.io/badge/licence-EUPL--1.2-blue)
![CI](https://github.com/ubiclouder/PatientManagement/actions/workflows/ci.yml/badge.svg)
![locales](https://img.shields.io/badge/locales-fr%20%2F%20en%20%2F%20de-blue)
![deps](https://img.shields.io/badge/d%C3%A9pendances-100%25%20permissives-green)

---

## Le contrat produit

**Copier un dossier / un exécutable sur le serveur du service, et ça tourne** —
quel que soit le nombre de modules activés. Un seul binaire, la UI embarquée
dedans (`rust-embed`), une base PostgreSQL.

Pas d'agent à installer sur les postes. Pas de dépendance à un service externe.
Le mur TV du service et le poste de la coordinatrice parlent au même serveur.

## La frontière

Elle est tenue par le produit, pas par la bonne volonté de l'exploitant.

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

## Modules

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
blanc, si — c'est un **événement**, avec ses tables, sa durée et sa réversibilité.

Trois motifs transverses sont implémentés **une seule fois** et consommés par
plusieurs modules : **Verrou** (bloquer un lit), **Tournée** (un passage, un
agent, un horodatage), **Accompagnant** (qui dort avec qui).

Hiérarchie : `Hôpital → Bâtiment → Pôle → Unité → Chambre → Lit`. Les chambres
sont simples, doubles ou open space. Les écrans s'adaptent au desktop, à la
tablette et au téléphone.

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
  /target/x86_64-unknown-linux-gnu/debug/patient-management \
  --database-url "postgres://pm:pm-dev@host.docker.internal:5433/patientmgmt" \
  migrate && \
docker run --rm --add-host=host.docker.internal:host-gateway \
  -v "${PWD}:/src" -v pm-cargo-target:/target -w /src pm-builder \
  /target/x86_64-unknown-linux-gnu/debug/patient-management \
  --database-url "postgres://pm:pm-dev@host.docker.internal:5433/patientmgmt" \
  seed --demo --force
```

Puis **`https://localhost:8443`** (TLS auto-signé par défaut — accepter le
certificat local) — `admin` / `admin-libre-2026`.

> ⚠️ **`--demo` crée 14 comptes à mot de passe connu. Réservé au
> développement.** L'exécutable l'imprime lui-même en les créant. Ne jamais
> déployer une base seedée en démo dans un hôpital. Voir `SECURITY.md`.

⚠️ `--target x86_64-unknown-linux-gnu` change le chemin de sortie :
`target/x86_64-unknown-linux-gnu/debug/patient-management`, **pas**
`target/debug/patient-management`. Lancer le second exécute un binaire périmé.

## Organisation

```
crates/pm-core      domaine : lits, chambres, unités, RBAC, motifs transverses
crates/pm-server    API HTTP + WebSocket, un router par module
apps/ui             SPA React trilingue (fr / en / de)
apps/desktop        coquille Tauri (en cours)
docker/             image de build, scripts de smoke
scripts/            build / package / kiosk / harnais côté Windows
docs/               plan de conception, analyse de licence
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
cargo test --workspace              # 143 tests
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
