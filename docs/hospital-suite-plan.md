# Plan — Suite opérationnelle hospitalière non-médicale

**Statut :** Phase A (Lits / présentation) **terminée**. Phase B (framework plateforme) **implémentée, construite et vérifiée** — voir §8. Phases C1–C7 non commencées.
**Objectif :** passer d'un outil de gestion de lits à une **suite multi-modules** construite sur une plateforme partagée.
**Frontière :** strictement **non-médicale** — aucun diagnostic, soin ni constante. Le flux, la logistique et les prestations uniquement. La spécialité reste le seul champ « soin-adjacent ».

---

## 0. Carte des modules

| # | Module | Rôle | Type |
|---|---|---|---|
| 1 | **Lits** | Cockpit flux (existant) + présentation (icônes, nombres, mur, vues, situations, accompagnant) | Module |
| 2 | **Repas** | Commandes, régimes, production cuisine, livraison | Module |
| 3 | **Transports** | Demandes, modes, équipages, véhicules | Module |
| 4 | **Services** | Catalogue prestations + réservations + tournées | Module |
| 5 | **Hygiène / Nettoyage** | Tournées, rotation de chambre validée par inspection | Module |
| 6 | **Matériel & Maintenance** | Registre des actifs **+** ordres de travail, préventif, inspections *(fusion Équipements + Maintenance)* | Module |
| 7 | **Visites & accompagnants** | Enregistrement visiteurs, badges, salle d'attente, accompagnant | Module |
| — | **Capacité / Prévision** | Prévision d'occupation, plan blanc, équilibrage inter-unités | **Vue/couche sur Lits** (pas un module) |

**Plan de détail déjà écrit pour le module 1 :** `board-icons-wall-views-situations.md` (phase immédiate).

---

## 1. La plateforme — à construire une seule fois

Le vrai produit avec 7 modules, c'est le socle commun. Chaque module = tables + écrans + événements + tableau mural + vues, **branchés sur la même spine**.

### 1.1 Spine partagée (déjà en place)
```
Hôpital → Bâtiment → Pôle → Unité → Chambre → Lit
Patient → Séjour (Stay) → [Lit]
Utilisateurs / Rôles · i18n FR/EN/DE · WebSocket live · Vues enregistrées · Mode mur/TV
```
Chaque enregistrement de module porte une FK vers `stay` / `bed` / `unit`.

### 1.2 Framework de module
Un module se déclare avec : `id`, libellé, entrées de navigation, permissions RBAC, topics d'événements, renderer de tableau mural, portée des vues.
- **Backend :** chaque module = un module Rust dans `pm-server` avec ses tables **nommées par préfixe** (`meal_*`, `transport_*`, `svc_*`, `hk_*`, `asset_*`, `visit_*`), toutes FK sur la spine.
- **Frontend :** chaque module = un groupe de routes sous le sélecteur ; réutilise les composants partagés (`Icon`, tuiles, renderer mural, barre de vues).
- **Sélecteur de modules** dans la barre latérale : `Lits · Repas · Transports · Services · Hygiène · Matériel · Visites`.

### 1.3 Événements live (nommés par module)
`bed.changed` (existant) · `meal.order.changed` / `meal.delivery.changed` · `transport.request.changed` · `service.booking.changed` · `housekeeping.turnover.changed` · `asset.workorder.changed` · `visit.changed`.
Chaque tableau mural s'abonne à ses topics (réutilise `useLive`).

### 1.4 Trois patrons transverses — à concevoir UNE fois
| Patron | Description | Réutilisé par |
|---|---|---|
| **Verrou d'indisponibilité** | La disponibilité d'un lit/room = « libre » **ET** aucun verrou actif. Réutilise `bed_blocks` (kind = cleaning / maintenance / out_of_service / buffer). | Hygiène, Maintenance, Lits |
| **Tournée** | Un intervenant parcourt une zone : qui, quelle zone, quand, arrêts (chambres/patients), statut par arrêt. | Services (coiffeur), Hygiène, Repas (livraison), Maintenance (technicien) |
| **Accompagnant** | Occupant non-patient : relation (parent/mère) + sexe + nuitée. | Repas (repas accompagnant), Transports (voyage), Visites, Services |

### 1.5 Déploiement
Un seul binaire, dossier portable (réutilise `scripts/package.ps1`, TLS interne, Postgres embarqué). Les modules ne changent rien au modèle de déploiement.

---

## 2. Les modules

### 2.1 Lits *(existant)* — phase présentation
Icônes (SVG sprite) + nombres (âge en numeral couleur-tranche, sexe, ratio d'occupation de chambre), mode mur/TV sombre, vues enregistrées (URL + localStorage), drapeaux de situation (`comportement_sensitive`, `fin_de_vie`, `vip`, `secured`, `guarded`), accompagnant.
→ **Détail complet dans `board-icons-wall-views-situations.md`.**

### 2.2 Repas
- **Catalogue :** Menus, **Régimes** (sans sel, sans sucre, mixé, halal, végétarien, allergies…) — catégorie cuisine, **pas** un motif médical.
- **Commande** par patient × repas (petit-déj / déjeuner / dîner) × jour.
- **Production cuisine :** compteurs par unité × régime × repas.
- **Livraison :** préparé / livré / refusé.
- **Repas accompagnant** (patron Accompagnant).
- **Ne pas servir / jeûne** : drapeau **advisory**.
- **Tableau mural :** production cuisine par unité/repas. **Rôle :** `catering`.

### 2.3 Transports
- **Demande :** origine, destination, créneau, priorité.
- **Mode :** porteur interne · VSL · ambulance · taxi conventionné · véhicule perso.
- **Équipage + véhicule**, statut (demandé / assigné / en cours / terminé).
- **Accompagnant** peut voyager (patron).
- **Liens Lits :** sortie → transport ; transfert → libère un lit.
- **Tableau mural :** file de transport par statut/priorité. **Rôles :** `transport`, `crew`.

### 2.4 Services
- **Catalogue** (prestations au patient) :
  - *Confort & chambre* : coiffure · pédicure/manucure/esthétique · blanchisserie linge personnel · repassage · upgrade chambre · Wi-Fi/téléphone.
  - *Accompagnement humain* : aumônerie (toutes confessions) · accompagnement fin de vie (bénévoles) · assistante sociale · médiation/droits des patients · soutien · bénévoles de visite.
  - *Communication & administratif* : interprétariat · accueil/information · courrier & colis · coffre-fort objets de valeur · aide aux démarches.
  - *Enfants & animation* : école à l'hôpital · animation/ludothèque · accompagnement enfant malade.
  - *Hygiène & bien-être* : aide à la toilette / douche assistée · massage/relaxation · zoothérapie (visites d'animaux) · ateliers créatifs · perruquier / prothésie capillaire (prestataire) · cirage.
  - *Presse & boutique* : journaux/magazines · boutique (fleurs, cadeaux) · distributeurs automatiques · cafétéria/restaurant visiteurs.
  - *Accueil & pratique* : kit d'accueil / trousse de toilette · consigne à bagages · parking visiteurs · infos locales / plans · point de recharge.
  - *Numérique* : Wi-Fi invité · tablette de divertissement · accès streaming · appli d'accompagnement · bibliothèque / prêt de livres · jeux/console.
  - *Sortie & après* : services funéraires.
- **Prestataires :** **interne + externe** (fournisseurs qui viennent en tournée).
- **Réservation** par patient/chambre (date/heure, récurrence) + **Tournée** (patron).
- **Tableau mural :** réservations du jour / tournées prestataires. **Rôle :** `service_provider`.

#### 2.4.1 Location / Prêt *(sous-catégorie dédiée)*
- **Actifs louables (non-cliniques) :** télévision · mini-frigo · micro-ondes · bouilloire · téléphone/tablette · **lit accompagnant (BZ)** · fauteuil relax/convertible · table de sur-lit · fauteuil roulant · déambulateur · siège de douche · barres de lit · couvertures/oreillers supplémentaires · ventilateur · sèche-cheveux · fer à repasser.
- **Cycle de location :** pool → **prêté** → **à rendre** → rendu / **en retard**. L'actif porte un statut dans le registre Matériel : *disponible / prêté / à rendre / en réparation*.
- **Liens (composition des patrons existants) :**
  - **Matériel** — le pool louable est un sous-ensemble du registre des actifs.
  - **Tournée** — livraison en chambre + récupération.
  - **Lits** — la sortie déclenche un rappel « rendre l'article avant le départ ».
  - **Accompagnant** — le lit accompagnant (BZ) est lié au patron Accompagnant.
- **Gestion des frais (full fee management) :**
  - **Tarifs** par article (par jour / semaine / forfait).
  - **Caution / dépôt** à la mise à disposition.
  - **Accumul** des frais sur la durée du séjour.
  - **Remboursement** de la caution au retour de l'article.
  - **Export vers la facturation/finance de l'hôpital** (main courante des locations) — on **n'exporte que** les frais de location ; on ne construit **pas** le cycle de facturation clinique (DRG).
- **Tableau mural :** locations en cours / à rendre / en retard. **Rôles :** `service_provider` (+ `finance` pour l'export).

### 2.5 Hygiène / Nettoyage
- **Tournées** de nettoyage par équipe/unité (patron Tournée).
- **Rotation de chambre :** sale → en nettoyage → désinfecté → **libéré** (le lit ne devient libre qu'à l'**inspection**, pas au timer).
- **Nettoyage lourd / terminal.**
- **Checklist d'inspection** + signature.
- **Verrou :** écrit `bed_block(kind=cleaning)` → lit non libre ; libération → lit libre (patron Verrou).
- **Tableau mural :** tableau hygiène par unité/statut. **Rôle :** `housekeeping`.

### 2.6 Matériel & Maintenance *(fusion Équipements + Maintenance)*
- **Registre des actifs :** `asset` (type, libellé, localisation bâtiment/unité/chambre/lit, état : en service / hors service / en réparation / retiré).
- **Ordres de travail (OT) :** `work_order` (cible = actif **ou** emplacement/système du bâtiment, type préventif|correctif, priorité, signalé par, affecté à, statut, dates, notes).
- **Plans préventifs :** `maintenance_plan` récurrent → génère des OT.
- **Inspections de conformité :** `inspection` périodique (électricité, incendie, CVC/légionelle, ascenseurs) avec échéances.
- **Équipes internes + prestataires.**
- **Verrou :** OT sur chambre/lit → `bed_block(kind=maintenance)` → `out_of_service` ; clôture → libération (patron Verrou).
- **Tableau mural :** OT ouverts par priorité/unité, en retard, en cours. **Rôle :** `technician`.
- **Frontière :** bâtiment + matériel de support (lits, mobilier, portes, CVC, plomberie, électricité, fauteuils, chariots). **PAS** la maintenance biomédicale des dispositifs cliniques (moniteurs, respirateurs, pompes).

### 2.7 Visites & accompagnants
- **Visiteur :** enregistrement, badge, patient visité, créneau.
- **Horaires de visite** par unité · **salle d'attente**.
- **Accompagnant** (patron) : l'occupant non-patient (relation, sexe, nuitée) partagé avec Repas/Transports/Services.
- **Tableau mural :** salle d'attente / visites du jour (**respect de la vie privée** — pas de noms sensibles côté public). **Rôle :** `reception`.

### 2.8 Capacité / Prévision *(vue sur Lits)*
- Prévision d'occupation, **plan blanc / surge**, équilibrage inter-unités, projection admissions vs sorties.
- **Vue/couche** sur les données Lits + Planning — **pas** de module séparé.

---

## 3. Rôles & RBAC (trans-module)

| Portée | Rôles |
|---|---|
| Base (existant) | `admin` · `bed_manager` · `unit_coordinator` (scopé unité) · `viewer` |
| Par module | `catering` (Repas) · `transport` + `crew` (Transports) · `service_provider` (Services) · `housekeeping` (Hygiène) · `technician` (Matériel & Maintenance) · `reception` (Visites) · `finance` (frais/cautions de location + export) |
| Scoping | Comme `unit_coordinator` : scoping par unité pour les rôles opérationnels ; global pour l'admin. |

---

## 4. Frontière non-médicale (rappel explicite)

**Dans le périmètre :** lits, flux, repas (régimes = catégorie cuisine), transport (logistique), prestations, **location/prêt + gestion des frais de location (tarifs, caution, accumul, export finance)**, propreté, matériel/bâtiment, visiteurs.
**Hors périmètre (jamais) :** dossier patient médical, pharmacie, imagerie/examens, **cycle de facturation clinique / codage DRG** (l'export des frais de location se fait *vers* la facturation de l'hôpital — on ne la construit pas), RH/paie, stérilisation/CSSD, maintenance biomédicale.

---

## 5. Ordre de déploiement

| Phase | Contenu | Pourquoi |
|---|---|---|
| **A** | **Finir Lits** (présentation : icônes, nombres, mur, vues, situations, accompagnant) | Choix utilisateur ; valeur immédiate ; front-end seul |
| **B** | **Framework plateforme** : sélecteur de modules, RBAC étendu, événements nommés, extraction des patrons (Verrou, Tournée, Accompagnant) | Enabler de tous les modules suivants |
| **C1** | **Hygiène / Nettoyage** | Ferme la boucle du lit ; réutilise `bed_blocks` + Tournée |
| **C2** | **Repas** | Quotidien, fort lien accompagnant |
| **C3** | **Transports** | Fort lien sorties/transferts |
| **C4** | **Services** | Catalogue + réservations + tournées |
| **C5** | **Matériel & Maintenance** | Registre + OT + inspections |
| **C6** | **Visites & accompagnants** | Consolide le fil accompagnant |
| **C7** | **Capacité / Prévision** | Vue sur Lits, en dernier |

---

## 6. Structure de code visée

**Plateforme :** `pm-server` (framework module, RBAC, événements), `apps/ui` (sélecteur, composants partagés : `Icon`, renderer mural, barre de vues).
**Par module :** tables préfixées + handlers REST + pub d'événements + groupe de routes + renderer mural.
**Réutilisé tel quel :** `useLive`, `scripts/kiosk.ps1`, `apps/desktop` (Tauri), packaging portable.

---

## 7. Critères d'acceptation (suite)

- **Plateforme :** on ajoute un module via sa déclaration (nav + RBAC + events + mur + vues) sans retoucher le socle ; les 3 patrons sont implémentés une fois et consommés par plusieurs modules.
- **Verrou :** un lit n'est « libre » que si ni Hygiène ni Maintenance n'y posent de verrou actif ; la libération est live.
- **Tournée :** coiffeur, nettoyage, livraison repas, technicien utilisent la même logique de tournée par zone.
- **Accompagnant :** une seule entité accompagnant alimente repas / transport / visites / services.
- **Location/Prêt :** un article louable suit pool → prêté → à rendre → rendu/en retard ; la sortie rappelle la restitution ; tarifs + caution s'accumulent et s'exportent vers la finance (sans facturation clinique).
- **Mur/TV :** chaque module a son tableau sombre, live, auto-rotatif, ouvrable en kiosque.
- **RBAC :** chaque rôle ne voit que son module + la spine selon sa portée.
- **Frontière :** aucun champ clinique nulle part.
- **Déploiement :** toujours un seul dossier portable, quel que soit le nombre de modules activés.

---

## 8. Phase B — implémenté

### 8.1 Le registre (backend)
`crates/pm-server/src/modules.rs` — source de vérité unique.

```
ModuleDef { id, label_key, icon, default_path, wall_path,
            event_topics, min_role, grant_required, available, nav }
```

7 modules déclarés : `lits` (disponible) · `repas` · `transports` · `services` · `hygiene` · `materiel` · `visites` (déclarés, `available: false`).
Exposé tel quel dans `bootstrap.modules`, annoté par utilisateur : `accessible`, `granted_role`, `openable`.

**Capacité** n'est pas un module : ce sera une entrée de nav dans `lits`, comme prévu.

### 8.2 RBAC — deux axes (décision)
- **Axe linéaire** `users.role` (viewer < unit_coordinator < bed_manager < admin) : inchangé, garde l'autorité de dépassement des règles Lits et l'admin globale.
- **Axe non-linéaire** `user_module_access(user_id, module_id, role, unit_scope, granted_by)` — migration `20261108000001`.
  - `admin` → tout, sans ligne ;
  - `lits` → ouvert à tout rôle de base authentifié (`grant_required: false`) ;
  - tout autre module → grant explicite requis.
  - `unit_scope` vide = hôpital entier ; sinon restreint, comme `unit_coordinator`.
  - `module_id` et `role` en **texte libre** : ajouter un module ne doit pas exiger de migration.

Chargé dans `AuthUser.module_access` (`load_module_access`) → disponible dans chaque handler via `has_module` / `module_role` / `module_units` / `can_access_unit_in` / `modules::require`.

### 8.3 Événements nommés
`modules::topics` — familles déclarées comme **préfixes** (`bed.` `patient.` `request.` `meal.` `transport.` `service.` `housekeeping.` `asset.` `visit.` + `config.` transverse).
Un module ne publie que dans ses familles ; un consommateur s'abonne par préfixe et récupère les topics futurs sans être modifié. `cockpit.changed` → `bed.changed` (publié) / `patient.changed`.

### 8.4 Les trois patrons
`crates/pm-server/src/patterns.rs`
- **Verrou** — existait déjà (`bed_blocks` + `pm_core::availability::conflicts_for`, le seul endroit où « lit libre » est décidé). Nommé et documenté ici.
- **Tournée** — `rounds` + `round_stops` (migration `20261108000002`) : une personne, une zone (jsonb), des arrêts ordonnés, un statut par arrêt (`pending/in_progress/done/skipped`).
- **Accompagnant** — `Companion::normalise` extrait de `stays.rs` ; `present()` / `needs_a_bed()`. Règle : un drapeau `overnight` non nommé compte comme **présent** (planifier pour personne et trouver quelqu'un à 21h est le pire échec).

### 8.5 Frontend
- `apps/ui/src/modules/index.ts` — moitié frontend du registre : `MODULE_PAGES` / `MODULE_WALLS` (id → composant) + `homePath` / `moduleForPath` / `visibleNav` / `topicBelongsTo` / `liveMatcher`.
- `apps/ui/src/modules/lits.tsx` — le groupe de routes `/lits/*` (une page = un module).
- `apps/ui/src/App.tsx` — `Shell` = sélecteur de modules + nav du module actif + `WallHost` générique (`#/wall`, `#/wall/<module>`). Ne nomme jamais un module.
- `apps/ui/src/components/ModuleNotice.tsx` — 4 motifs distincts : inconnu / non construit / accès refusé / pas d'écran.
- `apps/ui/src/roles.ts` — le ladder, une seule copie.
- Routes legacy `/cockpit`… `/admin` → redirigées (marque-pages, kiosque).
- Icônes ajoutées : `bed meal transport service hygiene asset visit door door-open search cog`.

### 8.6 Vérifié
- `cargo test --workspace` : **113 tests verts** (80 pm-core + 33 pm-server, dont 15 nouveaux : registre 8 · RBAC 2 axes 2 · patrons 5).
- Live contre `pm-smoke` : `bootstrap.modules` complet ; les 4 comptes testés retournent exactement le bon croisement des deux axes — notamment `lit-manager` (bed_manager) **ne reçoit pas** la cuisine, et `cleaning` (viewer) atteint `hygiene` scopé sur Pédiatrie + Gériatrie seulement.
- Rendu du shell vérifié par SSR Node (harness temporaire) sur 8 routes : rail avec états `live`/`bientôt`/`verrouillé`, notices, mur sombre, nav filtrée par rôle.

### 8.7 Ce qui reste pour C1
Un module C arrive en 3 gestes, sans toucher au socle : la déclaration dans `modules.rs` (`available: true` + `nav`), le composant dans `MODULE_PAGES`/`MODULE_WALLS`, et ses handlers qui appellent `modules::require(&user, "hygiene")` + `can_access_unit_in`.

---

## 9. Phase C — implémenté (backend validé en live)

### 9.1 En place
- Migration `20261109000001_phase_c_modules.sql` **appliquée** : tables pour les six modules, plus `assets` (un par lit), `meal_menus`, `visiting_hours`, `vehicles`, `service_items`, `hk_*`, `work_orders`, `maintenance_plans`.
- Les six modules déclarés `available: true` avec leur `nav`, routés sous `/api/<id>`. `min_role` = `Viewer` partout : **c'est la grant qui est le vrai portillon**, pas l'échelle.
- Tournée partagée en HTTP (`api/rounds.rs`) : chaque module pose ses stops dans `rounds`/`round_stops` avec `module_id` ; le statut d'une tournée est **dérivé** de ses stops, jamais stocké.
- Verrou : `patterns::store::lay_verrou` / `lift_verrou` / `lift_verrous_of_kind`. Un module pose un `bed_blocks` ; `beds.is_active` n'est **pas** l'interrupteur de maintenance. Une disponibilité n'est jamais stockée deux fois.
- Accompagnant : jamais redemandé. `Companion.present()` traite un flag `overnight` sans nom comme une présence ; sièges de transport et repas d'accompagnant sont **dérivés** du séjour.

### 9.2 Ordre d'arrivée
C1 Hygiène → C2 Matériel → C3 Repas → C4 Transports → C5 Services (+ locations) → C6 Visites. Chacun posé vert avant le suivant.

### 9.3 Décisions prises en construisant
- **Un asset par lit** (choix explicite) : `assets.bed_id`, localisation résolue *à travers* le lit et jamais recopiée. Le schéma garde la place d'un futur découpage cadre / matelas / barrières (`kind` texte libre + index unique partiel).
- **Lit ≠ objet** : `beds` = architecture (ce que les références et blocages visent) ; `assets` = la chose physique. Jamais fusionnés.
- **Location sans argent** : le cycle prêt/retour seulement. Pas de tarif, caution, créance ni export.
- **Inspections = case + qui + quand**, pas de signature dessinée.
- **Visites rattachées au patient**, pas au lit — le patient peut changer de lit pendant la visite.
- **Une unité sans horaires configurés est fermée**, pas ouverte : le silence permissif est la réponse qui blesse quelqu'un.
- **Les horaires sont locaux à l'hôpital, pas UTC** : `visites::hospital_tz()` lit `hospitals.timezone` (repli `chrono_tz::UTC`) et `is_open` compare l'heure murale du service. « Ouvert jusqu'à 19h à Paris » ne devient pas « fermé à 18h ».
- Les objets loués sont un **sous-ensemble** du registre d'assets (flag `rentable`), pas un second registre.

### 9.4 Vérifié en live — 48 checks, deux passes consécutives
- **RBAC** : `catering` → **403** sur `/api/hygiene/board`, **200** sur `/api/repas/menus`. `bootstrap` rapporte le bon croisement `accessible` / `openable` / `granted_role` par module.
- **C1** : la checklist standard a 6 items ; créer un turnover **pose** le Verrou `cleaning` (0 → 1) ; `cleaned` refusé (409) tant qu'un item requis n'est pas coché ; le lit reste bloqué en attente d'inspection ; `inspect passed` **lève** le Verrou (→ 0).
- **C2** : le registre liste les assets-lits ; un work order **pose** le Verrou `maintenance` sur son lit ; la fermeture (`done`) le lève.
- **C3** : commande créée, repas d'accompagnant **dérivé** du séjour ; le second POST sur le même créneau met à jour **la même ligne** (même id, une seule ligne) et porte la nouvelle option jusqu'à la file cuisine.
- **C4** : 1 siège accompagnant dérivé, 0 pour un patient seul ; assignation dans l'ambulance de 3 places jusqu'à saturation, la 4ᵉ passagère **refusée** (409) ; le tableau dispatcher renvoie voies + flotte.
- **C5** : le pool rend libre/sorti/hors-service par kind ; un frigo déjà prêté ne peut être reprêté (409) ; le compte `free` baisse pendant la sortie et se reconstitue au retour ; `pending-discharge` sort l'objet en cours contre un séjour vivant.
- **C6** : 56 lignes d'horaires (8 unités × 7 jours) ; arrivée autorisée dans la fenêtre **locale** avec badge ; fenêtre fermée → **409**, et `override_hours` laisse passer la réception ; le tableau hall rend les présents et les unités ouvertes.
- `cargo test --workspace` : **114 verts** (80 pm-core + 34 pm-server), zéro warning.

### 9.5 Ce que la validation live a attrapé
Toutes les requêtes sont des chaînes (`sqlx::query` / `query_as`), pas de `query!` → **aucune vérification de colonnes à la compilation**. Le test live est le seul vrai filtre.
- **Ordre de jointures interdit** : `units u` référençait `br` déclaré plus bas → `missing FROM-clause entry for table "br"`. En Postgres, un `ON` ne peut parler qu'aux tables déjà déclarées dans le `FROM`.
- **Tuples mal typés au décodage** : `b.label` (TEXT) contre `Option<Uuid>` ; `note` nullable contre `String`.
- **`FromRow` sans alias** : `fu.name` ne fournit pas `from_unit`, `s.label` ne fournit pas `item_label`, `v.label` pas `vehicle_label`.
- **L'upsert qui 404 sur son propre succès** : `ON CONFLICT DO UPDATE` conserve l'id de la ligne déjà présente, mais le handler rechargeait l'id qu'il avait lui-même généré → deuxième commande du même créneau = `RowNotFound`. Corrigé par `RETURNING id`.
- `cleaned` acceptait une checklist incomplète → désormais refusé.
- **`--target x86_64-unknown-linux-gnu` change le chemin de sortie** (`/target/<triple>/debug/…`). Lancer l'ancien binaire de `/target/debug/` a fait passer ça pour un bug du macro `migrate!`.

### 9.6 Corrections de forme ajoutées au passage
- **404 JSON pour les routes `/api/*` inconnues.** Avant : un chemin API raté retournait le shell SPA en 200, et le client échouait à parser du HTML bien loin de la vraie faute de frappe.
- `checklist` retourne un struct nommé `ChecklistItem` (`code`/`label`/`required`/`sort_order`) plutôt que le tuple brut de la requête.
- L'impression des comptes démo est **dérivée des constantes seedées** (`seed::demo_accounts()` / `DemoAccount`) : l'ancienne liste codée en dur continuait silencieusement d'annoncer « quatre » comptes après l'ajout des métiers — soit précisément ceux qui démontrent l'axe des grants.

### 9.7 Ce qui reste
Le **frontend** des six modules : `modules/<id>.tsx` (pages + murs), enregistrement dans `MODULE_PAGES`/`MODULE_WALLS`, méthodes dans `api.ts`, types dans `types.ts`, clés i18n ×3 locales.

---

## 10. Phase C — frontend, module par module

Choix : **les six, un à la fois**. Chaque module est posé vert avant que le suivant ne commence, plutôt que six écrans à moitié dessinés.

### 10.1 Le geste complet (répétable, identique pour chaque module)
1. `types.ts` — les types de vue qui miroitent les structs Rust.
2. `api.ts` — le namespace `api.<module>.*` + le helper `qs()` partagé.
3. `pages/<code>/*.tsx` — les pages du bureau.
4. `pages/<code>/Board.tsx` — le mur sombre rotatif.
5. `modules/<id>.tsx` — le groupe de routes relatif.
6. `modules/index.ts` — `MODULE_PAGES` / `MODULE_WALLS`.
7. i18n ×3 (fr/en/de) — bloc du module + clés `nav.*`.
8. CSS — les classes du module.
9. `tsc -b --force` → `vite build` → rebuild rust-embed → vérifier au navigateur.

### 10.2 C1 Hygiène — posé vert
- **Pages** : `pages/hk/Rounds.tsx` (poste de travail de l'équipe : checklist en ligne, un bouton par transition, **le motif du refus affiché avant le clic** plutôt qu'après), `pages/hk/Status.tsx` (tableau par unité pour le bureau), `pages/hk/Board.tsx` (mur sombre rotatif — ce qui compte ici c'est *où est le retard*, donc les compteurs sont la typographie).
- **Le Verrou se voit à l'écran** : une unité dont la commande est `cleaned` mais pas encore `inspected` affiche « À inspecter » et le lit reste bloqué. C'est exactement le contrat du schéma — un lit que l'équipe a *appelé* propre est un lit que personne n'a signé.
- Vérifié au navigateur sur les trois locales : `Postes de ménage` / `Housekeeping jobs` / `Reinigungsaufträge`, zéro clé brute, pastilles d'état colorées, checklist dépliée avec `checked_by` et l'heure, nav `Ménage` / `Tableau ménage`, rail `Hygiène` actif.
- Icônes ajoutées : `chevron-down`, `chevron-right`, `check`. Deux clés plutôt qu'un glyphe pivoté : une stroke pivotée tombe sur des pixels fractionnaires et devient floue aux petites tailles, ce qui compte sur un mur.

### 10.3 Deux classes de bug que ni `tsc` ni `cargo check` ne voient
- **Liste qui ne casse qu'avec des lignes.** `SELECT r.label` sans `AS room_label` : `FromRow` laisse le champ à sa valeur par défaut, et **seulement si la requête ne renvoie rien** on ne voit rien. `smoke.mjs` créait ses lignes puis agissait dessus — il ne relisait jamais la liste. Corrigé par `readback.mjs` : **51 checks** qui lisent chaque endpoint GET de chaque module **avec des lignes présentes** et assertissent que chaque champ-libellé est une vraie chaîne non vide.
- **Bloc i18n inséré au mauvais niveau.** Insérer avant l'accolade fermante de `exits` a **niche** `hk` dans `exits`. C'est du JavaScript valide, donc `const en: typeof fr` compile sans broncher — le seul symptôme est l'UI qui affiche les clés brutes `hk.rounds.title`. La nav, elle, était bien placée, ce qui rend le symptôme encore plus trompeur. Réparé par comptage d'accolades, pas par recherche de texte.
- **Levée de doute** : `--force` sur `tsc -b` est nécessaire — sinon le `.tsbuildinfo` incrémental peut passer sans re-vérifier les fichiers touchés.

### 10.4 Vérification en cours
| Gate | Résultat |
|---|---|
| `cargo test --workspace` | **114 verts** (80 pm-core + 34 pm-server), zéro warning |
| `smoke.mjs` | **48/48** |
| `readback.mjs` | **51/51** |
| `tsc -b --force` | 0 erreur |
| C1 au navigateur | fr / en / de, desk + mur, zéro clé brute |

### 10.5 Ce qui reste
C2 Matériel → C3 Repas → C4 Transports → C5 Services → C6 Visites, avec le même geste. Clés `nav.*` encore absentes : `assetWorkorders`, `assetRegister`, `assetPlans`, `mealMenus`, `mealOrders`, `mealKitchen`, `serviceBookings`, `serviceCatalog`, `serviceRentals`, `transportQueue`, `transportSchedule`, `transportFleet`, `visitLobby`, `visitHours`.

### 10.6 C2 Matériel — posé vert
- **Pages** : `pages/asset/Workorders.tsx` (tri par priorité, retard en tête de bande ; la fermeture dit **quel lit est rendu** — `released_bed` de la réponse, pas juste un bouton qui disparaît), `pages/asset/Register.tsx` (registre : l'emplacement est résolu **à travers le lit**, donc déplacer un lit ne peut pas laisser le registre affirmer que le matelas est ailleurs), `pages/asset/Plans.tsx` (le `covers` est affiché **avant** le clic — quelqu'un qui va générer du travail pour 129 objets doit pouvoir voir que c'était 4), `pages/asset/Board.tsx` (mur par bandes de priorité, plans échus en bandeau).
- Pas d'endpoint mur dédié pour ce module : le board assemble les **deux mêmes listes** que le bureau. Un requête de moins qui peut contredire ce que l'opérateur regarde.
- Vérifié au navigateur : 2 ordres (bordure rouge = haute), registre 139 objets avec `Cardiologie · CAR100` résolu à travers le lit et la ligne à ordre ouvert surlignée, 3 plans avec `couvre 2 / 129 / 3`, mur avec totaux par priorité. Zéro clé brute.

### 10.7 Deux pièges de plus, relevés en construisant C2
- **L'apostrophe dans un template literal.** `\'` dans le gabarit Node produit `'` dans le fichier généré, ce qui **casse la chaîne** du fichier i18n. Il fallait `\\'`. Symptôme : une rafale d'erreurs `TS1005` sur les lignes d'après, parce que le parser a décroché plus tôt que l'erreur réelle.
- **`qs()` refusait les booléens.** `?rentable=false` doit atteindre le serveur pour vouloir dire quelque chose — signature élargie à `boolean` avec `String(v)`, plutôt que de jeter la valeur.
- L'helper d'insertion i18n a été réécrit pour **compter les accolades** et insérer **après** la fermeture de l'ancre. La première version insérait avant, ce qui nichait le bloc — le même piège silencieur qu'en 10.3.

### 10.8 C3 Repas — posé vert
- **Pages** : `pages/meal/Orders.tsx` (la **grille du service** : le roster est les séjours actifs, pas la table des commandes — la question à 07h00 est « qui n'ai-je pas encore nourri », et un écran bâti sur les commandes ne peut montrer que ceux qui y sont déjà ; la pose est un upsert, donc une ligne s'édite en place), `pages/meal/Kitchen.tsx` (compte agrégé côté serveur **plus** les lignes sous chaque unité, pour que celui qui vient de charger un chariot marque sa ligne sans quitter la page d'où vient le nombre), `pages/meal/Menus.tsx` (carte par unité/jour/repas, éditeur de choix code+libellé), `pages/meal/Board.tsx` (mur sombre, rotation **par repas** et non par unité — la cuisine travaille par repas, tout le fournil est en déjeuner en même temps).
- **Le plateau accompagnant était perdu.** Le schéma dit que `meal_orders.companion` est « un plateau de plus pour l'accompagnant », mais `kitchen()` comptait des **lignes** : 3 commandes dont 2 avec accompagnant donnaient **3** plateaux au lieu de 5. Une cuisine qui lit « 3 » en cuisine 3 et est en retard d'autant de parents qu'il y a d'enfants hospitalisés. Corrigé : `count(*) FILTER (… AND o.companion)` ajouté aux deux compteurs, donc `pending`, `prepared`, `trays` **et** la ventilation par option sont tous en plateaux. Vérifié de bout en bout depuis l'UI : « Fertig melden » sur une commande à accompagnant fait passer la répartition de « 5 à préparer · 0 prêt » à « 3 · 2 ».
- **L'heure de l'hôpital, pas celle du navigateur.** `hospitalClock(tz)` via `Intl.DateTimeFormat` en `en-CA` + `timeZone` : l'écran s'ouvre sur le prochain repas à commander selon l'horloge du service. Un hôpital qui traverse un changement d'heure donne ainsi la même réponse que l'horloge de la cuisine le dernier dimanche d'octobre.
- **`/api/stays` ignore son paramètre `status`** — le handler ne prend aucune query. Le « qui est là maintenant » est donc filtré côté écran, plutôt que simulé par un paramètre qui ne fait rien.
- **`companion` est dérivé, jamais redemandé** : `companionPresent()` miroite `Companion::present()` côté Rust — un flag `overnight` sans nom compte quand même.
- Vérifié au navigateur : fr / en / de, zéro clé brute ; 24 séjours actifs avec 4 pastilles accompagnant ; menu créé dont les options apparaissent dans le sélecteur ; « Menu de verification » affiche `ordered=1` et les compteurs à zéro sont estompés ; mur à 72px sur le chiffre des plateaux.
- **`common.select` manquait** — ajouté aux trois locales (le formulaire de menu l'appelait).

### 10.9 Les gates, après C3
| Gate | Résultat |
|---|---|
| `cargo test --workspace` | **114 verts** (80 pm-core + 34 pm-server), zéro warning |
| `smoke.mjs` | **48/48** |
| `readback.mjs` | **53/53** — dont deux checks neufs sur l'arithmétique des plateaux : « 3 commandes + 2 accompagnants = 5, la cuisine dit 5 » et « la ventilation par option somme au total » |
| `tsc -b --force` | 0 erreur |
| C3 au navigateur | fr / en / de, 3 pages + mur, zéro clé brute |

### 10.10 C4 Transports — posé vert
- **Pages** : `pages/transport/Queue.tsx` (file triée par **minutes avant enlèvement**, pas par ancienneté de demande — à 08h15 la question est « qu'est-ce qui va être trop tard », et une demande de scan à 08h30 passe avant une dialyse de 16h00 ; le **refus de capacité est affiché à côté du bouton**, pas seulement après le clic), `pages/transport/Schedule.tsx` (journée groupée **par heure** : les trous entre blocs sont aussi instructifs que les blocs), `pages/transport/Fleet.tsx` (places et trajets côte à côte — ce qui compte n'est pas « combien de véhicules » mais « combien de personnes je peux déplacer à la fois »), `pages/transport/Board.tsx` (mur sombre, rotation par **couloirs de sévérité** : retard → sans véhicule → planifié → en cours, soit l'ordre dans lequel un oubli cesse d'être rattrapable).
- **`list_vehicles` ne renvoyait pas `runs`.** La colonne « Trajets » du registre rendait donc **vide** — le pire genre de trou, parce qu'il a la tête d'une journée sans travail plutôt que d'un champ absent. Corrigé côté serveur, et surtout : le `runs` du registre est calculé **exactement comme celui du mur** (`scheduled` + `en_route` à partir de maintenant). Un même mot qui veut dire deux choses dans un même module est pire qu'un mot que personne n'emploie. Le libellé a suivi : `runsToday` → `runsPending` (« trajets à venir »), parce que ce n'est pas la journée, c'est ce qui reste.
- **`bus` n'existe pas.** Le sélecteur de type proposait `van | ambulance | car | bus` alors que le serveur n'accepte que `van | ambulance | wheelchair_bus | car`. Le bus fauteuil du seed affichait donc sa **clé brute** à l'écran. Le menu est maintenant calé sur ce que le serveur accepte, et `wheelchair_bus` est traduit dans les trois langues.
- **`is_active` remonte enfin** : un véhicule hors service reste au registre mais en estompé, et ses places ne comptent plus dans « ce que l'hôpital peut déplacer ».
- Vérifié au navigateur : fr / en / de, zéro clé brute ; affectation depuis l'UI fait passer « sans véhicule » de 1 à 0 ; **refus de capacité affiché** — « Ambulance A a 0 de 3 places et ce trajet en demande 1 », la demande reste bien `requested` ; mur à 2 couloirs en rotation avec la bande flotte.

### 10.11 Les gates, après C4
| Gate | Résultat |
|---|---|
| `cargo test --workspace` | **114 verts** (80 pm-core + 34 pm-server), zéro warning |
| `smoke.mjs` | **48/48** |
| `readback.mjs` | **55/55** — deux checks neufs : « chaque véhicule a un `runs` numérique et un `is_active` booléen », « le registre et le mur comptent les mêmes trajets pour le même véhicule » |
| `tsc -b --force` | 0 erreur |
| C4 au navigateur | fr / en / de, 3 pages + mur, zéro clé brute |

### 10.12 C5 Services — posé vert
- **Pages** : `pages/service/Bookings.tsx` (la journée en **frise horaire**, pas en liste — deux rendez-vous chez le même prestataire dans la même heure est ce qu'on veut voir *avant* que le prestataire n'arrive ; les lignes `rental` sont **exclues du sélecteur**, parce qu'un frigo n'a pas de créneau et qu'on envoie pas un frigo dans le demi-heure d'un coiffeur), `pages/service/Rentals.tsx` (la carte **sortants encore détenteurs** est **en haut** : c'est elle qui paie le module — un téléviseur non récupéré coûte plus cher que le logiciel qui a servi à le suivre), `pages/service/Catalog.tsx` (groupé par catégorie avec le compte `booked_today` — la première question d'une unité est « puis-je encore l'avoir aujourd'hui »), `pages/service/Board.tsx` (mur sombre, rotation **par urgence** : départ imminent → retards de prêt → rendez-vous du jour → pool libre).
- **Le `to` d'une plage était minuit, pas la fin du jour.** `parse_time("2026-11-07")` donne `00:00:00Z`, donc `from=D&to=D` — exactement la requête que fait un écran de jour — ne rapportait **rien**. Le pire genre de bug : un écran vide ressemble à une journée calme. Corrigé par un `parse_time_end` partagé (une date nue = 23:59:59.999Z, un RFC-3339 reste exact), appliqué aux trois modules qui ont un `to` (services, transports, visites) et à la fenêtre temporelle du board.
- **Le pool de prêt devait porter ses propres unités.** La page Location appelait `/api/materiel/assets` pour remplir le sélecteur de prêt — et le compte `svc` n'a pas la grant Matériel : `403 access to the module.materiel module has not been granted`. Le prêteur ne doit pas avoir à recevoir toute la surface de maintenance pour tendre un frigo. `/api/services/pool` renvoie maintenant `units: [{id, label}]` pour chaque sorte encore libre. Le pool appartient aux services même si le registre derrière est partagé.
- **L'heure de l'hôpital, pas celle du navigateur.** Le front envoyait `2026-11-07T14:30:00` sans décalage : refusé (`not a valid timestamp`). Corrigé par `zonedIso(date, heure, tz)` dans `hospitalTime.ts` — 09:15 posé à Paris est stocké `08:15Z` et relu `09:15`. Le premier essai utilisait `Date.parse(toLocaleString(...))`, qui résout contre la zone du *navigateur* : quand navigateur et hôpital sont la même zone, les deux erreurs s'annulent et la correction devient silencieusement zéro. Il faut reconstruire la lecture murale depuis `formatToParts`. Les seaux d'heure et l'horloge du mur suivent (`hourInZone` / `timeInZone`).
- **Le double prêt est refusé, et le pool l'empêche avant même le clic** : une unité `loaned` ne figure pas dans `units`, donc le sélecteur ne peut pas la proposer ; le refus 409 « BZ-01 is already on loan » reste vérifié en appel direct, parce que si deux patients peuvent se voir dire chacun qu'ils ont le même téléviseur, le registre ne vaut rien.
- Vérifié au navigateur : fr / en / de, zéro clé brute ; prêt posé depuis l'UI (FRG-01 → Marie Dubois), carte de départ affichée puis effacée au retour, pool 2 → 1 → 2 ; le mur tourne sur 2 diapositives avec le compteur libre à 72 px.

### 10.13 Une classe de bug de plus : le test qui invente la disagreement
La première version du check « le pool et le registre sont d'accord » comparait une **capture du pool prise avant** le prêt à un **registre lu après**. Deux échecs, aucun côté serveur. Depuis : les deux se lisent **au même moment**, et l'après-retour est comparé au registre après-retour aussi. Un gate qui échoue pour une raison qui n'existe pas dans le système coûte plus cher qu'un gate absent — on apprend à ne plus les croire.

### 10.14 Les gates, après C5
| Gate | Résultat |
|---|---|
| `cargo test --workspace` | **114 verts** (80 pm-core + 34 pm-server), zéro warning |
| `smoke.mjs` | **48/48** |
| `readback.mjs` | **64/64**, deux passes consécutives (idempotent) — cinq checks neufs : plage du jour renvoie le jour ; chaque ligne de pool liste exactement ses unités libres ; chaque unité a un `id` et un `label` utilisables ; le pool et le registre comptent le même `out` au même moment ; le retour rend l'unité au pool et les deux compteurs suivent |
| `tsc -b --force` | 0 erreur |
| C5 au navigateur | fr / en / de, 3 pages + mur, zéro clé brute |

### 10.15 Ce qui reste
C6 Visites, avec le même geste.

### 10.16 C6 Visites — posé vert
- **Pages** : `pages/visit/Lobby.tsx` (la bande **état des portes** est au-dessus des deux listes, parce qu'elle change ce que la réception peut dire au téléphone *avant* que le nom ne soit tapé ; le refus s'affiche **à côté de la ligne** et pas en haut de page — on regarde la ligne, pas l'en-tête), `pages/visit/Hours.tsx` (grille de semaine par unité, éditeur cellule par cellule), `pages/visit/Board.tsx` (mur sombre, rotation portes → à l'intérieur → attendus, horloge de l'hôpital).
- **Le badge collait.** `format!("V{}", &id.simple().to_string()[..6])` prenait les six premiers hex du uuid. Ces uuid sont des **v7, ordonnés par le temps** : la tête est la milliseconde de création. Douze visiteurs présents dans le même service portaient tous `V01A1B7`. Un badge que deux personnes peuvent porter n'identifie personne — c'est pire que pas de badge, parce que la garde à la porte le croit fiable. Corrigé en prenant la **queue** (la partie aléatoire), plus un **index unique partiel** `WHERE badge_code IS NOT NULL AND status = 'present'` : la base refuse elle-même le doublon vivant, et la boucle d'élargissement 8→10→12 empêche ce refus d'arriver jusqu'à une réceptionniste qui a la file derrière elle. Un badge retiré quand le groupe sort, donc l'index ne porte que sur les vivants — le code d'une famille mardi dernier n'est plus le sien aujourd'hui.
- **Le "fermé par défaut" est vérifié dans les deux sens.** Une unité sans horaires pour aujourd'hui est **fermée**, pas ouverte : la lecture permissive du silence est la réponse qui blesse. Vérifié en effaçant la ligne du jour, en constatant le 409, et en restaurant la ligne **dans un `finally`** — un gate qui laisse l'agenda du service cassé derrière lui est pire que pas de gate.
- **L'override reste un clic délibéré** : la case « Passer outre les heures de visite » n'apparaît qu'après le refus, sur la ligne refusée, et sa couleur est l'ambre d'avertissement. Un override que personne n'a eu à penser n'est pas un override, c'est une habitude.
- **Une porte ouverte doit aussi se voir** : la tuile passe au vert `--bed-free` et une arrivée s'y fait sans override. Le *closed* est en ardoise et non en rouge — une unité est fermée dix-huit heures par jour ; en rouge elle n'aurait plus rien voulu dire au moment où l'on refuse vraiment quelqu'un.
- **Le total du hall est vérifié contre les lignes, unité par unité.** `total_inside` doit être exactement la somme des `party_size` des présents, et chaque `visitors_inside` d'unité doit correspondre à ses propres lignes. Deux réponses à « combien de visiteurs dans le bâtiment » est ce sur quoi une évacuation se discute.
- Vérifié au navigateur : fr / en / de, zéro clé brute ; visite inscrite (Jean Dupont, 3 personnes) → refus sur unité fermée affiché à la ligne → case cochée → badge `VD35B4B23` en police **monospace** (un code lu au haut-parleur ne doit pas rendre `V0B1A2` en `V0B1AZ`) → présent dans « À l'intérieur maintenant » → Sortie propre → trace dans les visites closes. Sur Hours : effacement d'un jour bascule la cellule en **Fermé** avec le compteur à 6/7 et l'astuce « les autres jours sont fermés » ; sauvegarde la fait repasser en plage configurée à 7/7.

### 10.17 Les gates, après C6 — Phase C terminée
| Gate | Résultat |
|---|---|
| `cargo test --workspace` | **114 verts** (80 pm-core + 34 pm-server), zéro warning |
| `smoke.mjs` | **48/48** |
| `readback.mjs` | **75/75**, deux passes consécutives — onze checks visites neufs : refus sur unité sans horaires du jour ; la visite refusée reste `expected` ; l'override passe par la même porte ; la ligne d'horaires est restaurée quoi qu'il arrive ; **aucun deux groupes vivants ne porte le même badge** ; toute visite présente a un badge ; `total_inside` = somme des `party_size` ; chaque compte d'unité correspond à ses lignes ; sortie propre |
| `tsc -b --force` | 0 erreur |
| C6 au navigateur | fr / en / de, 2 pages + mur, zéro clé brute |

**Une leçon de plus sur les uuid v7** : la tête d'un identifiant ordonné par le temps n'est *jamais* une source d'unicité courte — elle est justement la partie qui se répand le moins. Toute dérivation d'un code court à partir d'un uuid doit venir de la queue, et si le code compte, une contrainte d'unicité dans la base vaut mieux qu'une probabilité.

**Phase C complète** : les six modules sont posés vert, backend et frontend.

### 10.18 Passe d'intégration des sept modules

Balayage des 30 routes (23 bureaux + 7 murs) dans les trois langues : zéro clé brute, zéro texte tronqué, zéro erreur. Les tuiles d'advis ne débordent d'aucune carte.

Deux défauts trouvés et corrigés :

- **`<html lang>` ne suivait pas la langue.** L'attribut restait figé sur la valeur du premier rendu pendant que le contenu changeait : un lecteur d'écran lisait un écran entier en anglais avec les phonèmes du français. Invisible pour quiconque peut voir — donc rien dans l'UI n'aurait pu le révéler.
- **`common.unknown` et `common.delete` n'existaient dans aucune langue.** `common.delete` sert d'`aria-label` à un bouton `×` : du texte invisible à l'œil. Une sonde `innerText` ne pouvait pas le trouver, même en balayant toutes les routes.

**Gate de couverture i18n** (`scripts/i18n-audit.mjs`) : une sonde navigateur ne prouve que les états qu'elle a atteints. Un dialogue derrière un bouton jamais cliqué, une chaîne d'erreur qui ne se déclenche que sur un conflit, peuvent porter une clé brute pendant des mois parce que la voir exige de vivre dans cet état. Le script parcourt chaque appel de traduction du source et vérifie que la clé existe en fr/en/de — **y compris les émis par le backend** : une règle de placement se nomme `rules.<code>`, le registre nomme ses entrées `nav.<nom>`, et l'UI rend la chaîne qui arrive sans qu'aucune référence front-end n'existe à ces textes. **631 clés statiques + 31 émises par le backend, toutes résolues.** Deux appels dynamiques sont signalés sans échouer : `CheckDialog` construit `<clé>_reason` / `<clé>_until` à partir du backend, garde par `i18n.exists()` — la dégradation est délibérée.

Deux leçons de sonde, à garder : `select[0]` est le sélecteur d'intervalle du mur quand un mur est à l'écran, ce qui fait tourner une passe entière dans la mauvaise langue sans rien signaler ; et un mur se rend **hors du `Shell`** — pas de TopBar, donc pas de sélecteur de langue.

`/lits/entries` et `/lits/admin` signalées « courtes » par le balayage et vérifiées saines : formulaire qui ne se révèle qu'après recherche d'un patient.

## 11. Déploiement natif — ce qui est vraiment vrai

Le blocage annoncé (« il faut MSVC et une signature, et Smart App Control bloque ») a été vérifié. Il est **moitié faux**, et la moitié fausse est la moitié qui comptait.

**Le build Windows existe déjà et il marche.** `docker/Dockerfile.build` ne cible *pas* `x86_64-unknown-linux-gnu` : il cible **`x86_64-pc-windows-gnu`** avec `gcc-mingw-w64-x86-64-posix` et un override de linker (`docker/cargo.cross.toml`). `release/patient-management.exe` est un binaire Windows natif, produit aujourd'hui, **non signé**, et qui **s'exécute sur une machine où Smart App Control est `On`** (vérifié : `Get-AuthenticodeSignature` → `NotSigned`, `--version` → exit 0).

Ce qui rend la compilation croisée facile, et pourquoi elle ne se discute pas :

| Dépendance native | Verdict |
|---|---|
| `ring` 0.17 | le seul vrai build C (via `cc`), compile proprement sous mingw-w64 — prouvé |
| `aws-lc-rs`, `openssl-sys` | **absents**. TLS = `rustls` avec le provider `ring` (`tls-rustls-no-provider`), OpenSSL évacué délibérément |
| `libsqlite3-sys` | présent dans le lock mais **non compilé** — sqlx est feature-gé `postgres` |
| `argon2`, `sha2`, `rcgen` | Rust pur |

**MSVC ne manque que pour Tauri.** `wry` / `webview2-com` exigent MSVC + le SDK Windows, et Tauri ne supporte pas la compilation croisée Linux→Windows. Le répertoire `apps/desktop/src-tauri` existe (Tauri 2, package `pm-kiosk`, fenêtre plein écran sans bordure pointant vers le serveur du service) mais n'a **jamais été construit** : pas de `Cargo.lock`, pas de `node_modules`, et `tauri.conf.json` référence un `icons/` qui n'existe pas. Son propre README l'appelle « la voie de mise à niveau **optionnelle** par rapport à un simple navigateur ».

**Et c'est le bon diagnostic : Tauri résout un problème que l'architecture n'a pas.** Le produit est un **serveur LAN** auquel se connectent plusieurs navigateurs et plusieurs TV murales. Une coquille de bureau ne sert à rien quand il n'y a pas de bureau unique. Le contrat « copier un dossier sur le serveur du service et ça tourne » est déjà rempli par le pipeline existant :

```powershell
.\scripts\build.ps1                                        # UI + exe Windows croisé, dans Docker
.\scripts\package.ps1 -PostgresBin C:\portable\pgsql\bin   # dossier de déploiement
# sur le serveur du service :
patient-management.exe serve --embedded --host wardserver
# par client : install-trust.ps1 -Ca ca.pem   (sans admin)
```

Pour l'affichage mural, `scripts/kiosk.ps1` (Edge `--app` / `--kiosk`) ne demande **aucun** build : c'est le navigateur signé de l'éditeur, donc Smart App Control n'a rien de neuf à évaluer.

**Décision proposée : abandonner Tauri** sauf si une fenêtre native devient une vraie demande. Ce n'est pas un blocage à lever, c'est une branche à couper.

## 12. Phase D — proposition

Deux manques sont **déjà** dans ce plan et ont été laissés de côté délibérément. Ils ouvrent la phase.

### 12.1 Ce qui est réellement absent (vérifié dans le code, pas dans le souvenir)

- **Prévision.** Zéro occurrence de `forecast` / `prévision` / `projected` dans tout le dépôt. Le §5 prévoyait un « C7 Capacité / Prévision — vue sur Lits, en dernier » : il n'a jamais été écrit. `availability` répond « puis-je admettre *maintenant* ». Personne ne répond « puis-je admettre *demain* ».
- **L'argent de la location.** `services.rs` l'affirme en tête de fichier : « the loan cycle is deliberately money-free … rates, deposits and the finance export are a decision [deferred] ». Le rôle `finance` du §3 attend toujours sa raison d'exister.

### 12.2 L'ordre, et pourquoi

| # | Quoi | Coût | Pourquoi à cette place |
|---|---|---|---|
| **D0** | **Capacité / Prévision** — *vue sur Lits, pas module* | bas | Aucune table neuve. Le moteur de placement répond déjà ; il suffit de décaler l'horloge. C'est la question que la plateforme sait déjà poser et que personne n'a posée au futur. |
| **D1** | **Promotion du cycle Prêt/Dépôt en quatrième patron** | moyen | Doit précéder tout consommateur neuf. Voir 12.3. |
| **D2** | **Colis, valeurs et objets trouvés** (réception) | bas | Consomme le patron promu. Même guichet que Visites. Non médical, usage quotidien. |
| **D3** | **Linge & consommables de service** | moyen | Des **quantités**, pas des unités : donc *pas* le registre Matériel. `stock_items` (unité, article, min, max) + `stock_movements`, consommation par lit-occupé-jour et par tournage Hygiène. |
| **D4** | **Finance de location** — la moitié argent différée | moyen-haut | **En dernier, et pour une raison** : c'est le seul morceau qui introduit de l'argent réel, donc une exigence d'audit. Tout ce qui précède est réversible ; ça ne l'est pas. Frontière stricte : export *vers* la facturation de l'hôpital, on ne construit jamais la facturation. |

### 12.3 Le vrai sujet architectural de la phase D : le quatrième patron

Trois patrons transverses sont partagés depuis la phase B : **Verrou**, **Tournée**, **Accompagnant**.

Le cycle **prêter → échéance → retard → retour** existe, mais il est enfermé *dans* Services (`rental_loans`). Or quatre candidats le redemandent : les colis à récupérer, le linge à rendre, les valeurs sécurisées à l'admission puis libérées, et la location actuelle.

**La règle, et elle est importante :** promouvoir le cycle en patron **au moment où le deuxième consommateur est planifié**, pas avant. Promu trop tôt, c'est une abstraction speculative payée pour un seul client. Promu trop tard, chaque module a construit sa propre table et il y a cinq réponses à « qui a quoi ».

D1 est donc **le seul item à risque de la phase** : il modifie du code vivant et déjà vérifié. Mais il est **protégé** — `readback.mjs` couvre déjà le cycle de prêt sous quatre angles (emprunt d'une unité libre, refus du double prêt, accord pool/registre au même instant, retour et suivi des deux compteurs). Un refactor qui casse le cycle casse un gate existant. C'est exactement ce à quoi sert un gate.

### 12.4 La discipline à garder

Capacité a été refusée comme module et acceptée comme **vue**. Cette décision est un précédent, pas une anecdote : la tentation de la phase D est de construire un « tableau de bord de tout ». Un tableau de bord sur sept modules doit rester honnête sur sept sources à chaque instant, et c'est précisément là que les compteurs se contredisent. **Une vue se construit sur une seule requête agrégée, ou ne se construit pas.**

### 12.5 À trancher avant de coder

1. **Quelle cible réelle ?** D0 seul est une semaine utile et sans risque. D0+D1+D2 est une phase complète. D4 touche de l'argent et mérite d'être décidé, pas supposé.
2. **Est-ce qu'un deuxième consommateur du cycle de prêt est vraiment prévu ?** Si non, D1 ne se fait pas et D2 se construit avec son propre stockage — en assumant la dette.
3. **Le linge est-il une logistique du service ou une prestation externalisée ?** Si externalisée, D3 devient un suivi de bons de commande, pas un stock.


