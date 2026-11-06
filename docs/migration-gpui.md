# Client GPUI — branche expérimentale

Branche : `feat/gpui-interface`. État au 6 novembre 2026.

Le nouveau client ordinateur se trouve dans `sion-gpui`, workspace Cargo
indépendant, sans Tauri, WRY, WebKit ou moteur JavaScript. Il ne remplace
pas le client installé en production. La parité complète et les essais
vocaux à plusieurs restent à valider.

## Lancement

Binaire de développement compilé sur cette machine :

```sh
./src-tauri/target/debug/sion-gpui
```

Reconstruire puis lancer :

```sh
bash build-scripts/run-gpui.sh
```

Le lanceur utilise un seul travail Cargo et une priorité réduite. Sous Linux
avec une session systemd, toute la compilation est limitée à l'équivalent
d'un cœur, avec un seuil mémoire de 6 Gio et une limite de 12 Gio. Cela
inclut les compilateurs C++ et LLVM. Les variables `SION_BUILD_CPU_QUOTA`,
`SION_BUILD_MEMORY_HIGH` et `SION_BUILD_MEMORY_MAX` ajustent ces limites.

Lorsque la machine est disponible :

```sh
bash build-scripts/run-gpui.sh --release
bash build-scripts/package-gpui.sh
```

Sous Linux, le client nécessite le pilote graphique, ALSA/PipeWire,
un trousseau système et FFmpeg avec `ffprobe` dans PATH. Les imports par
URL utilisent aussi `yt-dlp`. L'archive Linux utilise ces outils installés
par la distribution ; `SION_BUNDLE_FFMPEG=1` inclut en option le FFmpeg
déjà présent dans les ressources du projet. Le portail du
bureau choisit l'écran partagé sous Wayland et confirme les raccourcis
globaux. Le profil est dans `~/.local/share/sion-gpui` ;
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

## Portage réalisé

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
  Portail de raccourcis globaux Linux et maintien de F10 pour parler.
- Notifications natives Linux, modes et aperçu du message, ouverture du
  salon et réponse depuis KDE lorsque le bureau le propose.
- Choix d'une réunion pour consulter, copier ou résumer sa transcription.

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

## Vérifications réalisées

- Compilation de développement GPUI avec voix et inférence locale réussie.
- `cargo check --lib` du client existant réussi après l'extraction des moteurs.
- 18 tests du binaire natif réussis, dont une conversion audio FFmpeg réelle,
  le relâchement du maintien pour parler pendant une connexion et l'arrêt
  des tâches vidéo avec l'appel. 21 tests TTS/résumé réussis après les
  derniers changements ; 6 tests ASR réussis lors de l'extraction.
- Compilation sans les fonctionnalités voix et inférence locale réussie.
- Test Matrix contre un serveur local jetable : deux comptes, salon chiffré,
  échanges et déchiffrement dans les deux sens, réaction, épingle, édition,
  réponse, suppression et déconnexion. Vérification du type
  `m.room.encrypted` sur l'événement brut reçu par le serveur.
- Fenêtre réelle GPUI lancée sous Wayland/Vulkan, connexion manuelle au
  compte ; captures ciblées des vues d'aperçu sous X11.
- Absence de WebKit/WRY/Tauri dans le client GPUI et son édition de liens.
  Aucun gain mémoire comparable à la production n'est encore établi.

Les modes `--preview=workspace`, `login`, `settings`, `audio`, `poll`,
`members`, `light`, `camera`, `models` et `emoji` sont réservés aux builds
de développement. Les aperçus `notifications`, `import-sound`, `import-video`
et `admin` sont aussi disponibles. Ils utilisent des données fictives et
un profil temporaire. Le contrôle visuel reproductible sous XWayland :

```sh
python3 build-scripts/check-gpui-ui.py
```

Les tests natifs peuvent utiliser les mêmes dépendances et limites que le
lanceur, avec la conversion FFmpeg réelle et sans le serveur Matrix jetable :

```sh
bash build-scripts/run-gpui.sh --test -- --include-ignored --skip encrypted_roundtrip_through_the_gpui_backend --test-threads=1
```

Il ne capture que la fenêtre du processus d'aperçu lancé par le script,
puis la ferme avant le scénario suivant. Captures et journaux restent
dans `sion-gpui/artifacts`, ignoré par Git.

## Essais et fonctions restant à valider

Le test vocal avec Picsou dans le Chihuahuatistant est reporté : il était
en réunion. Vérifier émission/réception, sourdine, périphériques, reconnexion,
partage écran/son, caméra, fenêtres détachées et sons entre GPUI et la 2.0.2.
Vérifier ensuite ASR et sessions mixtes, génération locale, récupération
depuis un autre appareil et pièces jointes chiffrées sur le serveur réel.

Les nouveaux parcours QR, notifications système, administration et imports
par URL doivent encore être essayés avec d'autres appareils et le serveur
réel. La découpe audio locale est testée automatiquement. Les mises à jour
automatiques attendent un canal de publication propre au client GPUI ; les
paquets Tauri de production ne doivent pas remplacer ce binaire. Windows
et macOS n'ont pas été vérifiés. Ne pas remplacer la production avant ces essais.

Les modifications Android et de version 2.0.3 présentes avant le chantier
restent séparées des changements GPUI.
