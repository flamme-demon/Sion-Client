# Sion 3.0.0-beta.2

Un ordinateur se connecte en scannant un QR code avec le téléphone, la
connexion et l'inscription sont refaites, et l'application Android rattrape
le client ordinateur : accueil, profils, bannière, membres, réunions.

## Téléchargements

| Système | Fichier | Installation |
|---|---|---|
| Windows x64 | `Sion.Client_3.0.0-beta.2_x64-setup.exe` | installeur, sans droits administrateur |
| Linux x86_64 | `Sion_Client-3.0.0-beta.2-x86_64.AppImage` | rendre exécutable, puis lancer |
| Android arm64 | `.apk` | s'installe par-dessus la 2.0 et les betas |

Sion propose cette version dans sa bulle de mise à jour et dans
Paramètres → Mises à jour (« Installer et relancer »), si « Recevoir les
mises à jour expérimentales » est activé. Rien ne s'installe sans ce clic.

## Connecter un ordinateur avec son téléphone

- Sur l'ordinateur, **« Se connecter avec ton téléphone »** affiche un QR
  code. Sur le téléphone : Mon compte → **Connecter un ordinateur**, puis
  scanner, recopier le code affiché et accepter sur la page du serveur.
- L'ordinateur est connecté **et déjà vérifié** : les messages chiffrés sont
  lisibles, sans clé de récupération. Avec deux appareils, l'un garde
  l'accès au compte si l'autre est perdu.
- Le serveur doit le permettre ; sinon, Sion le dit et propose les autres
  façons de se connecter.

## Connexion et inscription

- **Le serveur d'abord** : Sion lui demande comment on y entre et n'affiche
  que ce qui sert (mot de passe, invitation, e-mail, page du serveur, SSO).
  Une inscription fermée est annoncée tout de suite.
- L'identifiant est vérifié pendant la frappe, et les règles du mot de passe
  se cochent au fil de la saisie.
- **« Admettre un compte »** : un admin choisit un ou plusieurs espaces, et
  leurs salons. La personne validée y entre vraiment, même si l'espace est
  sur invitation, et reçoit un message de bienvenue.
- Sur Android, une notification prévient que le compte est validé, même
  Sion fermé.

## Android

- **Bienvenue** : après la validation du compte, trois étapes pour créer sa
  clé de récupération, remplir son profil et rejoindre un espace.
- **Mon compte** est repensé, avec la **bannière** de profil, les appareils
  et sessions, et « Se déconnecter ».
- **Nouvelle carte de profil**, avec message, volume et modération.
- **Liste des membres** : un bouton l'ouvre en haut de chaque salon.
- **Réunions transcrites** : l'icône de document d'un salon vocal ouvre les
  réunions et leur résumé, à lire ou à copier. La transcription et le résumé
  se font toujours sur ordinateur.
- **Photo de profil** : zoom à deux doigts, et la photo validée est bien
  envoyée. Même correction pour les fonds de caméra.

## Client ordinateur

- **Un clic sur l'avatar, le nom ou une mention** dans la discussion ouvre
  le profil de la personne.
- **Import de vidéos** (Instagram, TikTok, Facebook, X) : quand un site
  demande une connexion, Sion propose les profils de ton navigateur et
  retient ton choix par site, sur cet appareil seulement. Il se change dans
  Paramètres → Outils. Firefox 147 est reconnu sous Linux.

### Corrections

- **Partage d'écran avec le son, sous Linux** : les autres ne s'entendent
  plus en écho après une mise à jour de Sion, ou avec un système qui n'est
  pas en anglais.
- **Se déconnecter sous Windows** ramène bien à l'écran de connexion, et
  efface la session.
- **Changer de compte** : le vocal rejoint au démarrage, les brouillons, les
  favoris et les volumes du compte précédent ne passent plus au suivant.
  Même chose sur Android.
- Quand le serveur audio de Linux coupe la connexion de Sion, le son et le
  micro reprennent sans quitter l'appel.

## Limites connues

- Sur Android, Sion n'apparaît pas encore dans le menu « Partager » des
  autres applications (images, vidéos, contacts).
- Sur Android, seules les réunions rejointes depuis un ordinateur avec ce
  compte s'affichent ; celles transcrites avec Sion 2.0 n'apparaissent pas.
- Sous Windows, le client ordinateur n'affiche pas encore de notifications
  système (messages, invitations) : la barre des Espaces reste le seul
  signal d'une invitation.
- join.sionchat.fr ne peut pas montrer l'aperçu d'un salon réservé aux
  membres : la page l'indique et propose de l'ouvrir dans Sion.
- Les fils, leurs résumés et leurs non-lus ne portent que sur les messages
  chargés du salon ; leurs repères de lecture restent sur l'ordinateur.
- Le client Android n'affiche pas encore les fils : il voit les réponses
  dans le salon, avec une citation.
- Pas de version macOS.
