# Contribuer

Merci de lire ce fichier avant d'ouvrir une pull request. Il explique comment
vérifier son travail et quelles conventions ne sont pas décoratives.

## Environnement

| | |
|---|---|
| Backend | Rust 1.99+, Axum 0.8, SQLx 0.9, PostgreSQL 16 |
| Frontend | React 18 + TypeScript 5.7 + Vite 6, i18next (fr / en / de / es / it / nl / pl) |
| Build | **Docker** `pm-builder` (obligatoire sous Windows, voir plus bas) |
| Base de dev | `docker compose up -d` → Postgres sur le port **5433** |

Sous Windows, la compilation native est bloquée par Smart App Control : les
binaires fraichement compilés et non signés sont refusés (`os error 4551`).
**Tous les builds Rust passent par l'image Docker** `docker/Dockerfile.build`,
via `scripts/build.ps1`. Ce n'est pas une préférence d'équipe, c'est une
contrainte de la machine de développement.

## Ordre de build (à ne pas inverser)

La UI est **embarquée dans le binaire** par `rust-embed` à la compilation. Il
faut donc construire le front **avant** le back :

```powershell
cd apps/ui
npm ci
npx vite build          # puis seulement ensuite :
cd ../..
docker run --rm -v "${PWD}:/src" `
  -v pm-cargo-registry:/usr/local/cargo/registry `
  -v pm-cargo-target:/target `
  -w /src pm-builder cargo build -p pm-server --target x86_64-unknown-linux-gnu
```

⚠️ `--target x86_64-unknown-linux-gnu` **change le chemin de sortie** :
`target/x86_64-unknown-linux-gnu/debug/patient-management`, et **non**
`target/debug/patient-management`. Lancer le second exécute un binaire périmé
sans aucun message.

Si le bundle front change mais que le back ne s'est pas recompilé, forcer :

```powershell
(Get-Item crates\pm-server\src\main.rs).LastWriteTime = Get-Date
```

## Les portes de vérification

Aucune de ces commandes n'est décorative : **chacune a déjà attrapé un bug réel**
dans ce projet. Une PR qui ne passe pas ces portes n'est pas mergée.

```bash
# 1. Tests unitaires du domaine et du serveur — 150 tests
cargo test --workspace

# 2. Couverture i18n — clés manquantes, clés orphelines, paires de pluriel
node scripts/i18n-audit.mjs

# 3. Types du front — 0 erreur
cd apps/ui && npx tsc -b --force

# 4. Harness CRUD sur base jetable — toute la surface API
node scripts/harness.ps1        # recrée le monde, puis lance crud-test.mjs
node scripts/import-test.mjs    # harnais d'import des référentiels
```

`i18n-audit.mjs` existe parce qu'un balayage navigateur ne prouve que les états
qu'il a atteints. Une boîte de dialogue derrière un bouton jamais cliqué, une
chaîne d'erreur qui ne se déclenche qu'en conflit, un slide de mur qui
n'apparaît que deux fois par jour : ceux-là peuvent porter une clé brute pendant
des mois, parce que le voir exige d'être vivant au bon moment.

`crud-test.mjs` doit tourner sur une **base jetable**, jamais sur la démo. Les
sorties de lit laissent des jobs de nettoyage, les ordres de travail posent des
verrous, les menus retirés disparaissent des listes. Rien de tout cela n'a d'endpoint
de suppression, par conception.

## Conventions de conception

Ce sont les règles qui ont émergé des bugs corrigés. Les violer recrée le bug.

### Une disponibilité n'est jamais stockée deux fois

Les modules posent et lèvent un `bed_blocks` (Verrou). `beds.is_active` **n'est
pas** l'interrupteur de maintenance. Une seconde source de vérité sur la
capacité, c'est exactement ce qui a fait perdre deux tournées de nettoyage leurs
verrous l'une à l'autre.

### Retirer, pas supprimer

Un lit qui porte un historique de séjour ne se supprime pas : on le met
`is_active = false`. Un enregistrement de module ne se supprime pas non plus.
Pour les lits ouverts en plan blanc, la levée ferme **par propriété**
(`closed_as`), jamais par balayage — un balayage ne sait pas quels lits il a
ouverts.

### L'export a la portée de l'écran, pas plus large

Chaque dataset d'export passe par `visible_units` avant qu'une ligne soit rendue.
Un export qui montre plus que l'écran correspondant est un bug, même si les
données sont « les mêmes ».

### L'import est en dry-run par défaut, et tout-ou-rien

Un fichier avec une ligne invalide n'écrit **rien**. La moitié d'un référentiel
est pire que pas de référentiel : un hôpital avec quatorze motifs de verrou où le
quinzième a été sauté doit se souvenir lequel manque, et ne le fera pas.

### Une unité sans horaires configurés est fermée

Pas ouverte. La lecture permissive du silence est la réponse qui blesse.

### L'heure est locale à l'hôpital

Pas celle du navigateur, pas celle du serveur. Tout passe par
`apps/ui/src/hospitalTime.ts`. Une montre qui contredit l'horloge du service est
pire que pas de montre.

## Pièges techniques connus

Ceux qui ont coûté le plus cher à diagnostiquer :

- **Postgres rejette `CREATE UNIQUE INDEX IF EXISTS`** — il faut `IF NOT EXISTS`.
  L'erreur remonte sur un numéro de ligne hors du fichier, parce que sqlx reporte
  sur le lot concaténé.
- **`migrate!("./migrations")` embarque les migrations à la compilation.**
  Modifier une migration impose de recompiler avant que `migrate` la voie.
- **`sqlx::FromRow` exige que chaque champ du struct soit une colonne sélectionnée.**
  Un alias manquant remonte à l'exécution en `no column found for name: X`.
- **sqlx 0.9 refuse le SQL non-littéral.** On ne peut pas composer une requête
  avec `format!` ; il faut l'écrire en dur.
- **`Option<Option<T>>`** : `if let Some(x) = &body.field` déja la couche
  externe. Binder `x.clone()` ; `.flatten()` sur l'interne ne compile pas.
  Convention : absent = conserver la valeur stockée, `null` = effacer.

## i18n

Sept locales : **fr, en, de, es, it, nl, pl**. Le français est la source —
c'est lui qui définit la forme, les autres sont typés contre elle.

Toute chaîne visible passe par une locale, jamais par une chaîne en dur. Une
langue = un fichier sous `apps/ui/src/locales/<code>.ts`, et `fr.ts` exporte le
type `Messages` que les six autres doivent satisfaire. Ajouter une clé côté
français fait donc **échouer le build dans les six autres langues** jusqu'à ce
qu'elle soit traduite. C'est voulu : une chaîne manquante sur un écran de service
n'est pas un détail cosmétique, c'est un coordinateur qui lit `rules.sex_mismatch`
à la place de la raison pour laquelle un lit est bloqué.

Ajouter une langue se fait en deux endroits, aucun des deux n'est gros :

1. déposer `apps/ui/src/locales/<code>.ts` typé `Messages` ;
2. ajouter le code à `LANGUAGES` dans `apps/ui/src/i18n.ts`.

Le sélecteur de la barre supérieure et celui de la connexion se rendent tous les
deux depuis `LANGUAGES`, et l'audit découvre les fichiers sur disque : ni l'un ni
l'autre n'ont besoin qu'on les prévienne. `LANGUAGE_LABELS` affiche chaque langue
dans sa propre langue — un locuteur qui ne lit pas l'interface est justement le
moins à même de reconnaître le nom de sa langue écrit dans une autre.

Les **paires de pluriel** comptent. Les effondrer sur une clé de base pour
satisfaire un audit produit « 1 chambres agrandies » sur un rapport de crise
imprimé. `resolveKey` dans `scripts/i18n-audit.mjs` résout une clé de base
quand la locale porte la paire `_one` / `_other`, ce que i18next fait réellement.

Ne pas traduire à l'intérieur de `{{ }}` : un placeholder traduit casse la chaîne
à l'exécution, silencieusement. Idem pour les identifiants qui apparaissent dans
les valeurs — noms de fichiers, ids de modules, `--flags`, URLs, et tout ce qui
est entre backticks. Les clés `rules.*` sont des codes stables émis par le moteur
de politique de pm-core : la clé ne bouge pas, seule la valeur se traduit.

## Style de commit

Un commit = une intention, résumée dans l'impératif, en anglais, avec le *pourquoi*
dans le corps quand le quoi ne suffit pas :

```
Make the cleaning board count the beds that are actually waiting

The board counted rooms with an open turnover, which included rooms whose
only bed had already been released. It showed work that was done.
```

## Avant d'ouvrir une PR

- [ ] Les quatre portes de vérification passent
- [ ] Pas de secret, pas de chemin local absolu, pas de credential dans un test
- [ ] Les sept locales sont complétées pour toute chaîne ajoutée
- [ ] Le comportement non médical est respecté (aucun diagnostic, soin ni constante)
- [ ] Si un champ touche à la capacité ou à un verrou : la révocation est
      nominative, pas par balayage
