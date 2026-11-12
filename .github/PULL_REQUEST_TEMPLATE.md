<!--
Merci. Deux choses avant de remplir :

1. `CONTRIBUTING.md` décrit les quatre portes de vérification et les
   conventions de conception. Une PR qui casse une porte n'est pas mergée.
2. Si cette PR corrige un bug qui a une histoire (un état qui était faux,
   une seconde source de vérité), dites l'histoire dans le corps. C'est la
   partie la plus utile du diff.
-->

## Ce que fait cette PR

<!-- Une phrase. Puis le pourquoi, si le quoi ne suffit pas. -->

## Type de changement

- [ ] Correction de bug
- [ ] Évolution
- [ ] Refactor (pas de changement de comportement)
- [ ] Documentation
- [ ] Build / CI / packaging

## Portées touchées

<!-- Cocher ce que la PR traverse. Cela oriente la relecture. -->

- [ ] Backend (`crates/`)
- [ ] Frontend (`apps/ui/`)
- [ ] Migrations
- [ ] i18n (les 7 locales : fr / en / de / es / it / nl / pl)
- [ ] Export / import CSV
- [ ] Impression
- [ ] Politique / RBAC / grants

## Portes de vérification

<!-- Coller les sorties. Une porte non passée se dit, elle ne se cache pas. -->

```
$ cargo test --workspace

$ node scripts/i18n-audit.mjs

$ npx tsc -b --force

$ node scripts/harness.ps1        # si la surface API change
```

## Conceptions à vérifier

<!-- Cocher seulement ce qui s'applique réellement à ce diff. -->

- [ ] Aucune seconde source de vérité introduite (une capacité, une disponibilité
      n'existe qu'à un seul endroit)
- [ ] Les révocations / fermetures sont nominatives, pas par balayage
- [ ] Les champs « retirer » utilisent `is_active = false` plutôt que DELETE
- [ ] Un export a la même portée que l'écran correspondant, pas plus large
- [ ] Un import reste en dry-run par défaut et tout-ou-rien
- [ ] Les heures passent par l'horloge de l'hôpital, pas par celle du navigateur
- [ ] Une unité sans horaires configurés reste fermée
- [ ] Les trois locales sont complétées pour toute chaîne ajoutée
- [ ] Aucun champ médical introduit (diagnostic, soin, constante vitale)

## Captures

<!-- Si l'écran change. Desktop, tablette et téléphone si l'écran est responsive. -->
