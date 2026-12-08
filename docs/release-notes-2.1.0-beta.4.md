# Sion 2.1.0-beta.4

Quatrième beta de la 2.1 : le client ordinateur gagne les fils de
discussion Matrix, un centre de téléchargements et des raccourcis pour les
sons et les memes.

## Téléchargements

| Système | Fichier | Installation |
|---|---|---|
| Windows x64 | `Sion.Client_2.1.0-beta.4_x64-setup.exe` | installeur, sans droits administrateur |
| Linux x86_64 | `Sion_Client-2.1.0-beta.4-x86_64.AppImage` | rendre exécutable, puis lancer |
| Android arm64 | `.apk` | s'installe par-dessus la 2.0 et les betas 2.1 |

Sion propose cette version dans sa bannière de mise à jour et dans
Paramètres → Mises à jour (« Installer et relancer »), si « Recevoir les
mises à jour expérimentales » est activé. Rien ne s'installe sans ce clic.

## Client ordinateur

### Fils de discussion

Les fils Matrix standards (`m.thread`), lisibles par Element et les autres
clients à fils.

- **Deux affichages**, au choix dans Paramètres → Disposition → Fils de
  discussion :
  - **Conversation** (par défaut) : les réponses d'un fil restent dans le
    salon, à leur heure, avec le nom du fil au-dessus de la bulle. Rien
    n'est caché.
  - **Fils à part** : comme Element, les réponses quittent le salon ; un
    tiroir sous le message de départ montre qui a répondu, combien, et la
    dernière réponse. Sous une image en portrait ou un texte court, il se
    réduit.
- **Le fil s'ouvre à la place du salon**, en fondu : le message de départ
  en tête, les réponses avec tout ce qu'offre le salon (images en albums,
  galerie, vidéos, fichiers, réactions, réponses, modification), un repère
  « Nouveau » et une pastille quand le salon reçoit des messages pendant la
  lecture. La flèche, le nom du salon ou Échap ramènent au salon.
- **La saisie du salon écrit dans le fil ouvert**, pièces jointes
  comprises ; le salon et chaque fil gardent leur propre brouillon.
- **Bouton Fils** dans l'en-tête du salon : la liste des fils, le plus
  récemment actif en haut, avec les onglets Tous, Suivis et Non lus.
- **Suivi et non-lus par fil** : on suit un fil qu'on a lancé, où l'on a
  répondu ou été mentionné, ou d'un clic sur « Suivre ». En Fils à part,
  seules les réponses des fils suivis comptent dans les non-lus du salon,
  et elles notifient comme une réponse.
- **Un seul « Répondre »** : répondre à un message d'un fil reste dans ce
  fil ; en Fils à part, répondre à un message ordinaire lance un fil.

### Téléchargements

- **Centre de téléchargements** dans la barre des Espaces : la mise à jour
  en attente, les téléchargements en cours et terminés, avec filtres,
  ouvrir, afficher dans le dossier, relancer, annuler et un historique
  conservé.
- « Enregistrer » écrit directement dans Téléchargements/Sion sans rien
  écraser (dossier modifiable dans Paramètres → Stockage) ; « Enregistrer
  sous… » reste dans le clic droit, désormais aussi sur les fichiers.
- Les exports de transcription arrivent dans le même dossier et dans la
  liste.

### Soundboard et Memeboard

- **Raccourci par son et par meme** : clic droit pour l'attribuer, le
  changer ou le retirer ; la touche s'affiche sur la carte. Une touche
  seule, un raccourci de l'application ou une touche de la voix est
  refusé ; une touche déjà prise par un autre son peut être réattribuée.
- **Touches pour couper la Soundboard et la Memeboard** (aucune par
  défaut), confirmées par le son de coupure.
- Les raccourcis sont globaux (portail XDG sous Linux, Windows), comme
  Muet et Sourdine.

### Voix et partage

- **Bandeau quand on est expulsé du vocal** : qui, la raison, et un bouton
  pour se reconnecter.
- Les pointeurs des spectateurs ne s'affichent plus en double sur un
  partage d'écran.

### Interface

- La visionneuse d'images ne déplace plus l'image entre « Ajusté » et
  « 100 % ».

## Client ordinateur et Android

- Répondre à un message d'un fil le garde dans son fil, y compris depuis
  le client Android.

## Limites connues

- Les fils, leurs résumés et leurs non-lus ne portent que sur les messages
  chargés du salon ; leurs repères de lecture restent sur l'ordinateur.
- Le client Android n'affiche pas encore les fils : il voit les réponses
  dans le salon, avec une citation.
- Un compte validé après un redémarrage de Sion ne rouvre pas l'assistant
  d'accueil (clé de récupération) : elle reste à créer dans les Paramètres.
- Le nombre d'utilisateurs connectés n'est pas publié par Continuwuity : la
  tuile de l'Administration affiche « — ».
- Les essais vocaux à plusieurs sur le nouveau client restent à élargir.
- Pas de version macOS.
