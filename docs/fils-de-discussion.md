# Fils de discussion (`m.thread`)

Les fils Matrix standards, lisibles par Element et les autres clients à fils.
Les événements sont les mêmes pour tout le monde : seul l'affichage change,
réglé par chaque personne.

## Deux affichages

Réglage Paramètres › Disposition › Fils de discussion (`threads_view` dans
les préférences GPUI) :

- **Conversation** (par défaut) : les réponses d'un fil restent dans le salon,
  à leur heure, avec « Fil de Camille » au-dessus de la bulle ; le message de
  départ porte « 4 réponses dans ce fil ». Rien n'est caché. Un clic sur l'un
  ou l'autre ouvre le fil dans le module Fils.
- **Fils à part** : comme Element, les réponses quittent le salon ; le départ
  porte un résumé (dernières personnes qui ont répondu, « 4 réponses ·
  dernière à 09:41 ») qui ouvre le fil.

Le défaut est Conversation tant que les non-lus et notifications par fil
n'existent pas : en Fils à part, une réponse arrivée dans un vieux fil ne se
verrait qu'à son compteur.

## Module Fils

Bouton de l'en-tête du salon, dans les deux affichages. C'est un module comme
les épinglés : il se place dans une zone et se règle dans la Disposition.

- Liste des fils des messages chargés, le plus récemment actif en haut ; un
  fil dont le départ n'est pas chargé y figure par ses réponses.
- Un fil ouvert : départ, « N réponses », réponses, et sa saisie
  « Répondre dans le fil… ». La flèche revient à la liste.
- La saisie envoie au fil sans viser de réponse
  (`CoeurMatrix::envoyer_dans_fil_transaction`) : `is_falling_back: true`,
  la dernière réponse du fil (ou le départ) citée pour les clients sans fils.

## Un seul « Répondre »

| Message visé | Conversation | Fils à part |
|---|---|---|
| Réponse d'un fil, ou départ d'un fil | réponse dans ce fil | réponse dans ce fil |
| Message ordinaire | citation dans le salon | nouveau fil sur ce message |

La première ligne est appliquée par le moteur : `CoeurMatrix::repondre`
cherche la racine (`fil::racine_de_reponse`, cache du salon puis l'événement
seul) et envoie `rel_type: m.thread`, `is_falling_back: false`,
`m.in_reply_to` sur la cible. Tauri en profite aussi : ses réponses à un
message de fil restent dans le fil.

## Moteur (`sion-matrix`)

- `Message.thread` (`DansFil`) : racine, son auteur et son texte quand elle
  est chargée, et `falling_back` (`is_falling_back`). Un repli n'est pas une
  vraie réponse : `reply_to` reste rempli pour Tauri, GPUI ne le cite pas.
- `Message.thread_summary` (`ResumeFil`) sur le départ : nombre de réponses
  chargées, participants du plus récent au plus ancien, dernière réponse.
  Calculé avant le plafond de 500 messages ; une réponse plus ancienne que le
  fil chargé n'est pas comptée.
- Une édition garde la relation d'origine, donc le fil.

## GPUI

- `ui/threads.rs` : nom du fil, résumé, module Fils (liste, fil, saisie),
  filtre des lignes du salon en Fils à part, écho local des envois au fil.
- `PendingMessage.thread` / `Action::Send.thread` : le fil d'un envoi, connu
  à l'envoi, gardé pour un renvoi.
- Aperçus `parity-threads`, `parity-threads-en`, `parity-threads-separate`,
  et le réglage dans `parity-settings`, vérifiés par
  `build-scripts/check-gpui-threads.py`.

## Étapes suivantes

1. Non-lus et notifications par fil (accusés de lecture par fil), badge
   « Suivi », onglets Suivis / Non lus de la liste.
2. « Envoyer aussi dans le salon » depuis la saisie du fil, pièces jointes et
   réactions dans le module Fils.
3. Fenêtre étroite (moins de 900 px) : le fil remplace la conversation.
