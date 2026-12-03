# Sion 2.1.0-beta.2

Deuxième beta de la 2.1 : le nouveau client ordinateur gagne l'éditeur de
mèmes visuel, l'état d'envoi des messages et environ 180 Mo de mémoire en
moins sous Linux. Les moteurs passent à matrix-sdk 0.20 et LiveKit 0.12.1,
communs au client ordinateur et à Android.

## Téléchargements

| Système | Fichier | Installation |
|---|---|---|
| Windows x64 | `Sion.Client_2.1.0-beta.2_x64-setup.exe` | installeur, sans droits administrateur |
| Linux x86_64 | `Sion_Client-2.1.0-beta.2-x86_64.AppImage` | rendre exécutable, puis lancer |
| Android arm64 | `.apk` | s'installe par-dessus la 2.0 et la 2.1.0-beta.1 |

Depuis la 2.1.0-beta.1, Sion propose cette version dans sa bannière de mise
à jour et dans Paramètres → Avancé → Mises à jour (« Installer et
relancer »), si « Recevoir les mises à jour expérimentales » est activé.
Rien ne s'installe sans ce clic. Le client 2.0 la propose aussi en canal
bêta, comme la beta 1.

## Client ordinateur

### Discussion

- **État d'envoi** : un message en cours d'envoi apparaît tout de suite dans
  le fil, estompé, avec une roue à côté de l'heure ; une coche la remplace
  quand le serveur l'a reçu. En cas d'échec, « Non envoyé · Réessayer ·
  Copier » s'affiche sous la bulle.
- **Historique des conversations courtes** : une conversation privée qui ne
  montrait que le dernier message (un poke par exemple) remonte d'elle-même
  les messages précédents.
- **Blocs de code colorés** selon leur langage.
- **Pièce jointe trop lourde** : Sion propose de la compresser au lieu de
  refuser l'envoi.

### Mèmes et boards

- **Découpage visuel des mèmes**, comme pour les sons : bande d'images de la
  vidéo, vidéo lue pendant le choix de l'extrait, bornes modifiables.
- **Liens téléchargés dès qu'ils sont collés**, pour les sons comme pour les
  mèmes. Pour un mème, les qualités disponibles s'affichent à la place du
  choix du navigateur.
- **Échecs de lien expliqués**, avec l'ouverture dans le navigateur ou la
  mise à jour de yt-dlp proposées. Le navigateur d'Instagram se choisit d'un
  clic sur son icône.
- **Un nom est demandé** pour chaque son et chaque mème : il n'est plus
  prérempli.
- Un board ouvert se met à jour quand son salon change ailleurs, et
  supprimer une carte supprime aussi son fichier.

### Interface

- **Boîtes de confirmation revues** : à la bonne taille, lisibles, avec des
  boutons explicites.
- **Écran d'ouverture** pendant la reprise de session, au lieu du formulaire
  de connexion.
- **Paramètres → Avancé** dit ce qui est installé et ce qu'il reste à faire.
- Le bandeau d'erreur s'efface de lui-même après un temps de lecture.
- La roue de couleur d'accent personnalisée reste entière au survol et
  s'ouvre depuis toute sa surface.
- Le client annonce sa version dans les salons, comme le client 2.0.

### Sobriété

- **Environ 180 Mo de mémoire en moins sous Linux** : Sion refuse
  désormais les « pages géantes » transparentes que le noyau imposait à sa
  mémoire (réglage `always` d'Arch, Manjaro, Fedora…).
- Le relevé de diagnostic (`[resources]` dans le journal) détaille la
  mémoire Rust, glibc et anonyme.

### Sous le capot

- GPUI Kit 0.12 et gpui-pre 0.3.15, matrix-sdk 0.20 et ruma 0.18, LiveKit
  0.12.1 et sa pile WebRTC partagée avec Android, Rust 1.100.1.
- Corrections de sécurité des dépendances verrouillées.

## Android

- **Historique des conversations courtes** : la même correction que sur
  ordinateur, une conversation réduite au dernier message remonte les
  précédents.
- Moteurs Matrix (matrix-sdk 0.20) et voix (LiveKit 0.12.1) à jour ;
  Gradle 9.9.3, AGP 9.5.3, androidx.webkit 1.18.0.

## Limites connues

- Les essais vocaux à plusieurs sur le nouveau client restent à élargir :
  signalez tout écart de son, de partage ou de transcription.
- Pas de version macOS.
