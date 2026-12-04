# Licence — fiche pratique

**Flux Hospitalier est distribué sous EUPL-1.2.** Texte intégral : [LICENSE](../LICENSE). Les mentions
des tiers : [NOTICE](../NOTICE).

L'UEPL (European Union Public Licence) est une licence copyleft faible publiée par la **Commission
européenne**, reconnue OSI depuis 2019, et traduite officiellement dans **24 langues**, dont le français.

## Ce que vous pouvez faire

- **Utiliser** le produit sans restriction de durée, de nombre de sites ou d'usage commercial.
- **Modifier** le code, y compris pour un usage interne à l'établissement, sans obligation de publier ces
  modifications tant que vous ne les distribuez pas.
- **Redistribuer**, à condition de respecter les obligations ci-dessous.
- **Intégrer** le produit dans un système plus large, si ce système reste sous une licence compatible.

## Ce que vous devez si vous distribuez une version modifiée

1. Fournir le **code source de l'œuvre dérivée** (l'obligation vaut aussi en cas d'**accès par réseau**).
2. Conserver la licence **UEPL-1.2** sur l'œuvre dérivée : un dérivé ne peut pas être refermé.
3. Conserver les **mentions de licence des tiers** — le fichier `NOTICE` doit voyager avec les binaires
   distribués, en particulier pour les 21 crates sous `Unicode-3.0`.
4. Signaler les modifications apportées.

**Ce que l'UEPL ne permet pas :** revendre ou redistribuer une version dérivée sous licence fermée, ou
faire du rebranding sans rendre le source disponible.

## Arbre de dépendances

Mesuré sur 253 crates Rust du registre et sur les dépendances npm :

| Famille de licence | Crates |
|---|---|
| MIT (seule ou en dual) | 181 |
| Apache-2.0 (seule ou en dual) | 158 |
| Unicode-3.0 | 21 |
| BSD-2/3-Clause | 6 |
| ISC | 5 |
| Unlicense | 7 |
| Zlib | 4 |
| BSL-1.0 | 2 |
| 0BSD | 1 |

**Zéro GPL, zéro LGPL, zéro AGPL, zéro MPL.** Les frontaux npm (React, i18next, react-router, Vite,
TypeScript) sont MIT ou Apache-2.0. L'arbre n'impose donc aucune obligation supplémentaire au-delà de la
conservation des mentions.

La CI régénère cet inventaire et **fait échouer le build** si une licence copyleft ou une licence non
listée apparaît dans l'arbre.

## Conventions du dépôt

- Pas d'en-tête `SPDX` dans les fichiers sources : le fichier `LICENSE` à la racine suffit, sous UEPL
  comme sous Apache-2.0.
- `NOTICE` est maintenu à jour à chaque ajout de dépendance.
