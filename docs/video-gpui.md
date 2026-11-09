# Lecture vidéo intégrée GPUI

Branche `feat/gpui-interface`, mise à jour du 9 novembre 2026.

## Choix et compatibilité

Le moteur utilise les bibliothèques FFmpeg via `ffmpeg-next`, dans un module
Rust `cdylib` (`crates/sion-video`). Il est chargé **dans le processus Sion**,
sans processus FFmpeg de lecture ni transport des images par tube. Le module
échange des buffers empruntés par une petite ABI C versionnée ; les allocations
Rust et objets FFmpeg restent du côté qui les possède.

Une liaison directe échoue dans le vrai binaire GPUI/LiveKit : libwebrtc
embarque déjà avformat/avcodec 62 et avutil 60, alors que le SDK local est en
63/63/61. Cette copie ne propose aucun protocole de fichier. Le module est
chargé avec `RTLD_LOCAL | RTLD_NOW | RTLD_DEEPBIND` sur Linux GNU, puis vérifie
les versions majeures des six bibliothèques avant d'inspecter leurs structures.
Les preuves de liaison directe et isolée sont conservées dans
`sion-gpui/artifacts/video-native`.

Le démarrage et le son de notification utilisent encore leurs parcours
existants. Le module concerne les lecteurs de médias, fonds de panneaux et,
depuis le 9 novembre, l'overlay des mèmes GPUI et le lecteur dans le message.
Ce dernier est vérifié en développement et inclus dans la release applicative
`d6198e5` reconstruite le 9 novembre après-midi. La release `006e599` préparée
le matin ne l'incluait pas.
FFmpeg externe reste utile aux conversions, imports, captures et autres
fonctions : ce chantier ne supprime pas cet outil de Sion.

## Lecture et ressources

- Un décodeur vidéo et, si nécessaire, un décodeur audio, sur leurs threads de
  travail. Un thread de décodage par contexte FFmpeg et un thread de filtrage.
- Cadence limitée **avant** redimensionnement/flou : 12 images/s et 1024×576 au
  plus pour les fonds ; 30 images/s et 1280×720 pour les lecteurs.
- Une seule image en attente, notifications regroupées ; le thread attend
  l'horloge ou la pause avant de livrer l'image et abandonne les images en retard.
- PCM stéréo 48 kHz vers la file bornée du mixeur existant. La lecture en appel
  conserve son routage et l'annulation d'écho ; aucun périphérique n'est ouvert
  par le module. Les décalages initiaux significatifs de piste sont conservés.
- Arrêt transmis au lecteur, aux callbacks et à l'entrée FFmpeg ; contextes
  détruits sur le thread de travail. La reprise/déplacement crée un nouveau
  lecteur avec sa position initiale ; les boucles gardent une horloge continue.
- Les fichiers sont locaux, les protocoles imbriqués sont limités à `file`.

GPUI 0.2.2 ne fournit pas de mise à jour publique des textures vidéo sous Linux.
La copie locale, sous Apache-2.0, ajoute `Window::reuse_image` et un remplacement
des pixels d'une tuile Blade de mêmes dimensions. Cela conserve son allocation
jusqu'à la fermeture du lecteur. Premier affichage, redimensionnement ou moteur
non pris en charge : parcours habituel de remplacement. Les trois fichiers
modifiés sont décrits dans `sion-gpui/vendor/gpui/SION-PATCHES.md`.

**Correction du 9 novembre après incident nocturne :** les pixels en attente
sont désormais regroupés par tuile en CPU, et le staging GPU n'est réservé
qu'au prochain dessin. L'ancienne extension accumulait les transferts lorsqu'une
fenêtre cessait de dessiner : 225 Mio sur 64 images dans la reproduction isolée,
contre une image/3,52 Mio sur 2 000 mises à jour après correction. Suppression,
reprise et pixels vérifiés sur trois séquences. Voir
[le rapport d'incident](incident-gpu-gpui-2026-11-09.md) pour les limites du test
et le relevé mémoire destiné à la prochaine nuit de fonctionnement.

Le décodage actuel reste logiciel, avec pixels BGRA transmis au GPU. Il ne
s'agit pas de décodage matériel ni de zéro copie. Les gains mesurés ci-dessous
ne démontrent pas encore le coût sur la carte graphique du bureau réel.

## Mèmes intégrés le 9 novembre

L'adaptateur GPUI fournit maintenant les images et la bande-son décodées par
le module au cadre natif partagé avec Tauri. File d'une image, annulation par
génération, réservation de trois mèmes avant téléchargement et durée maximale
de dix secondes sont conservées. La cadence originale des GIF est gardée ;
leur petit format est agrandi d'au plus deux fois dans le filtre FFmpeg avant
présentation. Les fondus n'effectuent donc pas de nouveau redimensionnement.
Un GIF peu cadencé devient visible pendant son fondu, sans attendre la deuxième
image. Le PCM stéréo du module est converti en mono pour le mixeur existant.

L'entrée ABI `sion_video_play_vfr_v1` est optionnelle : avec un ancien module,
un module absent/incompatible ou `SION_GPUI_VIDEO_BACKEND=process`, le parcours
externe reste disponible. Tauri garde ce parcours externe partagé. Aucun objet
FFmpeg ne traverse la frontière ABI ni le rendu TinySkia.

Quatre cas X11 isolés passent dans les deux modes : vidéo avec PCM, annulation
à 1,2 s, GIF transparent, GIF à images de 600/800 ms. Vérification de la taille,
des changements de pixels, de la première image après fondu, des clics traversants,
de la fermeture et des durées. En mode intégré, les quatre rapports confirment
`native: true` et aucun enfant FFmpeg/ffprobe observé ; l'audio est seulement
compté, jamais joué. Rapports/captures : `artifacts/memes` et
`artifacts/memes-process-nov9`. Compilation de la bibliothèque Tauri réussie.
Le son en appel et l'overlay Wayland réel restent à essayer sur le compte utilisateur.

## Lecteur dans le message, 9 novembre

La vignette et sa hauteur sont réservées avant téléchargement dans la liste
virtuelle. Une seule session de lecture possède le décodeur, indépendamment du
popup de préécoute. Les changements de taille réelle du chat invalident les
mesures des lignes en conservant l'ancre ; les images vidéo ne les invalident
pas à chaque frame. La texture passe par l'atlas corrigé et est supprimée
à la fermeture.

Pause, recherche à la fin du glissement, aperçu silencieux à 224×126 maximum,
volume/sourdine persistants, plein écran et mini-lecteur 320×280 sont raccordés.
Le survol est différé de 150 ms, quantifié par demi-seconde, limité à un
décodage simultané et une vignette conservée. Les commandes reprennent les
dimensions/réductions du lecteur natif Tauri, avec boutons et jauge adaptés à
la largeur disponible. Espace/flèches/M/F s'appliquent quand la vidéo a le
focus ; la saisie du message conserve ses touches normales.

Les lecteurs démarrent initialement en pause, avec le volume déjà appliqué,
puis sont acceptés par numéro de requête. Fermeture, changement de salon,
déconnexion et retrait de la pièce jointe annulent la session. Les réponses
tardives sont écartées et leur lecteur arrêté. Erreurs de téléchargement et
de décodage restent visibles dans le message, avec reprise possible. Le seek
en pause fournit une première image ; la dernière milliseconde sélectionne
la dernière image de la grille de cadence, y compris sur une source à 1 image/s.
L'horloge de notification s'arrête en fin de lecture.

`build-scripts/check-gpui-inline-video.py --backend native|process`, exécuté
avec `run-gpui-headless.py`, vérifie les deux parcours sur une vidéo locale
muette : pixels, dimensions sans chevauchement, pause/recherche/fin/relecture,
aperçu, volume, plein écran/Échap, petite fenêtre/panneau étroit, mini, clavier,
fermeture/changement de salon, erreurs et résultats périmés. Rapports et
captures dans `artifacts/inline-video-nov9/{native,process}`. Aucun compte ni
périphérique audio n'est utilisé ; le son en appel et les transitions plein
écran sur le bureau Wayland réel restent à confirmer.

## Construction et repli

`bash build-scripts/run-gpui.sh --release` construit et installe d'abord le
module dans `sion-gpui-libs`, puis l'application, successivement sous la limite
de **4 cœurs/4 tâches**, nice 15, MemoryHigh 6G, MemoryMax 12G, IOWeight 10.
Le SDK système `pkg-config` doit fournir avformat, avcodec, avutil, avfilter,
swscale et swresample. Le module chargé exige les versions majeures utilisées
à sa compilation ; les dépendances partagées FFmpeg proviennent du système.

Le lecteur externe est conservé si le module manque, ne se charge pas, ou si
les métadonnées natives ne sont pas prises en charge. Windows/macOS et les
matrices de réflexion/rotation arbitraire gardent aussi ce repli. Pour forcer
ce parcours sur Linux : `SION_GPUI_VIDEO_BACKEND=process`. Pour omettre la
construction du module : `SION_BUILD_NATIVE_VIDEO=0` (ne désactive pas un module
déjà présent au lancement).

L'archive du lot applicatif `006e599`, préparée le 9 novembre, inclut le module
optimisé, le correctif de transferts et les mèmes intégrés. Déplacement,
dépendances, ABI et connexion sur profil vide vérifiés en rendu logiciel isolé.
La reconstruction de l'après-midi `d6198e5` ajoute le lecteur dans le message.

## Vérifications

`build-scripts/check-gpui-native-video.py` compare dans le **vrai binaire avec
le moteur vocal lié**, sans compte ni périphérique : H.264, HEVC, VP9, AV1,
FFV1, déplacement à 500 ms, flou, rotations 90/180/270°, boucles et annulation.
Les empreintes portent sur chaque pixel BGRA, sans le remplissage des lignes.
Le PCM converti est comparé échantillon par échantillon à la référence FFmpeg.

Les gestes GPUI sont vérifiés sur Xvfb/Lavapipe isolés : les pixels changent
pendant la réutilisation des textures, et la fenêtre visible continue d'animer
son fond lorsqu'elle perd le focus. Le test de lecteur vérifie pause/reprise,
boucles et libération du thread. Dernière suite : **75 tests GPUI réussis, 2 ignorés**,
dont l'annulation d'un téléchargement bloqué et l'image initiale d'un seek en
pause avec sourdine déjà appliquée. Compilation sans fonctionnalités par défaut
également réussie. Les comparaisons codec couvrent maintenant la dernière
milliseconde d'une source H.264 et d'une vidéo à 1 image/s.

Comparaison contrôlée finale (`measure-gpui-video.py`, `performance.json`) :
source H.264 1920×1080 à 30 images/s, fond 1024×576 à 12 images/s, sans audio,
binaire de développement et rendu logiciel sur un worker. Les deux parcours
utilisent la même mise à jour des textures et la limitation avant mise à taille.
CPU et PSS incluent **tout l'arbre de processus**. Fenêtre d'échantillonnage
d'environ 8,4 secondes après échauffement :

| Parcours | PSS moyenne | CPU, 100 % = un cœur | Images présentées |
| --- | ---: | ---: | ---: |
| Processus FFmpeg | 340,7 Mio | 111,3 % | 49 |
| Module intégré | 283,6 Mio | 107,2 % | 51 |

Soit environ **57 Mio de moins (-17 %)** et **4 % de CPU de moins** dans ce
scénario. Une première passe conservée dans `performance-first.json` donnait
56 Mio et 7 % de moins : le CPU varie entre les deux passes. La cadence est
limitée par le rendu logiciel de toute l'interface.
Ces valeurs ne sont pas une mesure release sur GPU réel, ni une comparaison
du client Tauri et GPUI au repos. Il reste à confirmer ces bénéfices sur le
bureau réel, les médias habituels et un appel vocal réel.

Le module compilé en release passe la même batterie de pixels/PCM, y compris
cadence originale et GIF variable, dans l'hôte GPUI/LiveKit de développement.
L'application complète est d'abord reconstruite en release le 9 novembre (12 min 38),
avec démarrage/fermeture sur profil vide après déplacement du paquet vérifiés.
La reconstruction de l'après-midi `d6198e5` prend 10 min 14 ; son nouveau
module passe également ces comparaisons et son paquet déplacé s'ouvre sur
profil vide. Les deux parcours graphiques du lecteur passent ensuite avec
le nouveau profil dev optimisé, ainsi que les 75 tests GPUI (2 ignorés).
Cela ne constitue pas une mesure CPU/GPU en appel sur le vrai bureau.
