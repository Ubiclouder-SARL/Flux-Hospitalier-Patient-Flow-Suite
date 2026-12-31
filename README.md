# Flux Hospitalier — Patient Flow Suite

Suite de gestion des flux patients **non clinique** pour hôpital : lits, repas, transports,
services, hygiène, matériel, visites et plan blanc. Un seul exécutable sur le serveur du
bâtiment, interface temps réel sur le poste, le téléphone et l'écran mural du service.

![licence EUPL-1.2](https://img.shields.io/badge/licence-EUPL--1.2-blue)
![CI](https://github.com/Ubiclouder-SARL/Flux-Hospitalier-Patient-Flow-Suite/actions/workflows/ci.yml/badge.svg)
![locales](https://img.shields.io/badge/locales-fr%20en%20de%20es%20it%20nl%20pl-blue)
![télémétrie](https://img.shields.io/badge/t%C3%A9l%C3%A9m%C3%A9trie-aucune-green)

**Langues** — [Français](README.md) · [English](README.en.md) ·
[Deutsch](README.de.md) · [Español](README.es.md) · [Italiano](README.it.md) ·
[Nederlands](README.nl.md) · [Polski](README.pl.md)

![Cockpit des lits](docs/images/cockpit-lits.jpg)

- **Projet pilote :** CH Val-de-Marne (site pilote).
- **Licence :** EUPL-1.2 — [LICENSE](LICENSE).
- **Vulnérabilité de sécurité :** [SECURITY.md](SECURITY.md), ne pas ouvrir d'issue publique.
- **Langues de l'interface :** fr · en · de · es · it · nl · pl.

## Ce que le produit couvre, et ce qu'il ne couvre pas

| Dans le périmètre | Hors périmètre |
|---|---|
| Identité administrative, chambre, lit, mouvements | Antécédents, allergies, constantes, médicaments |
| Commandes, transferts, livraisons, plan blanc | Prescription, dosage |
| Repas, transports, hygiène, matériel, visites, services | Imagerie, comptes rendus |

Aucun diagnostic, aucun soin, aucune donnée clinique.

## Modules

| Module | Écrans |
|---|---|
| **Lits** | Cockpit temps réel, admission, demandes de lit, négociation entre services, réservations, historique, journal |
| **Repas** | Commandes, cuisine, menus |
| **Transports** | File d'attente, planning, flotte |
| **Services** | Rendez-vous, planning semaine, prestataires, location, catalogue |
| **Hygiène** | Tableau ménage, tournées |
| **Matériel** | Ordres, registre, plans |
| **Visites** | Hall d'accueil, heures de visite |
| **Plan blanc** | Déclenchement, capacité de crise, rappels, triage, supervision, fiches dynamiques, recoupement, réconciliation, journal, levée |

Les huit modules sont dans l'exécutable, sans option payante. Ce qu'un utilisateur voit dépend
de son rôle et de ses unités, pas d'une licence. L'utilisation quotidienne des sept modules
logistiques est documentée dans [docs/documentation-logistique.md](docs/documentation-logistique.md) ;
le module Plan blanc (gestion de crise) dans [docs/documentation-plan-blanc.md](docs/documentation-plan-blanc.md).

## Démarrage rapide

Aucune installation : l'exécutable et ses données tiennent dans un dossier, déplaçable.

```powershell
.\flux-hospitalier.exe migrate
.\flux-hospitalier.exe seed
.\flux-hospitalier.exe serve --embedded
```

Interface : **https://localhost:8443** — connexion `demo-admin` / `admin-libre-2026`, **à changer
immédiatement**.

- `seed` insère la configuration livrée (unités, tranches d'âge, règles, comptes de démonstration).
  `seed --demo` ajoute en plus des patients, séjours et mouvements fictifs — pour une démo ou un test.
  `seed --no-demo-accounts` désactive tous les comptes `demo-*` — `demo-admin` compris — et retire
  leur rappel de la page de connexion. La seule porte d'entrée devient un compte administrateur de
  l'hôpital ; le seed en crée un si la base n'en a aucun. Cette opération est définitive : rien ne
  réactive les comptes de démonstration.
- `serve` applique les migrations au démarrage : `migrate` n'est utile qu'une seule fois.
- `--embedded` démarre le PostgreSQL embarqué (créé au premier lancement). Sans cette option,
  l'application se connecte à la base indiquée dans `pm.toml` ou `PM_DATABASE_URL`.
- Pour repartir de zéro : `seed --force` (efface les données existantes).

Base de développement (tests, contribution) : `docker compose up -d` fournit un PostgreSQL 16 sur
le port **5433**, conforme à l'URL par défaut `postgres://pm:pm-dev@localhost:5433/fluxhospitalier`.

## Commandes

| Commande | Effet |
|---|---|
| `migrate` | crée ou met à jour le schéma |
| `seed` | insère la configuration livrée — `--demo` : patients fictifs, `--force` : efface avant, `--no-demo-accounts` : désactive définitivement les comptes `demo-*` |
| `serve` | démarre le serveur (HTTPS par défaut, migrations automatiques) |
| `serve --embedded` | utilise le cluster PostgreSQL embarqué |
| `serve --http` | HTTP simple — réseau de confiance uniquement |
| `serve --host <nom\|IP>` | ajoute un nom ou une IP au certificat TLS (répétable) |
| `serve --no-migrate` | démarre sans appliquer les migrations |
| `backup -o <fichier>` | sauvegarde la base dans un fichier |
| `restore -i <fichier> [--yes]` | restaure une sauvegarde |
| `db init \| start \| stop \| status \| url` | gère le cluster embarqué |
| `ca show` | affiche le certificat de l'autorité interne |
| `ca trust-script [-o <fichier>]` | écrit les scripts client (Windows **et** Linux) qui installent cette autorité dans le magasin de confiance du système |
| `update check \| apply` | met à jour à partir d'un binaire déposé dans le dossier `update/` |
| `version` | affiche la version |

Le certificat et l'autorité interne sont générés au premier `serve`. Pour que les postes clients
n'aient pas d'avertissement : `ca trust-script` écrit `install-trust.ps1` **et** `install-trust.sh`,
à exécuter sur chaque poste — le `.ps1` sous Windows, le `.sh` sous Linux (`sudo` requis) — en l'ayant
copié **avec `ca.pem` dans le même dossier**. Sans le fichier à côté de lui, le script indique l'URL
`https://<serveur>/ca.pem` où le prendre.
`--host` sert quand le serveur est atteint par un nom ou une IP autre que `localhost`, `127.0.0.1`
ou `::1` : ces trois-là sont toujours couverts par le certificat.

**Attention en conteneur.** La liste des noms du certificat est construite depuis ce que le processus
voit, et dans un conteneur ce sont le nom et l'IP *du conteneur* — jamais ceux de la machine hôte.
Démarré sans `--host`, tout client qui passe par le nom de la machine obtient `SSL_ERROR_BAD_CERT_DOMAIN`,
même avec l'autorité correctement importée. Lister donc explicitement le nom de la machine et les adresses
utilisées : `docker/serve-lan.sh` le fait et vérifie chaque nom après le démarrage.

Chaque navigateur a son propre magasin de confiance. Côté Windows, `install-trust.ps1` écrit dans le magasin
de l'utilisateur, qui couvre Edge, Chrome et les outils Windows — **pas Firefox**, qui garde son magasin NSS.
Côté Linux, `install-trust.sh` passe par `update-ca-certificates` (Debian, Ubuntu) ou `update-ca-trust`
(Fedora, RHEL) ; `curl`, `wget`, `openssl` et Chromium lisent ce magasin, et **Firefox ne le lit que s'il a
été lié à `p11-kit-trust`** — ce que font les versions de bureau Ubuntu et Debian. Firefox se corrige donc à
la main dans *Paramètres → Vie privée et sécurité → Certificats → Afficher les certificats → Autorités*, ou
en passant `security.enterprise_roots.enabled` à `true` dans `about:config`. Supprimer **toutes** les entrées
du même nom avant d'importer : une seule ancienne clé restante produit
`SEC_ERROR_BAD_SIGNATURE`, le nom correspondant sans que la clé corresponde.

Le fichier à importer se télécharge sans accès au serveur : `https://<adresse-du-serveur>/ca.pem`, depuis un
poste qui accepte déjà le certificat. C'est le seul chemin possible pour un poste qui le refuse — un navigateur
qui rejette la connexion ne peut pas afficher une page expliquant comment la réparer. L'import règle tous les
noms d'un coup, alors qu'une exception accordée sur l'écran d'avertissement ne vaut que pour le nom tapé ce
jour-là : `ubivictus` accepté et `localhost` refusé est le résultat habituel, et il ressemble à s'y méprendre
à « le login ne marche pas ».

## Configuration

Fichier `pm.toml` posé **à côté de l'exécutable**, une clé par ligne. Priorité : variables
d'environnement, puis `pm.toml`, puis les valeurs par défaut.

| Clé | Défaut | Rôle |
|---|---|---|
| `database_url` | `postgres://pm:pm-dev@localhost:5433/fluxhospitalier` | base PostgreSQL |
| `bind_addr` | `0.0.0.0:8443` | adresse et port d'écoute |
| `data_dir` | dossier de l'exécutable | données, sauvegardes, certificats |
| `tls` | `true` | HTTPS avec l'autorité interne |
| `session_ttl_hours` | `12` | durée de vie d'une session |
| `max_failed_logins` | `8` | échecs avant verrouillage d'un compte |
| `lockout_minutes` | `15` | durée du verrouillage |
| `max_failed_logins_per_ip` | `30` | échecs tolérés par adresse IP avant limitation |
| `login_throttle_minutes` | `5` | fenêtre de comptage des échecs par IP |
| `request_sla_minutes` | `45` | délai de réponse attendu d'un service avant escalade d'une demande de lit |
| `pg_port` | `15433` | port du cluster embarqué (boucle locale uniquement) |
| `pg_bin_dir` | à côté de l'exécutable, puis `PATH` | emplacements de `initdb`, `pg_dump`, `psql` |
| `gtm_id` | *(vide)* | identifiant de conteneur Google Tag Manager. Vide = rien n'est chargé depuis un tiers |

Variables d'environnement : `PM_DATABASE_URL`, `PM_BIND`, `PM_DATA_DIR`, `PM_TLS`, `PM_GTM_ID`,
`PM_PG_PORT`, `PM_PG_BIN`.

Éléments créés à côté de l'exécutable : `postgres/` (cluster embarqué), `backups/`, `db_password`
(mot de passe du cluster embarqué, à garder comme un secret), `logs/`, et `update/` pour une mise
à jour hors ligne. Les photos importées sont limitées à 4 par fiche et 5 Mo à l'envoi, puis
redimensionnées.

## Comptes, rôles et droits

Un compte a **un rôle global**, **un rôle par module** et **une liste d'unités**. Une liste
d'unités vide donne accès à tout l'établissement ; sinon l'utilisateur ne voit que ses unités et
ceux qui y sont pris en charge.

| Rôle | Droit |
|---|---|
| `viewer` | consultation dans son périmètre |
| `unit_coordinator` | place les lits, commande, gère ses unités ; doit demander pour le reste |
| `bed_manager` | voit et arbitre tout l'établissement, valide les dérogations |
| `admin` | console d'administration, comptes, structure, règles, imports |

**Export CSV :** c'est un droit distinct, **désactivé par défaut**, accordé utilisateur par
utilisateur dans Administration → Utilisateurs (colonne « Export autorisé »). Les administrateurs
l'ont sans que la case soit modifiable. Un export ne sort jamais plus de lignes que ce que l'appelant
voit à l'écran.

**Recherche hors périmètre :** un coordinateur ne liste que les patients de ses unités. Trouver
quelqu'un d'autre — une admission, un transport venant d'ailleurs — passe par la recherche, qui
exige un terme et **est journalisée** (`patient.search`, avec le terme et le nombre de résultats).

## Console d'administration

Administration (réservée aux administrateurs) : **Marque**, **Règles**, **Structure** (pôles,
unités, chambres, lits, spécialités), **Tranches d'âge**, **Compatibilité des profils**,
**Utilisateurs**, **Motifs de blocage**, **Types de chambre**, **Profils de service**,
**Données** (jeux exportables et importables, selon le compte), **Journal d'audit**.

Le moteur de placement ne place jamais personne : il classe tous les lits et explique chaque
blocage, avec l'autorité nécessaire pour le lever. Les motifs de blocage, les types de chambre et
les profils de service se règlent dans cette console.

Imports acceptés : référentiels et patients uniquement. Séjours, ménages et commandes ne sont pas
importables : ce sont la trace de ce qui s'est passé.

## Affichage et accès

- **Écran mural du service** : `scripts\kiosk.ps1` ouvre le tableau en plein écran, sans barre
  ni onglets, avec le navigateur déjà installé (Edge ou Chrome). Aucune installation requise.
- **Poste et téléphone** : le site est installable en PWA (Chrome, Edge, Safari).
- **Serveur d'affichage dédié** (`apps/desktop`, Tauri 2) : optionnel, voir
  [apps/desktop/README.md](apps/desktop/README.md).
  Étape indispensable avant d'installer un `.exe` sur un poste :
  `Set-AuthenticodeSignature -Certificate (Get-PfxCertificate .\code-signing.pfx) …`, sinon
  Smart App Control bloque le fichier.

## Sécurité côté exploitation

- HTTPS avec autorité interne au démarrage ; `--http` explicitement réservé à un réseau de confiance.
- En-têtes de sécurité et Content-Security-Policy stricte sur toutes les réponses.
- Session dans un cookie `httpOnly` ; le jeton de WebSocket est à usage unique.
- Verrouillage des comptes et limitation par adresse IP paramétrables (`pm.toml`).
- Export soumis à un droit explicite et au périmètre d'unités de l'appelant.
- Journaux d'audit consultables dans la console ; télémétrie par défaut : **aucune**.

Le détail des contrôles, du durcissement et de ce qui n'est pas considéré comme une vulnérabilité
est dans [SECURITY.md](SECURITY.md).

## Déploiement production (Coolify)

L'image de production se construit avec `docker/Dockerfile.prod` (bundle UI + binaire Rust dans
une image `debian-slim`) et se déploie avec `docker-compose.coolify.yml` : deux services,
l'application et PostgreSQL. Coolify termine le TLS et route votre domaine vers le service `app`
sur le port 8443 ; l'application elle-même répond en HTTP simple (`serve --http`).

1. Dans Coolify : nouveau projet → type de resource *Docker Compose* → ce dépôt, fichier
   `docker-compose.coolify.yml`.
2. Renseignez dans l'environnement Coolify : `POSTGRES_PASSWORD`, `PM_PUBLIC_URL` (origine
   publique, par exemple `https://demo.example.com`), puis le relais SMTP : `SMTP_HOST`,
   `SMTP_PORT` (`465` = TLS implicite, `587` = STARTTLS), `SMTP_USER`, `SMTP_PASS`, et
   `LEAD_TO_EMAIL` (destinataire de l'équipe, par défaut `info@ubiclouder.com`).
3. Déployez. L'application migre la base au démarrage et affiche les comptes de démonstration
   (`demo-*`) tant que le mode production n'a pas été activé.

### Passage en production (irréversible)

La bascule démonstration → production est une commande explicite, et elle est définitive :

    docker compose exec app flux-hospitalier promote --production

Elle efface les données et les comptes de démonstration, supprime toutes les bases de démos
hébergées (`demo_*`), crée l'administrateur sécurisé défini par `PM_ADMIN_USERNAME` /
`PM_ADMIN_PASSWORD` (minimum 12 caractères) et écrit le marqueur de production. Ensuite, plus
rien ne réactive la collecte de prospects ni les comptes de démonstration.

## Documentation

- [docs/documentation-logistique.md](docs/documentation-logistique.md) — utilisation au
  quotidien : lits, repas, transports, services, hygiène, matériel, visites.
- [docs/documentation-plan-blanc.md](docs/documentation-plan-blanc.md) — gestion de crise :
  déclenchement, capacité, rappels, triage, cellules, journal, levée.
- [docs/README.md](docs/README.md) — index de la documentation utilisateur.
- [docs/documentation-logistique.en.md](docs/documentation-logistique.en.md) et
  [docs/documentation-plan-blanc.en.md](docs/documentation-plan-blanc.en.md) — traductions anglaises
  des deux guides utilisateur.
- [SECURITY.md](SECURITY.md) — signaler une faille, durcissement d'exploitation, versions supportées.
- [docs/security-release-2026-12-02.md](docs/security-release-2026-12-02.md) — contrôles appliqués
  lors de la dernière revue de sécurité, et éléments restants à surveiller.
- [apps/desktop/README.md](apps/desktop/README.md) — construire et déployer le serveur d'affichage.
- [CONTRIBUTING.md](CONTRIBUTING.md) — uniquement si vous modifiez le code.
