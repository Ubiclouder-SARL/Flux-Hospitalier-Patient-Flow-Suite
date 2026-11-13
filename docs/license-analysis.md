# Analyse de licence — Flux Hospitalier

**Résultat : EUPL-1.2 retenue et installée** (`LICENSE`, `Cargo.toml`, `NOTICE`).
Ce document conserve le raisonnement qui a conduit à ce choix.

**Question :** quelle licence open source adopter pour ce dépôt avant de le rendre public ?
**Méthode :** la comparaison est conduite sur la situation réelle du projet (modèle de
déploiement, secteur, arbre de dépendances mesuré), pas sur les définitions génériques.

---

## 1. Les faits qui contraignent le choix

### 1.1 Le modèle de distribution déclenche le copyleft

Le produit est livré en **copiant un dossier / un exécutable sur le serveur du
service**. C'est une *distribution* au sens du droit d'auteur, à chaque hôpital, à
chaque intégrateur.

Conséquence directe : les obligations d'une licence copyleft **ne sont pas
contournables par le modèle d'exploitation**. Contrairement à un SaaS classique où
l'on peut échapper à la GPLv3 en ne « distribuant » jamais, ici chaque
déploiement chez un tiers est une distribution. Le levier copyleft fonctionne
donc naturellement sur ce produit — c'est un argument fort, et c'est aussi la
raison pour laquelle l'AGPL n'apporte pas grand-chose de plus ici (voir §3.6).

### 1.2 L'arbre de dépendances ne contraint rien

Mesuré sur les 253 crates Rust extraits localement du registre (`registry/src/`),
plus les dépendances npm :

| Famille de licence | Crates |
|---|---|
| MIT (seul ou en dual) | 181 |
| Apache-2.0 (seul ou en dual) | 158 |
| Unicode-3.0 | 21 |
| BSD-2/3-Clause | 6 |
| ISC | 5 |
| Zlib | 4 |
| Unlicense | 7 |
| BSL-1.0 | 2 |
| 0BSD | 1 |

**Zéro GPL, zéro LGPL, zéro AGPL, zéro MPL.** Les frontaux npm (React, i18next,
react-router, Vite, TypeScript) sont MIT ou Apache-2.0.

Cela veut dire :

- **Aucune licence candidate n'est bloquée par les dépendances.** On peut choisir
  MIT comme on peut choisir AGPL-3.0 : dans les deux sens l'assemblage est légal.
  (Les licences permissives s'intègrent dans une œuvre copyleft ; l'inverse est
  aussi vrai ici puisqu'il n'y a pas de copyleft dans l'arbre.)
- **Une obligation transversale subsiste quel que soit le choix :** les 21 crates
  sous `Unicode-3.0` imposent la conservation de leur texte de licence. C'est le
  rôle du fichier `NOTICE`, et cela justifie de le maintenir même sous MIT.

### 1.3 Le secteur

Hôpitaux, dont publics, en France et en Europe. Deux conséquences pratiques :

- Les services juridiques d'un CHU instruisent des dossiers de licence. Un texte
  **traduit officiellement en français** et adossé à une institution change le
  temps que prend une réponse.
- La question « est-ce qu'on a le droit de le modifier et de le garder en interne ? »
  revient systématiquement. Elle doit avoir une réponse évidente et documentée.

---

## 2. Grille de comparaison

| Critère | MIT | Apache-2.0 | BSD-3 | MPL-2.0 | EUPL-1.2 | GPL-3.0 | AGPL-3.0 |
|---|---|---|---|---|---|---|---|
| **Famille** | Permissive | Permissive | Permissive | Copyleft faible (par fichier) | Copyleft faible (avec liste de compatibilité) | Copyleft fort | Copyleft fort + réseau |
| **Longueur du texte** | ~170 mots | ~11 000 car. | ~750 mots | ~14 000 car. | ~15 000 car. | ~35 000 car. | ~38 000 car. |
| **Grant de brevets explicite** | ❌ | ✅ (+ clause de rétorsion) | ❌ | ✅ | ✅ (art. 5) | ✅ | ✅ |
| **Les dérivés doivent rester open source** | ❌ | ❌ | ❌ | ✅ sur les fichiers modifiés | ✅ sur l'œuvre dérivée | ✅ sur l'œuvre entière | ✅ sur l'œuvre entière |
| **Revente fermée / rebranding sans retour** | Possible | Possible | Possible | Possible hors fichiers MPL | **Non** | Non | Non |
| **Obligation de fournir le source** | Sur demande du texte de licence | À la distribution | À la distribution | Avec les fichiers modifiés | À la distribution **et à l'accès réseau** | À la distribution | Distribution **+ interaction réseau** (art. 13) |
| **Texte faisant foi en français** | ❌ (traduction informelle) | ❌ | ❌ | ❌ | ✅ **24 langues autorisées** | ❌ | ❌ |
| **Mainteneur institutionnel** | — | Apache Software Foundation | — | Mozilla Foundation | **Commission européenne** | FSF | FSF |
| **Reconnue OSI** | ✅ | ✅ | ✅ | ✅ | ✅ (2019) | ✅ | ✅ |
| **Compatibilité de mélange** | Totale | Totale | Totale | Par fichier | **Liste explicite** (GPL-2.0+, GPL-3.0+, AGPL-3.0, EPL-2.0, LGPL-2.1/3) | Complexe | Complexe |
| **Anti « tivoïsation » (matériel verrouillé)** | ❌ | ❌ | ❌ | ❌ | ❌ | ✅ | ✅ |
| **Friction juridique côté hôpital** | Très faible | Faible | Faible | Moyenne | **Faible en Europe** | Moyenne à forte | Forte |

---

## 3. Ce que chaque choix signifierait *ici*

### 3.1 MIT

Déjà déclaré dans `Cargo.toml` (`license = "MIT"`), donc zéro modification de
manifeste. Adoption maximale, lecture immédiate.

**Ce qu'on accepte :** un intégrateur peut prendre le code, le renommer, le vendre
fermé à des hôpitaux, et ne rien rendre. Aucun grant de brevets : si un
contributeur apporte un procédé couvert par un brevet, le licence ne dit rien.
Pour un produit dont la valeur est justement dans des algorithmes d'affectation,
de matching et de résolution de capacité, c'est une angle mort réel.

**Verdict :** à éviter sauf si l'adoption prime totalement sur la réciprocité.

### 3.2 Apache-2.0

Le meilleur équilibre du côté permissif. Grant de brevets explicite des
contributeurs, clause de rétorsion (celui qui attaque en brevet perd la licence),
obligation de conserver le fichier `NOTICE`, et obligation d'indiquer les
modifications (§4b) — ce qui rend un fork identifiable au lieu d'être invisible.

**Ce qu'on accepte :** toujours pas d'obligation de réciprocité. Le fork fermé
reste légal.

**Verdict :** le choix par défaut si l'objectif est que le maximum de monde
l'utilise et contribue, et si l'on se protège d'abord sur les brevets.

### 3.3 BSD-3-Clause

Apache-2.0 en plus court, avec une clause de non-endorsement utile (« ne pas
utiliser le nom du projet pour promouvoir un dérivé »), mais **sans grant de
brevets**. Sur ce projet, elle est dominée par Apache-2.0 sur le plan qui compte.

**Verdict :** pas d'intérêt particulier ici.

### 3.4 MPL-2.0

Copyleft *par fichier* : les fichiers sous MPL restent MPL, mais on peut les
entourer de code propriétaire dans une même application. C'est la licence des
navigateurs, pensée pour « cœur ouvert, intégration fermée ».

Or ce projet n'a pas de modèle d'intégration fermée : il est livré en bloc, et sa
valeur est dans la cohérence de la plateforme, pas dans une interface qu'on
viendrait greffer. Le niveau par fichier crée de la complexité (il faut savoir
quels fichiers sont MPL) sans apporter de protection là où le risque se situe.

**Verdict :** mal adapté au modèle de livraison de ce produit.

### 3.5 EUPL-1.2 — *recommandation*

Licence de la Commission européenne, copyleft faible avec un mécanisme qui règle
le problème central du mélange de licences : l'**article 10** dresse une liste de
licences « compatibles » (GPL-2.0+, GPL-3.0+, AGPL-3.0, EPL-2.0, LGPL-2.1/v3)
avec lesquelles l'œuvre dérivée peut être diffusée. On obtient la réciprocité du
copyleft sans se fermer les combinaisons futures.

Trois avantages spécifiques au contexte :

1. **Vingt-quatre versions linguistiques font foi, dont le français.** Un service
   juridique de CHU lit le texte officiel dans sa langue. C'est un gain de temps
   de dossier considérable par rapport à une traduction non officielle de MIT ou
   d'Apache.
2. **L'article 5 prévoit un grant de brevets**, ce que MIT n'a pas.
3. **L'article 3 couvre l'accès réseau**, pas seulement la distribution : un
   hôpital ou un GHT qui héberge la suite pour d'autres établissements doit
   mettre le source à disposition de ceux qui y accèdent. Sur un produit livré
   par copie de binaire, cela ferme la porte dérobée du « on ne le distribue pas,
   on l'héberge ».

**Ce qu'on accepte :** un intégrateur qui veut fermer le code ne peut pas. C'est
le but. Contrepartie : l'EUPL est moins connue que MIT, il faut la nommer et
l'expliquer dans le README — ce que ce document fait.

**Verdict : recommandée** pour un produit logistique destiné au secteur hospitalier
européen, si l'on veut que les adaptations restent ouvertes et réversibles vers
l'amont.

### 3.6 GPL-3.0

Copyleft fort, propre, éprouvé, avec l'anti-tivoïsation. Mais ici :

- Le produit est déjà distribué par copie de binaire, donc la GPLv3 s'applique
  déjà à chaque déploiement : on obtient la réciprocité, comme avec l'EUPL.
- On perd le texte officiel en français et la liste de compatibilité.
- On garde la réputation de friction juridique auprès des services achats, sans
  gain fonctionnel par rapport à l'EUPL sur ce cas d'usage.

**Verdict :** cohérente, mais dominée par l'EUPL-1.2 pour ce contexte précis.

### 3.7 AGPL-3.0

L'AGPL existe pour fermer l'échappatoire du SaaS : l'article 13 oblige à offrir
le source à tout utilisateur qui interagit via le réseau.

**Or ce projet ne distribue jamais sans livrer le binaire.** L'obligation de
distribution joue déjà. L'article 13 ajoute une contrainte substantielle (offrir
le source aux agents hospitaliers qui se connectent, y compris sur une instance
interne non redistribuée) sans protéger davantage contre le fork fermé — que la
GPL couvrait déjà.

**Verdict :** la plus lourde des options, pour un bénéfice marginal ici. À
réserver si un modèle d'hébergement « éditeur » apparaît un jour et que la GPLv3
ne le couvre pas.

---

## 4. Recommandation

**EUPL-1.2**, avec `Apache-2.0` en alternative explicite si la priorité est
l'adoption large plutôt que la réciprocité.

Le raisonnement en une phrase : le produit se distribue par copie, donc le copyleft
a prise ; le secteur est européen et instruit des dossiers en français, donc
l'EUPL est la licence copyleft la moins coûteuse à faire accepter ; et sa liste de
compatibilité garde la porte ouverte vers GPL/AGPL/EPL si un besoin de mélange
apparaît plus tard.

### Coût d'un changement

La licence n'est verrouillée dans aucun code. Basculer sur une autre option se
résume à trois fichiers :

1. `LICENSE` — remplacer le texte intégral
2. `Cargo.toml` — le champ `license` du workspace (et `apps/desktop/src-tauri/Cargo.toml`)
3. `NOTICE` — l'en-tête (le corps, lui, est indépendant de la licence choisie :
   il documente les tiers, notamment `Unicode-3.0`)

Plus les badges du `README.md` et les en-têtes de `docs/license-analysis.md`.
Aucune modification de code source n'est nécessaire.

---

## 5. À faire quoi qu'il arrive

- **Conserver les mentions des tiers.** Le fichier `NOTICE` doit voyager avec les
  binaires distribués, en particulier pour les 21 crates `Unicode-3.0`.
- **Faire vérifier l'inventaire en CI.** Les chiffres de §1.2 sont mesurés sur une
  machine de développement. La CI doit régénérer l'inventaire
  (`cargo about` / `cargo-license`) et échouer si une licence copyleft ou une
  licence non listée apparaît dans l'arbre.
- **Ne pas mettre de licence dans les fichiers sources** (pas d'en-tête
  `// SPDX` obligatoire ici) : sous EUPL comme sous Apache, le fichier `LICENSE`
  à la racine suffit, et un en-tête par fichier est une dette de maintenance.
