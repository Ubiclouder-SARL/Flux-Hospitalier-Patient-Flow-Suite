# Security Policy

## Ce que ce produit n'est pas

**Flux Hospitalier n'est pas un dispositif médical.** La frontière est produit, pas
cosmétique : aucun diagnostic, aucun soin, aucune constante vitale. Le champ le
plus proche des soins est la spécialité du service, et il sert à ordonner les
flux logistiques, pas à traiter des patients.

Cela a une conséquence sur le reporting de sécurité : une vulnérabilité ici est
un problème d'**accès non autorisé à des données logistiques de patients**
(noms, chambres, lits, mouvements, visiteurs, repas, transports), pas un
problème de sécurité clinique. Traitez-la avec la sévérité d'un dossier de
données personnelles de santé *par proximité*, pas par contenu.

## Signaler une vulnérabilité

**Ne pas ouvrir d'issue publique pour un problème de sécurité.**

- Écrivez à **info@ubiclouder.com** en précisant « Flux Hospitalier » en objet.
- Si vous ne pouvez pas atteindre cette adresse, ouvrez une issue intitulée
  uniquement `Security contact` et demandez un canal privé — ne décrivez pas la
  faille dans le corps ni dans les commentaires.

Accusé de réception visé : **7 jours ouvrés**. Correctif visé : **30 jours** pour
une vulnérabilité à distance non authentifiée, **90 jours** autrement. Nous vous
associerons à la publication si vous le souhaitez.

## Modèle de menace retenu

Le produit est conçu pour tourner **sur le réseau local d'un service
hospitalier**, pas exposé sur Internet. Les hypothèses de sécurité en découlent.

| Menace | Posture |
|---|---|
| Accès réseau non authentifié depuis la LAN | Authentification obligatoire sur tout endpoint sauf `/api/branding` et `/health` |
| Vol de base de données | Mots de passe **Argon2id** ; sessions stockées sous forme de **SHA-256 du token**, jamais en clair |
| Force brute sur les identifiants | Compteur `failed_logins` et verrouillage temporaire (`locked_until`) |
| Énumération de comptes | Message d'erreur identique pour compte inexistant et mot de passe erroné |
| Escalade de privilèges par rôle | Le rôle de base ne suffit pas : chaque module exige un *grant* explicite (`user_module_access`), et à l'intérieur du module un **rôle nommé** est vérifié par sa chaîne, pas par la présence du grant |
| Fuite de données par export CSV | Chaque dataset passe par `visible_units` avant qu'une ligne soit rendue. Le dataset `users` est réservé admin et **n'inclut ni `password_hash` ni `failed_logins`** |
| Import CSV malveillant | Dry-run par défaut, tout-ou-rien, rapport ligne par ligne. L'import opérationnel (verrous, réservations, commandes de repas) n'existe **pas** en CSV |
| TLS | `rcgen` + `rustls` pour du HTTPS auto-signé en interne |

## Ce qui n'est pas considéré comme une vulnérabilité

- Les **comptes de démonstration** (`admin / admin-libre-2026` et les 13 autres)
  : ils ne sont créés **que** derrière `--demo` et l'exécutable imprime
  « change these before any real use » en les créant. Les retrouver sur une
  instance `--demo` est le comportement attendu. **Ne jamais déployer `--demo`
  en production.**
- L'absence de chiffrement au repos de la base PostgreSQL : c'est du ressort de
  l'opérateur (chiffrement du volume, contrôles d'accès au serveur).
- Une exposition directe sur Internet : le produit n'est pas conçu pour cela. Si
  vous le faites, vous ajoutez vous-même la surface — voir le durcissement ci-dessous.

## Durcissement pour un déploiement réel

1. **Ne pas passer `--demo`.** Créer les comptes via l'administration, avec des
   mots de passe d'au moins 10 caractères (contrainte appliquée serveur).
2. **Restreindre la portée réseau.** Le serveur d'unité n'a rien à faire sur un
   VLAN accessible depuis le poste d'un visiteur. Pare-feu, ou proxy en amont.
3. **TLS avec un CA interne**, pas le certificat auto-signé par défaut, dès que
   des postes clients autres que le mur TV se connectent.
4. **Sauvegardes chiffrées.** Une sauvegarde PostgreSQL contient des noms de
   patients, des chambres et des horaires de visite.
5. **Restreindre le dataset `users`** au rôle admin — c'est déjà le cas serveur,
   mais ne pas le contourner par un accès base direct.
6. **Journal d'audit.** `audit_log` conserve acteur, action, entité et détail.
   Le conserver, et ne pas le purger sans archivage.

## Versions supportées

| Version | Support |
|---|---|
| `0.1.x` | Corrections de sécurité |
| `< 0.1` | Non supporté |

Le produit est distribué en binaire unique copié sur le serveur du service. La
diffusion d'un correctif de sécurité suppose que l'exploitant le copie : prévoyez
le canal de mise à jour dans votre exploitation.
