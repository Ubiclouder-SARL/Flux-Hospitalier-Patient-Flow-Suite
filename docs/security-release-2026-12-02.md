# Flux Hospitalier — Security Release (2026-12-02)

Enregistrement de la revue de sécurité et des contrôles en place après correction.
**Commit de référence :** `0334659`. **Suite :** 199 tests verts (103 core + 83 serveur + 13
intégration live), zéro avertissement.

Politique de signalement et durcissement d'exploitation : [SECURITY.md](../SECURITY.md).

> **Addendum TLS (2026-12-05).** Le finding **T1** et ses correctifs sont postérieurs à la revue
> initiale : ils ont été découvertes en vérifiant le build reconstruit dans le navigateur, pas dans la
> liste de contrôle d'origine.

## 1. Findings et contrôles en place

| ID | Constat | Contrôle en place |
|---|---|---|
| **H1** | Les erreurs internes et base de données sortaient telles quelles vers le client | Le client reçoit un code générique et un identifiant technique ; le détail part dans les journaux serveur |
| **H2** | Aucun en-tête de sécurité ni CSP sur les réponses | CSP stricte **sans `'unsafe-inline'`** par défaut, HSTS `max-age=31536000; includeSubDomains`, `X-Frame-Options: DENY`, `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`, `Permissions-Policy` verrouillée. Le GTM (`gtm_id`) est le seul élargissement, et uniquement de `script-src`/`img-src`/`connect-src`/`frame-src` |
| **M1** | Injection de formules dans les exports CSV | Cellules commençant par `=`, `+`, `-`, `@`, tabulation ou CR neutralisées à l'écriture |
| **M2** | Oracles de connexion (existence de compte, temps de réponse) et absence de limitation par IP | Message identique pour compte inconnu et mot de passe erroné ; vérification contre un hash factice pour un temps homogène ; compte verrouillé → `401` générique ; limitation **par adresse IP** (30 échecs / 5 min par défaut) → `429` |
| **M3-A** | Jeton de session dans l'URL WebSocket (`/ws?token=<12h>`) | Jeton de poignée de main **à usage unique**, valable 30 s ; `?token=` refusé |
| **M3-A′** | Un jeton de session absent ou forgé répondait `404`, ce qui empêchait l'UI d'effacer sa session | `401` uniforme |
| **M3-B** | Le jeton de session était lisible par script (`localStorage`) | Cookie **`HttpOnly`** `pm_session` comme transport de l'UI ; seul le jeton CSRF dérivé reste en stockage local ; cookie `SameSite=Strict`, `Path=/`, `Secure` quand du TLS est réellement servi ; `X-CSRF-Token` exigé sur toute écriture authentifiée par cookie. `Authorization: Bearer` reste accepté pour les clients non-UI et est préféré au cookie si les deux sont présents |
| **M4** | L'export était une conséquence du fait d'avoir une session, pas un droit accordé | Droit **explicite** `export_allowed`, **désactivé par défaut** ; les administrateurs l'ont implicitement (la route de grant refuse de l'écrire sur un admin, `400`) ; périmètre d'unités appliqué à chaque jeu de données ; le contrôle du droit intervient **avant** la résolution du nom de jeu de données → `403` uniforme, sans énumération des jeux |
| **M4 sibling** | L'écran `GET /api/patients` ignorait l'appelant et livrait toute la table d'identité, sans audit | `GET /api/patients` filtré par `visible_units` (un patient est présent s'il a un séjour, tout statut confondu, dans une unité visible) ; la recherche hors périmètre passe par `GET /api/patients/search`, qui **exige un terme** (`400` si vide ou espaces), est plafonnée, et est **auditée** (`patient.search`, terme + nombre de résultats) ; `GET /api/patients/{id}` reste volontairement non filtré (identifiants UUIDv7 non énumérables, et l'admission doit ouvrir le patient qu'elle vient de trouver) |
| **T1** | L'ancre distribuée ne vérifiait pas son propre serveur. `ca.pem` gardait le sujet de la version du code qui l'avait créé, alors que chaque feuille était signée par la CA **ré-auto-signée en mémoire** avec le sujet courant. Même clé publique, DN différent : la chaîne ne se construit pas. `ca show` et `ca trust-script` distribuaient donc une ancre inutilisable — `openssl verify` en `error 20`. Côté navigateur : `SEC_ERROR_UNKNOWN_ISSUER` avec l'ancienne ancre, et `SEC_ERROR_BAD_SIGNATURE` quand le poste tient une CA du **même nom** venue d'une autre installation (le nom correspond, la clé non). S'y ajoutaient : `127.0.0.1` et `::1` absents du SAN (échec de validation du nom même avec une ancre correcte), et une chaîne TLS réduite à la feuille. Second défaut, découvert en vérifiant le correctif : `ca.pem` étant ré-auto-signé **à chaque démarrage**, son empreinte SHA-1 changeait à chaque boot — toute empreinte communiquée à un administrateur était fausse dès le redémarrage suivant | `ca.pem` est une **donnée dérivée, jamais une entrée** : réconcilié à chaque démarrage avec ce que le binaire signe réellement, par **identité** (`tls/ca.fp` = nom + clé publique), et non par les octets du certificat — celles-ci diffèrent à chaque auto-signature parce qu'ECDSA tire un nonce aléatoire, donc la reproductibilité des octets est hors de portée et n'est pas le bon critère. Identité inchangée → le fichier n'est **pas touché** : ses octets et son empreinte SHA-1 restent fixes pour la vie de la CA. Identité déplacée (renommage, rotation de clé) → remplacement + `warn` explicite + rediffusion obligatoire. La validation de chaîne apparie sujet + clé publique, jamais la signature propre de l'ancre : la poignée en mémoire et l'ancre du disque coopèrent. `cert_file_carries_key` vérifie en plus que le `ca.pem` sur disque porte bien la clé (SPKI embarquée), ce qui attrape une ancre remplacée hors bande pendant que le sidecar la dit à jour. Fenêtre de validité ancrée à la date de création de la clé : `not_after` ne se déplace plus à chaque boot. Une feuille en cache n'est réutilisée que si `tls/server.ca` porte l'empreinte de la CA réellement en main, sinon elle est réémise. `default_subjects` inclut toujours `localhost`, `127.0.0.1` et `::1`. La chaîne présentée contient **feuille + CA** |

**Audité sans finding :** injection SQL (requêtes statiques paramétrées), XSS côté front (aucun point
d'entrée `innerHTML` / `dangerouslySetInnerHTML` / `eval`), authentification (Argon2id, sessions stockées
sous forme de SHA-256 du jeton), autorisation objet sur les photos, import (admin, dry-run,
tout-ou-rien), gating admin par handler, validation de l'identifiant GTM à la frontière, messages
WebSocket sans donnée patient.

## 2. Checklist transport et configuration (après correction)

| Contrôle | Avant | Après |
|---|---|---|
| TLS — ancre distribuée | ❌ `ca.pem` ≠ la CA qui signe (`openssl verify` → `error 20`) | ✅ ancre réécrite à chaque démarrage, `openssl verify -CAfile ca.pem` → `OK` |
| TLS — chaîne présentée | ❌ feuille seule | ✅ feuille + CA |
| TLS — boucle locale | ❌ `localhost` seul (`https://127.0.0.1` impossible) | ✅ `localhost`, `127.0.0.1`, `::1` + les noms fournis |
| TLS — CA et clé de CA | actif | inchangé (la clé n'est jamais pivotée par le correctif, seul le certificat qui la décrit est régénéré) |
| HSTS | ❌ | ✅ `max-age=31536000; includeSubDomains` |
| CSP | ❌ | ✅ stricte, sans `'unsafe-inline'` par défaut |
| X-Frame-Options | ❌ | ✅ `DENY` |
| X-Content-Type-Options | ❌ | ✅ `nosniff` |
| Referrer-Policy | ❌ | ✅ `no-referrer` |
| Permissions-Policy | ❌ | ✅ verrouillée |
| Verbosité des erreurs | ❌ fuites `sqlx::Error` | ✅ générique au client, détail dans les journaux |
| Garde-fou formules CSV | ❌ | ✅ neutralisé à l'export |
| Oracle d'existence / timing à la connexion | ❌ | ✅ fermé |
| Limitation de connexion par IP | ❌ | ✅ 30 échecs / 5 min par défaut, `429` au déclenchement |
| CORS | ⚠️ origines/méthodes/en-têtes `Any` | inchangé (pas d'`allow_credentials`, auth Bearer — backlog §3) |
| Jeton de session dans l'URL WS | ❌ | ✅ jeton à usage unique 30 s |
| Stockage du jeton de session | ❌ `localStorage` lisible par script | ✅ cookie `HttpOnly` |
| Protection CSRF | n/a | ✅ jeton dérivé + `X-CSRF-Token` sur les écritures par cookie ; Bearer exempté |
| Export en vrac | ❌ toute session valide tirait n'importe quel jeu | ✅ droit explicite **et** périmètre d'unités, côté serveur |
| Portée du jeu `patients` | ❌ toute la table | ✅ portée par séjour dans une unité visible |
| Écran patients (`GET /api/patients`) | ❌ toute la table, sans audit | ✅ filtré par unités visibles ; hors périmètre via `/search` auditée |
| Énumération des jeux d'export | ❌ l'ordre `400`/`403` révélait les noms | ✅ droit vérifié avant résolution → `403` uniforme |
| Code de statut jeton invalide | ❌ `404` | ✅ `401` uniforme |
| Verrouillage admin | ✅ `Role::Admin` | inchangé (vérifié) |
| Journal d'audit | ✅ | inchangé |

## 3. Points restants

**À programmer :** la transition conserve `Authorization: Bearer` à côté du cookie, volontairement, pour
ne pas casser les clients non-UI ni les jetons déjà émis. Bearer n'est pas un risque CSRF et est préféré
au cookie, mais c'est une seconde surface de credential, et la réponse de connexion renvoie encore le
jeton brut. Une fois confirmé qu'aucun client non-UI n'en dépend, retirer Bearer de l'extracteur et
cesser de renvoyer `token` depuis `/api/auth/login` supprime la dernière façon d'obtenir une copie
lisible par script du credential de session.

**Décision en attente :** aucune.

**Backlog de durcissement (LOW) :**

- CORS `Any` → origine de développement connue, derrière un flag de dev (le build livré est same-origin
  et ne l'utilise jamais).
- Une **modification** de rôle ou de périmètre d'un utilisateur devrait invalider ses sessions existantes.
- Politique de mot de passe à la création : longueur ≥ 10 seulement ; envisager des contrôles de type NIST.
- MFA ou re-authentification pour les opérations admin sensibles (création de compte, changement de rôle,
  import, écriture de règles).
- L'URL de base par défaut contient un credential de développement (`postgres://pm:pm-dev@…`) : s'assurer
  que tout déploiement la surcharge ; envisager des rôles distincts migration / runtime sur une installation
  durcie.
- Chaîne d'approvisionnement : ajouter une étape `cargo audit` / `cargo deny` en CI.
