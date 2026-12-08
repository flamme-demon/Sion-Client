# Fils de discussion (`m.thread`)

Les fils Matrix standards, lisibles par Element et les autres clients à fils.
Les événements sont les mêmes pour tout le monde : seul l'affichage change,
réglé par chaque personne.

## Deux affichages

- **Conversation** (par défaut) : les réponses d'un fil restent dans le salon,
  à leur heure, avec « Fil de Camille » au-dessus de la bulle ; le message de
  départ porte « 4 réponses dans ce fil ». Rien n'est caché.
- **Fils à part** (à venir) : comme Element, un résumé sous le message de
  départ, le fil ouvert dans un panneau à droite, la liste « Fils » du salon.

Le défaut est Conversation tant que les non-lus et notifications par fil
n'existent pas : en Fils à part, une réponse arrivée dans un vieux fil ne se
verrait qu'à son compteur.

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

- `ui/threads.rs` : nom du fil (clic → départ), résumé (clic → dernière
  réponse), indication « Reste dans le fil de … » dans la saisie, écho local
  déjà rangé dans son fil.
- Aperçu `parity-threads` / `parity-threads-en`, vérifié par
  `build-scripts/check-gpui-threads.py`.

## Étapes suivantes

1. Réglage Paramètres → Disposition → Fils de discussion, et mode Fils à part :
   réponses masquées du salon, panneau du fil avec sa saisie (« Envoyer aussi
   dans le salon »), liste « Fils » de l'en-tête, nouveau fil depuis
   « Répondre » sur un message ordinaire.
2. Non-lus et notifications par fil (accusés de lecture par fil), badge
   « Suivi ».
