# Sion 3.0.0

Sion 3.0 a un **nouveau client pour ordinateur**, écrit entièrement en Rust,
sans navigateur intégré : près de quatre fois moins de mémoire que la 2.0 en
appel, avec la même disposition. Cette version apporte aussi les fils de discussion, les
liens d'invitation, une connexion refaite, et une application Android qui
rattrape le client ordinateur.

Ces notes résument ce qui change depuis la **2.0.2**.

## Téléchargements

| Système | Fichier | Installation |
|---|---|---|
| Windows x64 | `Sion.Client_3.0.0_x64-setup.exe` | installeur, sans droits administrateur |
| Linux x86_64 | `Sion_Client-3.0.0-x86_64.AppImage` | rendre exécutable, puis lancer |
| Android arm64 | `Sion_Client-3.0.0-arm64.apk` | s'installe par-dessus la 2.0 et les betas |

Sion propose cette version de lui-même, depuis la 2.0 comme depuis les betas.
Rien ne s'installe sans un clic sur « Installer ».

**Depuis la 2.0 sur ordinateur**, la 3.0 remplace l'ancienne application et
reprend la session, les réglages et les modèles de transcription au premier
lancement. La session est déplacée, pas copiée : rouvrir ensuite la 2.0
demanderait une nouvelle connexion.

Sous Windows, l'installeur n'est pas signé : SmartScreen peut demander une
confirmation (« Informations complémentaires », puis « Exécuter quand même »).

## Nouveau client ordinateur

- **Plus léger** : en appel, environ 215 Mo de mémoire contre 805 pour la 2.0,
  et 13 à 19 % d'un cœur de processeur contre 34 (mesures sous Linux, détail
  dans le README). La mémoire reste stable sur plus d'une journée.
- **Fond animé en pause** quand la fenêtre est réduite ou l'écran verrouillé.
- **Vidéo intégrée** : aucun programme `ffmpeg` à installer.
- **Paramètres et Administration en fenêtres**, avec une recherche dans les
  Paramètres et des cartes de profil pour les membres.
- **Centre de téléchargements** : en cours, terminés et historique, avec un
  dossier au choix.

## Discussion

- **Fils de discussion** Matrix, lisibles aussi par Element, au choix dans le
  salon ou à part, avec suivi et non-lus par fil.
- **État d'envoi** de chaque message, avec « Réessayer » en cas d'échec.
- **Photos prises en portrait avec un téléphone** : elles s'affichent droites,
  dans le fil comme en plein écran.
- Blocs de code colorés, et compression proposée pour une pièce jointe trop
  lourde.
- Un clic sur un avatar, un nom ou une mention ouvre le profil.
- **Les GIF sont de retour** sous Windows et Linux : la recherche manquait dans
  les paquets des betas.

## Connexion et inscription

- **Connecter un ordinateur avec son téléphone** : l'ordinateur affiche un QR
  code, le téléphone le scanne, et l'ordinateur est connecté et déjà vérifié.
- **Le serveur d'abord** : Sion lui demande comment on y entre et n'affiche
  que ce qui sert.
- **Assistant d'accueil** après l'inscription : clé de récupération, profil,
  premiers salons.

## Invitations

- **Liens join.sionchat.fr** : la page montre l'invitation et ouvre Sion, ou
  propose de le télécharger. Sion ouvre aussi les liens `matrix:` et matrix.to.
- **« Inviter quelqu'un sans compte »** crée un lien et un QR code à usage
  unique. Les membres peuvent en demander un aux admins du serveur.
- Une invitation à un Espace se voit dans la barre des Espaces, et un clic
  ouvre sa carte.

## Voix, mèmes et sons

- **Entrer en vocal micro coupé** : le micro n'est plus lu tant qu'il reste
  coupé.
- **Un raccourci par son et par mème**, même quand Sion n'a pas le focus.
- **Découpage visuel** des vidéos avant d'en faire un mème, y compris depuis
  un lien (Instagram, TikTok, Facebook, X).
- Micro et casque retrouvés quand Windows change leur identifiant ; son repris
  quand le serveur audio de Linux coupe la connexion.
- Partage d'écran avec le son sous Linux : plus d'écho pour les autres.
- Transcription : une session commune par appel, avec « Ma voix » pour choisir
  si l'on est transcrit.

## Android

- **Partager vers Sion** : images, vidéos, contacts et liens s'envoient depuis
  le menu « Partager » des autres applications.
- **Accueil, compte, bannière, profils et liste des membres** comme sur
  ordinateur, et connexion d'un ordinateur par QR code.
- **Réunions transcrites et résumés** à lire ou à copier.
- Retour dans le vocal plus rapide, et messages privés qui ne se perdent plus
  dans les notifications « Mentions » et « Minimal ».

## Administration (Continuwuity)

- Vue d'ensemble du serveur, comptes et rôles, salons et Espaces, tokens
  d'invitation.
- **« Admettre un compte »** place la personne dans les espaces et salons
  choisis, avec un message de bienvenue.

## Limites connues

- Sous Windows, pas encore de notifications système (messages, invitations).
- Android n'affiche pas encore les fils : les réponses apparaissent dans le
  salon, avec une citation.
- Sur Android, seules les réunions rejointes depuis un ordinateur avec ce
  compte s'affichent ; celles transcrites avec la 2.0 n'apparaissent pas.
- Les fils et leurs non-lus ne portent que sur les messages chargés du salon.
- join.sionchat.fr ne peut pas montrer l'aperçu d'un salon réservé aux membres.
- Pas de version macOS.
