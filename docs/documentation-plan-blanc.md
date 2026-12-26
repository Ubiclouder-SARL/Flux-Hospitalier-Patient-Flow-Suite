# Documentation — Plan blanc

Documentation d'utilisation du module **Plan blanc** de **Flux Hospitalier — Patient
Flow Suite** : la gestion de crise, du déclenchement à la levée. Pour le fonctionnement
quotidien du bâtiment, voir la [Documentation Logistique](documentation-logistique.md).

## Sommaire

- [Qu'est-ce qu'un plan blanc](#quest-ce-quun-plan-blanc)
- [Qui fait quoi](#qui-fait-quoi)
- [Cycle de vie d'un plan blanc](#cycle-de-vie-dun-plan-blanc)
- [Déclenchement](#déclenchement)
- [Capacité de crise](#capacité-de-crise)
- [Rappels](#rappels)
- [Triage des victimes](#triage-des-victimes)
- [Cellule supervision](#cellule-supervision)
- [Cellule recoupement](#cellule-recoupement)
- [Réconciliation — retour au normal](#réconciliation--retour-au-normal)
- [Fiches dynamiques](#fiches-dynamiques)
- [Journal de crise](#journal-de-crise)
- [Levée du plan blanc](#levée-du-plan-blanc)
- [Après la crise](#après-la-crise)

## Qu'est-ce qu'un plan blanc

Un plan blanc se déclenche quand un événement dépasse le fonctionnement normal :
accident collectif, épidémie, sinistre dans le bâtiment. Concrètement, dans le
logiciel, un plan blanc actif :

- ouvre des **lits de crise** (des lits temporaires, séparés des lits normaux du
  service) ;
- donne accès aux **pages de crise** (capacité, rappels, triage, cellules…) à tous les
  comptes habilités ;
- tient un **journal horodaté** de toutes les décisions ;
- se termine par une **levée** qui range la crise et rend le bâtiment au fonctionnement
  normal.

Un seul plan blanc est actif à la fois. L'historique complet des plans passés reste
consultable.

## Qui fait quoi

L'accès au module se règle par le **rôle module « plan-blanc »**. Le rôle
`crisis_manager` porte les droits d'écriture des pages de crise (déclencher, trier,
superviser, lever). Les autres rôles voient les pages selon leur niveau.

Comptes de démonstration livrés : `demo-crisis` (rôle `crisis_manager`) et d'autres
comptes `demo-*` — voir le README pour les mots de passe et leur désactivation en
production (`seed --no-demo-accounts`).

## Cycle de vie d'un plan blanc

```
Déclenchement ──► Capacité de crise ──► Rappels / Triage ──► Supervision + Recoupement
        ▲                                                            │
        │                                                            ▼
     Levée ◄────────── Réconciliation (retour au normal) ◄───────────┘
```

À chaque instant, le **journal de crise** enregistre qui a fait quoi et quand. Toutes les
pages de crise se choisissent d'abord **sur quel plan blanc on travaille** (le sélecteur
en haut de page liste les plans, le plus récent en tête).

## Déclenchement

Page **« Déclenchement »**. C'est la page de garde du module : elle affiche le plan
blanc en cours (motif, responsable, heure de début, lits demandés) et permet de créer le
suivant.

**Déclencher un plan blanc** — bouton « Nouveau plan blanc », puis dans la fenêtre :

1. **Motif** — ce qui se passe, en une phrase (« Accident d'un car sur l'A36 »).
2. **Responsable du déclenchement** — qui décide.
3. **Nombre de lits demandés** — l'objectif de lits de crise à ouvrir.
4. **Date et heure de début** — pré-remplies à maintenant ; à corriger si le déclenchement
   est régularisé après coup.

Puis bouton **« Déclencher le plan blanc »**. Si un plan est déjà actif, la fenêtre
demande d'abord de **lever le plan en cours** — un seul plan blanc à la fois.

**Corriger un plan actif.** Motif, responsable, lits demandés et heure de début sont
modifiables depuis la fiche ; chaque correction est datée, signée et tracée au journal.
C'est prévu pour la réalité : on déclenche dans l'urgence, on précise après.

**Lever depuis cette page** est le geste préliminaire obligatoire avant d'en déclencher
un nouveau ; la levée complète (avec son rapport) se fait sur la page « Levée ».

## Capacité de crise

Page **« Capacité de crise »**. Le tableau de bord des lits, version crise, **par
unité** :

- **Lits du service / lits libres** — la capacité normale ;
- **Lits de crise** — les lits temporaires ouverts pour le plan, avec libres / occupés /
  indisponibles ;
- **À libérer / à prendre** — les objectifs calculés à partir des lits demandés au
  déclenchement : ce qu'il faut encore libérer dans le service et ouvrir en crise.

C'est la page que la cellule de crise regarde en continu pour savoir si l'objectif est
atteint. Les comptages sont en temps réel.

## Rappels

Page **« Rappels »**. La **liste de rappel** des personnes à faire venir :

- **Ajouter une personne** — nominatif : un nom, une fonction (« IDE de bloc », « AS de
  nuit »…), le contact, et l'heure à laquelle la personne dit pouvoir être là
  (**présence prévue**).
- **État** — chaque ligne suit son appelé : pas encore appelé, annoncé, présent…
- **Appelé par** — qui a passé l'appel, pour ne pas rappeler deux fois.
- **Délégations** — qui tient quoi maintenant si un appelé ne vient pas. Le champ est du
  texte libre volontairement : une liste fixe ne survivrait pas à un vrai bâtiment.

## Triage des victimes

Page **« Triage des victimes »**. Enregistrer les victimes arrivées : identité ou
signalement, provenance, gravité (**gravité de triage**), orientation. La page sert de
liste de référence croisée avec la cellule recoupement ; chaque ligne est horodatée.

## Cellule supervision

Page **« Cellule supervision »**. Le poste de commandement : vue consolidée de l'état
de la crise — capacité, victimes, rappels — au même endroit, pour la personne qui
coordonne. Lecture et arbitrages ; les actions restent dans leurs pages.

## Cellule recoupement

Page **« Cellule recoupement »**. Le recoupement des sources : ce que disent les
différents circuits (arrivées, transferts, appels) est confronté ligne à ligne pour
détecter ce qui manque ou ce qui compte deux fois. C'est la page qui répond à
« combien on en a vraiment ? ».

## Réconciliation — retour au normal

Page **« Réconciliation »**. Quand la crise décroît : on ramène les comptes et les lits
au réel, unité par unité, en marquant ce qui est confirmé, écart, ou en attente. Cette
page prépare la levée — on ne lève pas un plan blanc sans réconciliation faite.

## Fiches dynamiques

Pages **« Fiches dynamiques »**. Des formulaires légers créés à la volée pendant la
crise (recensements, besoins, points de situation) et remplis par les équipes sur
téléphone. Une fiche peut être publiée en quelques secondes ; les réponses remontent
au centralisateur.

## Journal de crise

Page **« Journal de crise »**. Le fil horodaté de la crise : chaque note porte l'heure
et son auteur. La consigne d'écriture tient en une phrase du formulaire : *« ce qui a
été décidé, par qui, et pourquoi ainsi plutôt qu'autrement »*. Le déclenchement, les
corrections et la levée y écrivent automatiquement ; les notes libres s'ajoutent avec
« Écrire au journal ». Le journal est l'archive légale et le support du retour
d'expérience — ne jamais écrire au crayon ce qui doit être lu dans dix ans.

## Levée du plan blanc

Page **« Levée du plan blanc »**. Le geste final, volontairement unique et documenté :

1. Saisir le **motif de la levée** (ce qui clôt la crise).
2. Vérifier le **rapport de lits** affiché avant confirmation : lits supprimés, lits
   retirés avec historique conservé, lits remis hors service, lits laissés en place,
   lits qui n'ont pas pu être fermés (un lit occupé ne se ferme pas de force).
3. Confirmer. Le plan passe à l'état levé, les pages de crise se referment, le
   fonctionnement normal reprend, et tout cela est écrit au journal.

Un lit de crise encore occupé au moment de la levée **reste ouvert** : le rapport le
signale (« n'a pas pu être fermé »), à traiter comme une sortie normale depuis le
module Lits.

## Après la crise

- Les plans levés restent consultables : capacité, triage, journal, fiches — tout est
  conservé pour le retour d'expérience.
- Le [journal de crise](#journal-de-crise) d'un plan levé se relit et s'exporte ; c'est
  la pièce maîtresse du RETEX.
- Les corrections après coup se font toujours dans l'application (elles sont datées et
  tracées), jamais dans un fichier annexe.

---

Voir aussi : [Documentation Logistique](documentation-logistique.md) ·
[Installation et techniques](../README.md)
