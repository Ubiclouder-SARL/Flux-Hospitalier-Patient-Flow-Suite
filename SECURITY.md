# Security Policy

**Flux Hospitalier n'est pas un dispositif médical** : aucun diagnostic, aucun soin, aucune constante
vitale. Une vulnérabilité dans ce produit est un problème d'**accès non autorisé à des données
logistiques de patients** (noms, chambres, lits, mouvements, visiteurs, repas, transports).

Le produit est conçu pour tourner **sur le réseau local d'un établissement**, pas exposé sur Internet.

## Signaler une vulnérabilité

**Ne pas ouvrir d'issue publique pour un problème de sécurité.**

- Écrivez à **info@ubiclouder.com** en précisant « Flux Hospitalier » en objet.
- Si cette adresse est injoignable, ouvrez une issue intitulée uniquement `Security contact` et demandez
  un canal privé — ne décrivez pas la faille dans le corps ni dans les commentaires.

Accusé de réception visé : **7 jours ouvrés**. Correctif visé : **30 jours** pour une vulnérabilité à
distance non authentifiée, **90 jours** autrement. Publication conjointe sur demande.

## Contrôles en place

| Domaine | Contrôle |
|---|---|
| Mots de passe | **Argon2id** |
| Sessions | Stockées sous forme de **SHA-256 du token**, jamais en clair |
| Transport de session | Cookie `pm_session` **httpOnly** ; jeton CSRF dérivé, exigé sur les écritures via cookie ; `Authorization: Bearer` accepté pour les clients non-UI |
| WebSocket | Jeton de poignée de main **à usage unique**, valable 30 s ; le token de session n'apparaît jamais dans une URL |
| Force brute sur un compte | Compteur d'échecs et verrouillage temporaire (`max_failed_logins`, `lockout_minutes`) |
| Force brute distribué | Compteur et limitation **par adresse IP** (`max_failed_logins_per_ip`, `login_throttle_minutes`) |
| Énumération de comptes | Message identique pour compte inexistant et mot de passe erroné ; compte inconnu vérifié contre un hash factice pour un temps de réponse homogène |
| En-têtes HTTP | HSTS, `X-Content-Type-Options`, `X-Frame-Options`, `Referrer-Policy`, `Permissions-Policy` et **Content-Security-Policy stricte** (sans `'unsafe-inline'`) sur toutes les réponses |
| Messages d'erreur | Les erreurs internes et base de données ne sortent pas : le client reçoit un code et un identifiant technique, le détail part dans les journaux |
| Export CSV | Droit **explicite** par utilisateur (`export_allowed`, désactivé par défaut) **et** périmètre d'unités de l'appelant ; le contrôle précède la résolution du nom de jeu de données |
| Garde-fou formules CSV | Les cellules commençant par `=`, `+`, `-`, `@`, tab ou CR sont neutralisées à l'écriture |
| Annuaire patients | `GET /api/patients` limité aux unités visibles ; la recherche hors périmètre exige un terme et est **auditée** (`patient.search`) |
| Rôles | Le rôle de base ne suffit pas : chaque module exige un *grant* explicite (`user_module_access`), et à l'intérieur du module un rôle nommé est vérifié par sa chaîne, pas par la présence du grant |
| Jeu de données `users` | Réservé admin, **sans `password_hash` ni `failed_logins`** |
| Import CSV | Dry-run par défaut, tout-ou-rien, rapport ligne par ligne. L'import opérationnel (verrous, réservations, commandes de repas) n'existe **pas** en CSV |
| TLS | HTTPS par défaut, autorité interne générée localement (`rcgen` + `rustls`). Le serveur présente **la feuille et la CA** ; le certificat couvre `localhost`, `127.0.0.1` et `::1` en plus des noms fournis ; `ca.pem` est réconcilié à chaque démarrage avec la CA qui signe réellement, et **n'est réécrit que si son identité (nom + clé) a changé** |
| Requête en clair sur le port TLS | Elle reçoit une **307 vers l'URL `https`** du même hôte plutôt qu'une alerte TLS brute (celle que Docker Desktop affiche quand son lien `http://` envoie du HTTP en clair sur le port chiffré). Le `Host` demandé n'est reporté dans `Location` **que s'il figure au certificat** ; sinon repli sur `localhost`, pour que la redirection ne puisse pas servir de redirection ouverte |
| Distribution de l'autorité interne | `GET /ca.pem` (sans session) sert le certificat de l'autorité en pièce jointe, pour qu'un poste qui refuse le certificat puisse aller chercher l'ancre à importer. Rien de confidentiel n'y transite : ce sont les octets que le handshake TLS envoie déjà à n'importe quel client ; la clé privée n'y apparaît jamais, et c'est vérifié par test. Les scripts client générés par `ca trust-script` couvrent Windows et Linux, cherchent `ca.pem` à côté d'eux, et relisent le magasin après écriture : un outil qui sort 0 sans rien installer est signalé comme échec plutôt que cru |
| Télémétrie | Aucune par défaut. Le chargement d'un tiers (Google Tag Manager) est opt-in, par `gtm_id` ; il élargit alors `script-src`, `img-src`, `connect-src` et `frame-src`, jamais `style-src` |

Le détail, finding par finding, est dans
[docs/security-release-2026-12-02.md](docs/security-release-2026-12-02.md).

## Ce qui n'est pas considéré comme une vulnérabilité

- Les **comptes de démonstration** (`demo-admin / admin-libre-2026` et les 15 autres) : ils ne sont créés
  **que** derrière `--demo`, et le programme l'imprime en les créant. Les retrouver sur une instance
  `--demo` est le comportement attendu. **Ne jamais déployer `--demo` en production.**
- L'**absence de chiffrement au repos** de la base PostgreSQL : c'est du ressort de l'opérateur
  (chiffrement du volume, contrôles d'accès au serveur).
- Une **exposition directe sur Internet** : le produit n'est pas conçu pour cela. Si vous le faites, vous
  ajoutez vous-même la surface.

## Durcissement pour un déploiement réel

1. **Ne pas passer `--demo`.** Créer les comptes via l'administration, avec des mots de passe d'au moins
   10 caractères (contrainte appliquée côté serveur).
2. **Restreindre la portée réseau.** Le serveur du service n'a rien à faire sur un VLAN accessible depuis
   le poste d'un visiteur. Pare-feu, ou proxy en amont.
3. **TLS avec un CA interne**, pas le certificat auto-signé par défaut, dès que des postes clients autres
   que le mur TV se connectent (`ca generate`, `ca trust-script`).
4. **Rediffuser l'ancre seulement quand la CA change vraiment.** L'ancre est une donnée dérivée,
   réconciliée à chaque démarrage par **identité** — nom + clé publique (`tls/ca.fp`) — et non par les
   octets du certificat, qui diffèrent à chaque auto-signature parce qu'ECDSA tire un nonce aléatoire.
   Identité inchangée : le fichier n'est **pas touché**, ses octets et son empreinte SHA-1 restent
   fixes pour la vie de la CA. Une ancre vérifiée une fois le reste, et une empreinte notée par un
   administrateur garde sa valeur. Identité déplacée (renommage, rotation de clé) : `ca.pem` est
   remplacé, un `warn` est tracé, et les postes qui gardent l'ancienne ancre tombent en
   `SEC_ERROR_UNKNOWN_ISSUER` — ou `SEC_ERROR_BAD_SIGNATURE` s'ils tiennent une CA du même nom venue
   d'une autre installation. Relancer alors `ca trust-script` et repousser le nouveau `ca.pem` sur
   tous les postes. Le script apparie par **empreinte** et retire toute CA interne du même nom qui
   n'est pas la bonne ; il ne suffit donc pas de « faire confiance une fois » et d'oublier.
   Vérification côté poste : `openssl verify -CAfile ca.pem <certificat servi>`.
5. **Sauvegardes chiffrées.** Une sauvegarde PostgreSQL contient des noms de patients, des chambres et
   des horaires de visite.
6. **Ne pas contourner le périmètre du jeu `users`** par un accès direct à la base.
7. **Conserver le journal d'audit.** `audit_log` garde acteur, action, entité et détail. Ne pas le purger
   sans archivage.
8. **Vérifier les droits d'export.** Ils sont désactivés par défaut : n'accorder `export_allowed` qu'aux
   comptes qui en ont un usage justifié.

## Versions supportées

| Version | Support |
|---|---|
| `0.1.x` | Corrections de sécurité |
| `< 0.1` | Non supporté |

Le produit est distribué en binaire unique copié sur le serveur du service. Un correctif de sécurité
n'atteint un site que si l'exploitant le copie : prévoyez le canal de mise à jour dans votre exploitation
(`update check` / `update apply`).
