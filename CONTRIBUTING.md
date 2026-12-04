# Contribuer

## Environnement

| | |
|---|---|
| Backend | Rust 1.99+, Axum 0.8, SQLx 0.9, PostgreSQL 16 |
| Frontend | React 18 + TypeScript 5.7 + Vite 6, i18next (fr / en / de / es / it / nl / pl) |
| Build | Image Docker `pm-builder` (`docker/Dockerfile.build`), via `scripts/build.ps1` |
| Base de dev | `docker compose up -d` → PostgreSQL sur le port **5433** |

Sous Windows, la compilation native est refusée par Smart App Control (`os error 4551`) : les builds
Rust passent par l'image Docker.

## Ordre de build

La UI est embarquée dans le binaire par `rust-embed` à la compilation : construire le front **avant**
le back.

```powershell
cd apps/ui
npm ci
npm run build          # puis seulement ensuite :
cd ../..
docker run --rm -v "${PWD}:/src" `
  -v pm-cargo-registry:/usr/local/cargo/registry `
  -v pm-cargo-target:/target `
  -w /src pm-builder cargo build -p pm-server --target x86_64-unknown-linux-gnu
```

`--target x86_64-unknown-linux-gnu` change le chemin de sortie :
`target/x86_64-unknown-linux-gnu/debug/flux-hospitalier`, **et non** `target/debug/flux-hospitalier`.

Si le bundle front a changé mais que le back ne s'est pas recompilé :

```powershell
(Get-Item crates\pm-server\src\main.rs).LastWriteTime = Get-Date
```

## Vérifications

Une PR doit passer les quatre portes suivantes.

```bash
cargo test --workspace              # domaine + serveur
node scripts/i18n-audit.mjs         # clés manquantes, orphelines, paires de pluriel
cd apps/ui && npx tsc -b --force    # types du front
node scripts/harness.ps1            # CRUD sur base jetable (puis crud-test.mjs)
node scripts/import-test.mjs        # import des référentiels
```

`crud-test.mjs` doit tourner sur une **base jetable**, jamais sur la démo : les sorties de lit, les
verrous d'ordre de travail et les menus retirés n'ont pas d'endpoint de suppression.

## Conventions de code

- **Une disponibilité n'est stockée qu'une fois.** Les modules posent et lèvent un `bed_blocks` ;
  `beds.is_active` n'est pas l'interrupteur de maintenance.
- **Retirer, pas supprimer.** Un lit avec un historique passe à `is_active = false`. Les lits ouverts en
  plan blanc sont fermés par propriété (`closed_as`), jamais par balayage.
- **Un export a la portée de l'écran.** Chaque jeu de données passe par `visible_units`.
- **Import en dry-run par défaut, tout-ou-rien.** Une ligne invalide n'écrit rien.
- **Une unité sans horaires configurés est fermée.**
- **L'heure est celle de l'hôpital**, pas celle du navigateur ni du serveur :
  `apps/ui/src/hospitalTime.ts`.
- `Option<Option<T>>` : absent = conserver la valeur stockée, `null` = effacer.
- sqlx 0.9 refuse le SQL non littéral : pas de `format!` pour composer une requête.
- `migrate!("./migrations")` embarque les migrations à la compilation : modifier une migration impose de
  recompiler.

## Traductions

Sept locales : **fr, en, de, es, it, nl, pl**. `fr.ts` définit le type `Messages`, que les six autres
doivent satisfaire : une clé ajoutée en français fait échouer le build des autres langues jusqu'à sa
traduction.

- Toute chaîne visible passe par une locale, jamais par une chaîne en dur.
- Une langue = `apps/ui/src/locales/<code>.ts` typé `Messages`, plus le code ajouté à `LANGUAGES` dans
  `apps/ui/src/i18n.ts`.
- Ne pas traduire dans `{{ }}`, ni les identifiants (noms de fichiers, ids de module, `--flags`, URLs,
  ce qui est entre backticks).
- Les clés `rules.*` sont des codes stables émis par `pm-core` : la clé ne change pas, seule la valeur se
  traduit.
- Conserver les paires de pluriel `_one` / `_other`.

## Commits

Un commit = une intention, à l'impératif, en anglais, avec le *pourquoi* dans le corps quand le *quoi*
ne suffit pas.

## Avant une PR

- [ ] Les quatre portes de vérification passent
- [ ] Aucun secret, aucun chemin local absolu, aucun identifiant dans un test
- [ ] Les sept locales complétées pour toute chaîne ajoutée
- [ ] Aucun diagnostic, soin ni constante vitale introduit
- [ ] Toute révocation touchant la capacité ou un verrou est nominative, pas par balayage
