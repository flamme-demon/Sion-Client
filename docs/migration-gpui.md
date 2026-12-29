# Client GPUI — branche expérimentale

Branche : `feat/gpui-interface`. État au 9 novembre 2026.

Version de publication prévue : **Sion 2.1.0**, selon la décision utilisateur
du 11 novembre. La 2.0.3 reste une version de correctifs du client Tauri actuel
et de l'application Android ; elle n'intègre pas la migration GPUI.

Le nouveau client ordinateur se trouve dans `sion-gpui`, workspace Cargo
indépendant, sans Tauri, WRY, WebKit ou moteur JavaScript. Il ne remplace
pas le client installé en production. La parité complète et les essais
vocaux à plusieurs restent à valider.

Release applicative de test `d6198e5` : accès admin, carte des fonds et actions
des modèles repris ; mèmes raccordés au décodeur intégré. Une accumulation de
transferts GPU lorsque la fenêtre cesse de dessiner est corrigée et reproduite
sur rendu logiciel isolé ; voir le rapport
[d'incident](incident-gpu-gpui-2026-11-09.md). Le prochain essai nocturne réel reste
nécessaire. Le lecteur directement dans le message est maintenant vérifié en
développement (moteur intégré et repli externe), avec pause/recherche/aperçu,
volume, plein écran et mini ; il est inclus dans cette nouvelle release.
yt-dlp du chat et collage/dépôt de fichiers restent à terminer.

## Lancement

Pour essayer la fluidité, utiliser explicitement la compilation optimisée :

```sh
bash build-scripts/run-gpui.sh --release
```

La commande sans `--release` lance le profil de développement adapté aux
retours fonctionnels : Sion au niveau d'optimisation 1, dépendances au niveau 2,
audio natif au niveau 3, compilation incrémentale et sans LTO. La première
construction de ce profil doit recompiler les bibliothèques ; les petites
modifications suivantes réutilisent ce cache. Sa fluidité et sa mémoire ne
représentent pas exactement celles de la release.
L'application peut rester ouverte pendant une compilation ; fermer puis
relancer l'instance GPUI est nécessaire pour utiliser le nouveau binaire.
Le profil Matrix est conservé.

Le cache dev optimisé a été préparé le 9 novembre : première construction en
17 min 41, puis **7,59 s** pour reconstruire après une petite modification du
journal de démarrage. Ce n'est pas une garantie pour tous les changements.
75 tests et les gestes du lecteur passent dans ce profil ; la fluidité sur
le bureau réel reste à essayer. Le journal normal indique « mode développement ».

Binaire optimisé compilé sur cette machine, prêt pour les essais :

```sh
./sion-gpui/target-release/release/sion-gpui
```

Depuis l'archive Linux extraite, lancer `./lancer.sh` dans le dossier
`sion-gpui`. L'archive se trouve dans
`dist/gpui/sion-gpui-linux-x86_64.tar.gz`, avec son empreinte `.sha256`.
Les releases publient l'AppImage qu'en fait `build-scripts/package-gpui-appimage.sh`
et l'installeur Windows de `build-scripts/package-gpui-installer.sh` (depuis
le zip de `package-gpui.ps1`, avec `makensis`).
Le paquet inclut les bibliothèques ASR nécessaires ; les modèles sont
téléchargés à la demande et FFmpeg reste fourni par le système.

Binaire de développement compilé sur cette machine :

```sh
./src-tauri/target/debug/sion-gpui
```

Reconstruire puis lancer :

```sh
bash build-scripts/run-gpui.sh
```

Le lanceur utilise quatre tâches Cargo et une priorité réduite. Sous Linux
avec une session systemd, toute la compilation est limitée à l'équivalent
d'au maximum quatre cœurs, avec un seuil mémoire de 6 Gio et une limite de 12 Gio. Cela
inclut les compilateurs C++ et LLVM. Les variables `SION_BUILD_CPU_QUOTA`,
`SION_BUILD_JOBS`, `SION_BUILD_MEMORY_HIGH` et `SION_BUILD_MEMORY_MAX` ajustent ces limites.

Reconstruire la version optimisée ou fabriquer l'archive :

```sh
bash build-scripts/run-gpui.sh --release
build-scripts/build-ffmpeg-static.sh linux64   # une fois : FFmpeg 9.0.2 LGPL statique
bash build-scripts/package-gpui.sh
```

Sous Linux, le client nécessite le pilote graphique, ALSA/PipeWire et un
trousseau système. **Aucun FFmpeg système n'est requis pour l'archive** :
`sion-gpui-libs/` porte `libsion_video.so`, qui contient FFmpeg 9.0.2 et ses
tiers (dav1d, vpx, aom, SVT-AV1, OpenH264, opus, webp, sharpyuv) **en
statique** : 34,1 MiB, aucune bibliothèque FFmpeg à côté du module. Le seul
programme externe restant est `yt-dlp`, utilisé par les imports par URL. Le
portail du bureau choisit l'écran partagé sous Wayland et confirme
les raccourcis globaux. Le profil est dans `~/.local/share/sion-gpui` ;
`SION_GPUI_DATA_DIR` permet un profil séparé. Un verrou empêche deux
instances d'ouvrir simultanément ce profil.

Le processus Linux exclut la couche Vulkan de génération d'images LSFGVK
(`DISABLE_LSFGVK=1`). Son injection signalait une erreur de configuration
sur la machine de développement. Cette exclusion concerne uniquement Sion
GPUI ; elle ne modifie ni les réglages des jeux ni ceux du bureau. Cela ne
prouve pas que cette couche causait les saccades observées avant le reboot.

La session GPUI utilise un autre dossier et une autre entrée du trousseau
que la production. Les deux applications ne partagent pas leur magasin
Matrix.

## Fonctions raccordées — parité à terminer

- Connexion, inscription par jeton, reprise, déconnexion, profil, appareils,
  vérification SAS ou QR affiché, récupération et sauvegarde des clés ;
  code QR temporaire pour connecter Sion sur un téléphone.
- Espaces, invitations, découverte, messages directs, salons, membres,
  droits et personnes bloquées.
- Fil natif virtualisé, Markdown sélectionnable, historique, réponses,
  éditions, réactions, épingles, sondages et brouillons persistants.
- Catalogue de 1 914 emojis, recherche et récents ; pièces jointes, images,
  lecteur audio/vidéo FFmpeg et CPAL.
- Voix LiveKit/MatrixRTC, chiffrement, micro, sourdine, périphériques,
  RNNoise, annulation d'écho, caméra et partage d'écran natifs.
- Effets caméra du moteur existant, choix de caméra et fond image/GIF ;
  son système du partage en option avec exclusion des sorties Sion.
- Fenêtres vidéo détachées GPUI ; soundboard et memeboard avec catégories,
  recherche, ajout, édition et suppression. Import local ou par URL,
  découpe, préécoute et publication d'extraits audio/vidéo.
- ASR local avec armement et événements de session Matrix ; installation
  des modèles ASR, TTS et résumé, voix générées et comptes-rendus locaux.
- Administration par commandes du serveur, liste des comptes, admission
  dans l'espace choisi, suspension, réactivation et droits du serveur ;
  conservation des messages
  et fichiers avec aperçu avant confirmation.
- Thèmes, accent, taille de texte, export/import de préférences sans
  jetons ni brouillons, modules déplaçables et raccourcis clavier.
  Raccourcis micro/sourdine/maintien configurables (F8/F9/F10 par défaut),
  disponibles dans la fenêtre et via le portail global Linux après son
  accord. L'activation globale est proposée par défaut lors de la migration
  des anciennes préférences ; F8/F9 réels dans KDE restent à essayer.
- Notifications natives Linux, modes et aperçu du message, ouverture du
  salon et réponse depuis KDE lorsque le bureau le propose.
- Choix d'une réunion pour consulter, copier ou résumer sa transcription.

Les mèmes **au-dessus des autres applications** utilisent maintenant le
même moteur natif que Tauri : couche Wayland overlay, repli X11, hôte Win32.
Les contrôles locaux vidéo/GIF/annulation réussissent sous Wayland et X11,
avec clics traversants vérifiés sous X11. Trois mèmes au plus, dix secondes
par vidéo ; sourdine, désactivation et départ du vocal annulent aussi les
lectures en attente. L’audio passe par la sortie native et sa référence
d’annulation d’écho. Les essais entre participants et sous Windows restent
à effectuer. Les fenêtres vidéo détachées et cet overlay sont distincts.

Les commandes vocales passent par une file unique. Le relâchement de F10,
la sourdine et le départ d'un appel ferment immédiatement la capture
native. Les tâches vidéo sont arrêtées même si la boucle de l'appel est
annulée. Les imports n'exécutent qu'une conversion à la fois ; la lecture
du soundboard est limitée à huit sons et un décodeur FFmpeg.

Les moteurs `sion-matrix`, `sion-native-audio` et `sion-camera-effects`
sont réutilisés. `sion-asr` et `sion-inference` contiennent les moteurs
extraits du client existant, qui conserve de minces adaptateurs Tauri.
Le VAD Silero est inclus dans le binaire ; les gros modèles restent
téléchargés à la demande.

## Disposition et apparence natives

Le suivi détaillé du chantier est dans `docs/suivi-gpui.md` dans le dépôt.
Les couleurs Sion Dark, Light et AMOLED et les fontes Roboto/Outfit
proviennent du client Tauri. Les accents Material sont calculés en Rust.
Les réglages proposent aussi l'import/export de thèmes JSON Sion.
Ils s’ouvrent dans un panneau latéral de 280 px à cinq onglets, avec les
cartes, interrupteurs et choix de couleurs repris de Sion. Les éditeurs de
mèmes et de sons ont leur propre modale compacte ; modifier le nom d’un son
conserve son gain. Emoji couleur et catégorie libre/existante sont raccordés.
Le compte s'ouvre au-dessus du profil et a été retiré d'Avancé. Les modèles
ASR, résumé et TTS déjà présents dans le profil Tauri sont détectés en lecture ;
les nouveaux téléchargements et suppressions restent dans le profil GPUI.

La liste des membres utilise des groupes (vocal, en ligne, AFK, hors ligne),
une recherche et des avatars de 36 px. Les listes verticales et les colonnes
horizontales construisent seulement les lignes visibles. Le rail affiche
les occupants au survol ; la souris peut entrer dans cette carte. L'icône du
salon reste au-dessus des avatars, avec le même ordre qu'en mode classique.

La navigation des espaces se place sur les quatre bords. Le menu des salons
se place à gauche ou à droite et passe entre déployé, rail et masqué avec
Ctrl+B. Chaque zone possède sa propre taille. Les cinq modules peuvent
rester ouverts ; les côtés empilent leurs cartes et les bandes du haut/bas
les disposent côte à côte. Les poignées déplacent les modules avec aperçu,
Échap annule, et les menus permettent de choisir le bord ou l'ordre.
Les bords permettent le redimensionnement ; un double-clic rétablit la
valeur par défaut. La disposition et les favoris sont enregistrés.

Chaque module peut recevoir un fond image/GIF/vidéo avec opacité, voile/flou
et ancrage. Les fonds animés restent silencieux, limités à 12 images/s,
continuent quand une autre fenêtre prend le focus et sont libérés lorsque
le module n'est plus affiché. Le partage peut rester intégré ou devenir une carte
flottante déplaçable et redimensionnable, en plus des fenêtres détachées.

## Vérifications réalisées

- Compilation de développement GPUI avec voix et inférence locale réussie.
- Compilation optimisée avec les mêmes fonctionnalités réussie. Archive
  extraite dans un autre dossier, bibliothèques ASR chargées depuis ce
  paquet sans `LD_LIBRARY_PATH`, fenêtre de connexion avec profil temporaire
  vide ouverte puis fermée normalement. Empreinte SHA-256 vérifiée.
- `cargo check --lib` du client existant réussi après l'extraction des moteurs.
- 61 tests natifs réussis, deux intégrations ignorées, dont migration des
  préférences, tailles indépendantes, accents comparés au code Tauri,
  boucle/pause/libération d'un fond animé et annulation des mèmes avant
  la fin d’un téléchargement. Les essais matériels partagent
  l'état audio global et sont exécutés successivement.
- Contrôles isolés des éditeurs : dimensions, validation, nom et maintien
  du gain ; survol du rail, passage dans la carte et fermeture ;
  enregistrement/persistance des raccourcis et relâchement du maintien
  après un modificateur. Détecteur RMS local partagé avec Tauri vérifié.
  Les dix sons standards sont intégrés en PCM ; les tests vérifient leurs
  limites et règles de silence sans jouer de son sur la machine.
- La base précédente avait aussi validé une conversion audio FFmpeg réelle,
  le relâchement du maintien pour parler pendant une connexion et l'arrêt
  des tâches vidéo avec l'appel. 27 tests du moteur partagé réussis, un
  ignoré, dont actifs IA existants et préparation des mèmes (vidéo 60 images/s,
  GIF transparent, limites et nettoyage sur erreur/annulation) ; 6 tests ASR
  réussis lors de l'extraction.
- Deux parcours du vrai bouton Ajouter vérifiés sur affichage privé :
  sélection/analyse simulées, limites, aperçu local centré, emoji/catégorie/gain,
  même fichier pour Tester/Envoyer, relecture des champs avant envoi simulé et
  nettoyage à l'annulation. Aucun son ni envoi Matrix réels dans ces fixtures.
- Compilation sans les fonctionnalités voix et inférence locale réussie.
- Test Matrix contre un serveur local jetable : deux comptes, salon chiffré,
  échanges et déchiffrement dans les deux sens, réaction, épingle, édition,
  réponse, suppression et déconnexion. Vérification du type
  `m.room.encrypted` sur l'événement brut reçu par le serveur.
- Fenêtre réelle GPUI lancée sous Wayland/Vulkan, connexion manuelle au
  compte sur la base précédente ; 25 vues fictives contrôlées sous X11
  pour les changements de disposition/design, avec captures ciblées et
  fermeture sans panique. Les gestes de repli, placement, annulation,
  ordre, navigation, favoris, taille et partage flottant ont été exercés
  avec vérification des préférences enregistrées.
- Absence de WebKit/WRY/Tauri dans le client GPUI et son édition de liens.
  Une session GPUI connectée a été relevée à 269 Mio PSS contre 592 Mio PSS
  dans la capture Tauri 2.0.2 antérieure. Ces activités ne sont pas garanties
  identiques ; cela ne mesure pas encore le vocal et le partage comparables.

Les modes `--preview=workspace`, `login`, `settings`, `audio`, `poll`,
`members`, `light`, `camera`, `models` et `emoji` sont réservés aux builds
de développement. Les aperçus `notifications`, `import-sound`, `import-video`
et `admin` sont aussi disponibles. Ils utilisent des données fictives et
un profil temporaire. Les gestes et captures utilisent un affichage privé
avec Xvfb et un pilote Vulkan logiciel, sans prendre le focus du bureau :

```sh
python3 build-scripts/run-gpui-headless.py -- python3 build-scripts/check-gpui-ui.py
```

Les tests natifs peuvent utiliser les mêmes dépendances et limites que le
lanceur, avec la conversion FFmpeg réelle et sans le serveur Matrix jetable :

```sh
bash build-scripts/run-gpui.sh --test -- --include-ignored --skip encrypted_roundtrip_through_the_gpui_backend --test-threads=1
```

Il ne capture que la fenêtre du processus d'aperçu lancé par le script,
puis la ferme avant le scénario suivant. La série de fidélité a ouvert et
fermé 25 vues sans panique. Les gestes peuvent être revérifiés avec :

```sh
python3 build-scripts/run-gpui-headless.py -- python3 build-scripts/check-gpui-layout.py
```

Les réglages, éditeurs, raccourcis et survol ont aussi leur contrôle isolé :

```sh
python3 build-scripts/run-gpui-headless.py -- python3 build-scripts/check-gpui-controls.py
python3 build-scripts/run-gpui-headless.py -- python3 build-scripts/check-gpui-settings.py
python3 build-scripts/run-gpui-headless.py -- python3 build-scripts/check-gpui-imports.py
```

Captures et journaux restent
dans `sion-gpui/artifacts`, ignoré par Git.

Pour revérifier l'archive après extraction et démarrage avec un profil vide :

```sh
python3 build-scripts/run-gpui-headless.py -- python3 build-scripts/check-gpui-package.py
```

Les mesures `/proc` du paquet précédent, enregistrées à l'ouverture de la
connexion optimisée, étaient d'environ 142 Mio RSS et 57 Mio PSS, sans compte connecté, appel
ou modèle chargé. Ce relevé ne mesure pas le gain face à la production.

## Essais et fonctions restant à valider

Le test vocal avec Picsou dans le Chihuahuatistant est reporté : il était
en réunion. Vérifier émission/réception, sourdine, périphériques, reconnexion,
partage écran/son, caméra, fenêtres détachées et sons entre GPUI et la 2.0.2.
Vérifier ensuite ASR et sessions mixtes, génération locale, récupération
depuis un autre appareil et pièces jointes chiffrées sur le serveur réel.
Écouter les confirmations micro/sourdine, connexions/départs, timeout,
expulsion et poke ; vérifier le cercle de parole local et les autres
participants. Les sons personnalisés sont raccordés, mais leur découpe/gain
visuels et l'import yt-dlp restent à reproduire. Les raccourcis propres à
chaque son/mème, le diagnostic complet et plusieurs formulaires restent en
deçà de la référence 2.0.2 ; la qualité audio doit être essayée en appel réel.

Les nouveaux parcours QR, notifications système, administration et imports
par URL doivent encore être essayés avec d'autres appareils et le serveur
réel. La découpe audio locale est testée automatiquement. Les mises à jour
automatiques attendent un canal de publication propre au client GPUI ; les
paquets Tauri de production ne doivent pas remplacer ce binaire. Windows
et macOS n'ont pas été vérifiés. Ne pas remplacer la production avant ces essais.

Le bouton Ajouter passe maintenant par une préparation locale commune à
Tauri et GPUI : mème 10 s / 3 Mio / côté maximal 480 px, GIF transparent si
possible ou MP4, vignette WebP/JPEG ; son Opus 20 s / 1 Mio. Les bornes
début/fin sont saisissables ; le découpeur visuel à poignées de Tauri reste
à porter. Tester et Envoyer réutilisent le même extrait, avec les champs
relus et la bibliothèque initiale conservée à l'envoi. Les fichiers temporaires
et vignettes sont nettoyés à l'annulation. Les téléchargements URL et l'envoi
réel restent à essayer sur le serveur. La lecture reçue accepte au plus 6 Mio ;
les mèmes existants préparés par Tauri sont compatibles, les fichiers plus
volumineux seront refusés à la lecture.

Les modifications Android et de version 2.0.3 présentes avant le chantier
restent séparées des changements GPUI.
