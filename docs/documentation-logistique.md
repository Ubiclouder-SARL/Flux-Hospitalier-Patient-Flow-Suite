# Documentation — Logistique

Documentation d'utilisation des modules logistiques de **Flux Hospitalier — Patient Flow
Suite** : tout ce qui fait tourner le bâtiment au quotidien, en dehors de la gestion de
crise. Pour la gestion de crise, voir la [Documentation Plan blanc](documentation-plan-blanc.md).

## Sommaire

- [Avant de commencer](#avant-de-commencer)
- [Lits](#lits)
- [Repas](#repas)
- [Transports](#transports)
- [Services](#services)
- [Hygiène](#hygiène)
- [Matériel](#matériel)
- [Visites](#visites)
- [Écrans muraux](#écrans-muraux)
- [Bonnes pratiques](#bonnes-pratiques)

## Avant de commencer

**Connexion.** Chaque agent se connecte avec son compte. Un compte porte un **rôle
global**, un **rôle par module** et une **liste d'unités**. Une liste d'unités vide donne
accès à tout l'établissement ; sinon vous ne voyez que vos unités. Si une page vous
semble vide, vérifiez d'abord vos unités et votre rôle du module — c'est presque
toujours de là que ça vient.

**Temps réel.** Toutes les pages se mettent à jour en direct : ce qu'un collègue fait
apparaît chez vous sans recharger. Le bouton « Rafraîchir » sert si le poste est resté
éteint longtemps, pas en usage normal.

**Unités.** Presque toutes les pages ont un sélecteur d'unité en haut. Il filtre ce que
vous voyez ; il ne change rien aux données.

**Le format d'heure et de date** suit la langue de l'interface (français, anglais,
allemand, espagnol, italien, néerlandais, polonais).

## Lits

Le cœur de la suite : qui est où, et combien de places il reste.

| Page | À quoi elle sert |
|---|---|
| **Cockpit des lits** | Vue d'ensemble en temps réel : lits occupés, libres, bloqués, demandes en attente. C'est la page d'accueil du module et l'écran que la plupart des services laissent ouvert. |
| **Entrées** | Admettre un patient : on choisit le patient (ou on le crée), l'unité, le lit. Le lit se trouve ici, pas dans le dossier patient. |
| **Sorties** | Fermer un séjour : le lit se libère immédiatement pour le cockpit. |
| **Blocs de lits** | Mettre un lit hors service (panne technique, travaux, isolement) avec un **motif** pris dans le registre, et le remettre en service quand c'est fini. Un lit bloqué compte comme indisponible : il ne sera pas proposé. |
| **Planning d'utilisation** | Vue prévisionnelle : mouvements attendus, occupation par jour. |

**Demandes de lit.** Un service peut demander un lit ; la demande apparaît dans le
cockpit avec un délai attendu de réponse (réglage `request_sla_minutes`, 45 min par
défaut). Passé ce délai, la demande est escaladée — elle devient visible de façon plus
insistante. Une demande se traite depuis le cockpit : on l'accepte en attribuant un lit,
on la refuse avec une raison.

## Repas

| Page | À quoi elle sert |
|---|---|
| **Commandes du service** | Le service transmet ses commandes de repas (régimes, quantités, horaires). C'est la page que le service utilise ; la cuisine voit la suite. |
| **Files de cuisine** | La cuisine traite les commandes par file : ce qui est à préparer, ce qui est en cours, ce qui est prêt. |
| **Cartes des menus** | Les menus proposés par période ; le service les consulte pour orienter les choix. |

Le flux normal : le service commande avant l'heure-butoir → la commande tombe dans la
file de la cuisine → la cuisine prépare et marque prêt → le service livre.

## Transports

| Page | À quoi elle sert |
|---|---|
| **File de dispatching** | Tous les transports demandés, dans l'ordre d'urgence. C'est la page du dispatcheur : on y affecte un véhicule et un chauffeur. |
| **Planning des transports** | Les transports programmés, par jour et par heure. |
| **Flotte** | Les véhicules disponibles, leur état, leurs horaires. |
| **Créer un transport** | Formulaire de demande : patient, motif, destination, créneau souhaité, accompagnement nécessaire. |

Un transport passe par trois moments : **demandé** (par le service), **affecté** (par le
dispatcheur, depuis la file), **effectué** (retour à la file ou au planning). Tant qu'il
n'est pas affecté, il reste visible dans la file — rien ne se perd.

## Services

Rendez-vous et prêt de matériel auprès des prestataires internes (laboratoire,
imagerie, kinésithérapie, buanderie…).

| Page | À quoi elle sert |
|---|---|
| **Rendez-vous de services** | Prendre, déplacer ou annuler un rendez-vous chez un prestataire. |
| **Prestataires** | Qui vient, quels jours, et combien de places il reste. C'est la référence quand une demande bute. |
| **Planning de la semaine** | Une ligne par prestataire, sept jours, les places qui restent. |
| **Location et prêt** | Le matériel prêté ou loué : qui l'a, pour combien de temps, quand il revient. |
| **Catalogue des services** | La liste des services disponibles et leurs conditions. |

## Hygiène

| Page | À quoi elle sert |
|---|---|
| **Postes de ménage** | Les zones tenues par l'équipe de ménage, avec leur fréquence de passage attendue. |
| **État du ménage** | L'état courant de chaque zone : fait, en cours, en retard. L'équipe marque les passages au fil de la tournée. |
| **Tournées** | Le suivi des tournées par jour et par équipe. |

La page « État du ménage » est pensée pour être utilisée sur téléphone depuis le
couloir : un geste pour marquer un passage.

## Matériel

| Page | À quoi elle sert |
|---|---|
| **Ordres de maintenance** | Signaler une panne ou une demande d'intervention sur un équipement, la suivre jusqu'à clôture. |
| **Registre du matériel** | L'inventaire : chaque équipement, sa localisation, son état, son historique. |
| **Plans de maintenance préventive** | Les échéances périodiques ; ce qui arrive à échéance est signalé avant la panne. |

Le lien utile : une panne signalée depuis n'importe quelle page (par exemple un lit en
défaut depuis le cockpit) doit laisser une **tranche dans le module** — un ordre de
maintenance et, si le lit est immobilisé, un bloc de lit avec le motif technique.

## Visites

| Page | À quoi elle sert |
|---|---|
| **Hall des visites** | L'accueil enregistre les visiteurs : à qui, combien, à quelle heure. C'est la page du poste d'accueil. |
| **Heures de visite** | Les horaires autorisés par unité ; l'accueil les consulte pour refuser ou réorienter. |

## Écrans muraux

Chaque module logistique a un **écran mural** (télévision du poste infirmier, hall) :
cockpit des lits, files repas, transports, services, hygiène, matériel, accueil des
visites. L'écran est en lecture seule — personne ne touche rien — et se rafraîchit tout
seul. On y accède par l'URL dédiée indiquée dans l'application.

## Bonnes pratiques

1. **Le lit se trouve dans « Lits », pas dans le dossier patient.** Entrées, sorties,
   blocs : c'est là que le quotidien se joue.
2. **Un lit en panne = un bloc de lit avec motif.** Sans motif, le lit semble
   simplement vide et quelqu'un va le proposer.
3. **Traiter les files dans l'ordre d'affichage.** Repas, transports, ordres de
   maintenance : les pages sont triées pour ça.
4. **Ne jamais laisser une demande sans réponse visible.** Une demande acceptée,
   refusée ou annulée doit disparaître des files des autres.
5. **Pensé pour le téléphone.** Toutes les pages logistiques se consultent au
   téléphone ; les boutons et champs y sont dimensionnés pour le pouce.

---

Suite : [Documentation Plan blanc](documentation-plan-blanc.md) ·
[Installation et techniques](../README.md)
