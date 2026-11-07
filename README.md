# Poinsignon Care

Suite de pilotage logistique pour hôpital. **Non médicale** : aucun diagnostic,
aucun soin, aucune constante vitale. La spécialité du service est le seul champ
qui touche aux soins, et elle sert à ordonner les flux, pas à traiter des
patients.

## Le contrat produit

**Copier un dossier / un exécutable sur le serveur du service, et ça tourne** —
quel que soit le nombre de modules activés. Un seul binaire, la UI embarquée
dedans (`rust-embed`), une base PostgreSQL.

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

**Capacité n'est pas un module** : c'est une vue sur Lits.

Trois motifs transverses sont implémentés **une seule fois** et consommés par
plusieurs modules : **Verrou** (bloquer un lit), **Tournée** (un passage, un
agent, un horodatage), **Accompagnant** (qui dort avec qui).

## Organisation

```
crates/pm-core      domaine : lits, chambres, unités, RBAC, motifs transverses
crates/pm-server    API HTTP + WebSocket, un router par module
apps/ui             SPA React trilingue (fr / en / de)
apps/desktop        coquille Tauri (en cours)
docker/             image de build, scripts de smoke
scripts/            build / package / kiosk côté Windows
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

## Build

Le host est Windows ; les builds Rust passent par l'image Docker `pm-builder`
(voir `docker/Dockerfile.build`) :

```powershell
docker run --rm -v "${PWD}:/src" -v pm-cargo-registry:/usr/local/cargo/registry `
  -v pm-cargo-target:/target -w /src pm-builder bash -c "cargo build -p pm-server --target x86_64-unknown-linux-gnu"
```

⚠️ `--target x86_64-unknown-linux-gnu` change le chemin de sortie :
`target/x86_64-unknown-linux-gnu/debug/patient-management`, **pas**
`target/debug/patient-management`. Lancer le second exécute un binaire périmé.

La UI est embarquée à la compilation : il faut `npx vite build` **avant** le
build Rust, sinon le binaire sert le bundle précédent.

## Gates

Aucune de ces commandes n'est décorative ; chacune a déjà attrapé un bug réel.

```powershell
cargo test --workspace                                   # 114 tests
node <temp>/smoke.mjs                                    # 48 checks comportementaux, idempotent
node <temp>/readback.mjs                                 # 75 checks de relecture, toutes lignes présentes
npx tsc -b --force                                       # 0 erreur
```

`readback.mjs` existe parce qu'un alias SQL manquant ne casse une liste **que si
des lignes existent** — donc `smoke.mjs`, qui crée ses lignes lui-même, ne
pouvait pas le voir.

## Note d'historique

Ce dépôt est initialisé **après coup** : les phases A (présentation des lits),
B (framework plateforme) et C (les six modules) ont été développées sans
historique. L'état commité ici est l'état vérifié vert de fin de phase C.
L'historique de conception, lui, est dans `hospital-suite-plan.md`.
