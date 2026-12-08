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

Le défaut reste Conversation : rien n'y est caché. Fils à part s'appuie sur
le suivi et les non-lus par fil (plus bas) pour qu'une réponse dans un vieux
fil ne passe pas inaperçue.

## Module Fils

Bouton de l'en-tête du salon, dans les deux affichages. C'est un module comme
les épinglés : il se place dans une zone et se règle dans la Disposition.

- Liste des fils des messages chargés, le plus récemment actif en haut ; un
  fil dont le départ n'est pas chargé y figure par ses réponses.
- Un fil ouvert : départ, « N réponses », réponses, et sa saisie
  « Répondre dans le fil… ». La flèche revient à la liste.
- Onglets **Tous / Suivis / Non lus** ; chaque fil porte sa pastille :
  « @ toi » (mention non lue), « N nouvelles », ou « Suivi ».
- Un fil ouvert : bouton **Suivre / Suivi** dans son en-tête ; images,
  fichiers (clic : aperçu) et réactions comme dans le salon, avec un bouton
  de réaction par message.
- La saisie envoie au fil sans viser de réponse
  (`CoeurMatrix::envoyer_dans_fil_transaction`) : `is_falling_back: true`,
  la dernière réponse du fil (ou le départ) citée pour les clients sans fils.
- Le trombone joint des fichiers au fil
  (`CoeurMatrix::envoyer_fichier_dans_fil_transaction`) : même limite de
  taille que la saisie du salon, dimensions lues pour une image. Une ligne
  « Envoi… » par fichier jusqu'à la fin de l'envoi.
- En Fils à part, la case **Envoyer aussi dans le salon** (décochée après
  chaque envoi).
- Fenêtre étroite (moins de 1100 px, `layout::NARROW_WIDTH`) : un fil ouvert
  depuis un module placé à gauche ou à droite couvre toute la conversation ;
  la flèche ferme le fil et le module, et ramène au salon.

## Suivi et non-lus

On suit un fil qu'on a lancé, où l'on a répondu ou été mentionné ; « Suivre »
et « Ne plus suivre » l'emportent (`thread_follow`). Chaque fil a son repère
de lecture (`thread_read_markers`, départ → heure du dernier message lu),
avancé quand le fil est affiché. Un fil vu pour la première fois part du
repère de son salon ; passer de Conversation à Fils à part aligne tous les
fils sur le repère de leur salon.

- **Conversation** : lire le salon lit ses fils (repère = le plus récent des
  deux). Les compteurs du salon ne changent pas.
- **Fils à part** : une réponse de fil compte dans les non-lus du salon
  seulement si son fil est suivi et qu'elle est plus récente que le repère du
  fil ; une réponse « aussi dans le salon » compte comme un message du salon.
  Le bouton Fils de l'en-tête porte un point quand un fil suivi du salon a du
  nouveau.
- **Notifications** : une réponse dans un fil suivi notifie comme une réponse
  à soi ; la citation de repli d'un fil non suivi n'en est pas une.

Repères et suivi sont locaux à GPUI (préférences), comme les non-lus des
salons : ils ne passent pas par les accusés de lecture Matrix par fil.

## Envoyer aussi dans le salon

Une réponse de fil marquée `"com.sion.thread.also_in_room": true` (clé Sion,
à côté de `m.relates_to`) reste une réponse du fil pour tout le monde. Les
clients Sion en Fils à part l'affichent aussi dans le salon, avec le nom de
son fil ; Element et les autres l'ignorent et la gardent dans le fil.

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
- `DansFil.also_in_room` : marqueur « aussi dans le salon »
  (`envoi::AUSSI_DANS_LE_SALON`), absent du JSON quand il est faux.
- `envoi::lier_au_fil` pose la relation `m.thread` (et le marqueur) sur un
  texte (`reponse_fil`) comme sur un média téléversé.
- Une édition garde la relation d'origine, donc le fil.

## GPUI

- `ui/threads.rs` : nom du fil, résumé, module Fils (liste, onglets, fil,
  saisie, fichiers), activité d'un fil (`thread_activity` : suivi, non lues,
  mention), filtre des lignes du salon en Fils à part, écho local des envois
  au fil, fil en plein espace en fenêtre étroite.
- `ui/unread.rs::compter_fils` : non-lus des salons selon l'affichage.
- `PendingMessage.thread` / `.also_in_room`, `Action::Send.thread` /
  `.also_in_room` : le fil d'un envoi, connu à l'envoi, gardé pour un renvoi.
  `Action::SendThreadFile` : un fichier envoyé au fil.
- Aperçus `parity-threads`, `parity-threads-en`, `parity-threads-separate`,
  et le réglage dans `parity-settings`, vérifiés par
  `build-scripts/check-gpui-threads.py`.

## Limites

- Les fils, leurs résumés et leurs non-lus ne portent que sur les messages
  chargés du salon : une réponse plus ancienne que le fil chargé n'est pas
  vue.
- Les repères de lecture des fils restent sur la machine (pas d'accusés de
  lecture Matrix par fil).
- Tauri n'affiche pas les fils : il voit les réponses dans le salon, avec la
  citation de repli.
