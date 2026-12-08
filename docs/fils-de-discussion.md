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
  ou l'autre ouvre le fil.
- **Fils à part** : comme Element, les réponses quittent le salon ; le départ
  porte une carte de résumé (dernières personnes qui ont répondu, « 4
  réponses · dernière à 09:41 », la pastille « N nouvelles » ou « @ toi », la
  dernière réponse) qui ouvre le fil. Ce résumé est un tiroir collé sous
  la bulle : sa largeur, sa teinte un cran plus sombre, ses couleurs de
  texte ; la bulle perd ses coins du bas. Sous une bulle étroite il se réduit (`threads::summary_card`, d'après la
  largeur prévue de la bulle) : « visages · 4 réponses › » sous 250 px,
  « visage · icône 4 › » sous 150 px (capture de téléphone) ; un point
  signale du nouveau, le détail passe en infobulle.

Le défaut reste Conversation : rien n'y est caché. Fils à part s'appuie sur
le suivi et les non-lus par fil (plus bas) pour qu'une réponse dans un vieux
fil ne passe pas inaperçue.

## Plongée dans un fil

Un fil ouvert prend la place du salon dans la même carte. Le fil arrive en
fondu par la droite ; au retour, le salon revient par la gauche.

- En-tête : flèche de retour, « # Général › Fil de Camille · 4 réponses »
  (le nom du salon ramène aussi au salon), bouton **Suivre / Suivi**.
- Le départ en tête, dans une carte « Départ du fil · date » : le même rendu
  qu'un message du salon (images, vidéo, fichiers, sondage, aperçu de lien,
  réactions, actions, menu), sans son résumé.
- Les réponses avec le rendu du salon : les images qui se suivent forment un
  album (galerie au clic), fichiers, vidéos, réactions, actions au survol,
  menu, modification, renvoi d'un envoi en échec. Une citation cliquée défile
  jusqu'à son message dans le fil ; hors du fil, elle ramène au salon.
  « Nouveau » précède la première réponse d'une autre personne plus récente
  que le repère du fil à l'ouverture.
- La saisie du salon écrit dans le fil (« Répondre dans le fil de Camille… ») :
  texte, pièces jointes, réponses citées. Chaque vue garde son brouillon (le
  salon dans les préférences, les fils en mémoire).
- Une pastille « N nouveaux messages dans Général » signale les messages du
  salon arrivés pendant la lecture ; un clic ramène au salon.
- Retour : flèche, nom du salon, pastille ou Échap (sans modale ni réponse en
  cours). Changer de salon referme le fil.

## Menu Fils

Bouton de l'en-tête du salon, dans les deux affichages. Il ouvre un menu sous
le bouton ; un clic à côté ou Échap le referme.

- Fils des messages chargés, le plus récemment actif en haut ; un fil dont le
  départ n'est pas chargé y figure par ses réponses.
- Onglets **Tous / Suivis / Non lus** ; chaque fil porte sa pastille :
  « @ toi » (mention non lue), « N nouvelles », ou « Suivi ».
- Un clic plonge dans le fil.

## Envoi

- Texte : `CoeurMatrix::envoyer_dans_fil_transaction`, `is_falling_back:
  true`, la dernière réponse du fil (ou le départ) citée pour les clients
  sans fils.
- Pièces jointes de la saisie : `DraftBatch.thread`, envoyées par
  `CoeurMatrix::envoyer_fichier_dans_fil_transaction` (même limite et mêmes
  métadonnées que dans le salon), le texte d'accompagnement au fil aussi.
- Répondre à un message du fil le cite et reste dans le fil ; répondre au
  départ revient à écrire au fil.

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
  fil. Le bouton Fils de l'en-tête porte un point quand un fil suivi du salon
  a du nouveau.
- **Notifications** : une réponse dans un fil suivi notifie comme une réponse
  à soi ; la citation de repli d'un fil non suivi n'en est pas une.
- Écrire dans un fil n'avance pas le repère du salon : il n'a pas été lu.

Repères et suivi sont locaux à GPUI (préférences), comme les non-lus des
salons : ils ne passent pas par les accusés de lecture Matrix par fil.

## Un seul « Répondre »

| Message visé | Conversation | Fils à part | Fil ouvert |
|---|---|---|---|
| Réponse d'un fil, ou départ d'un fil | réponse dans ce fil | ouvre ce fil | citation dans le fil |
| Message ordinaire | citation dans le salon | nouveau fil sur ce message | — |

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
- `envoi::lier_au_fil` pose la relation `m.thread` sur un texte
  (`reponse_fil`) comme sur un média téléversé.
- Une édition garde la relation d'origine, donc le fil.
- Albums (`ui/albums.rs`) : la citation de repli d'une réponse de fil ne
  coupe pas un album ; un album ne mélange jamais un fil et le salon.

## GPUI

- `ui/threads.rs` : nom du fil, carte de résumé, plongée (en-tête, départ,
  réponses, « Nouveau », pastille du salon), menu Fils, activité d'un fil
  (`thread_activity` : suivi, non lues, mention), filtre des lignes du salon
  en Fils à part, brouillons et invite de la saisie, écho local des envois au
  fil.
- `ui/chat.rs` : `render_chat` choisit l'en-tête et la zone des messages
  (salon ou fil), `thread_transition` pose le fondu.
- `ThreadPanel.anchors` : rang de chaque message parmi les enfants de la zone
  du fil (`scroll_to_item` pour une citation) ; `thread_album_of` donne à la
  galerie l'album du fil qui contient l'image.
- `ui/unread.rs::compter_fils` : non-lus des salons selon l'affichage.
- `PendingMessage.thread`, `Action::Send.thread`, `DraftBatch.thread` : le
  fil d'un envoi, connu à l'envoi, gardé pour un renvoi.
- Aperçus `parity-threads`, `parity-threads-en`, `parity-threads-separate`,
  `parity-threads-dive`, `parity-threads-compact` (cartes réduites), et le
  réglage dans `parity-settings`, vérifiés par
  `build-scripts/check-gpui-threads.py`.

## Limites

- Les fils, leurs résumés et leurs non-lus ne portent que sur les messages
  chargés du salon : une réponse plus ancienne que le fil chargé n'est pas
  vue.
- Les repères de lecture des fils restent sur la machine (pas d'accusés de
  lecture Matrix par fil).
- Une pièce jointe en cours d'envoi reste dans la saisie du salon : elle suit
  la vue ouverte jusqu'à la fin de l'envoi.
- Tauri n'affiche pas les fils : il voit les réponses dans le salon, avec la
  citation de repli.
