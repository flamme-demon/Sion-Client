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

Le lanceur utilise un seul travail Cargo et une priorité réduite. La
compilation optimisée a été interrompue pendant le diagnostic des saccades
du bureau. Aucune archive optimisée n'est annoncée comme prête.

Lorsque la machine est disponible :

```sh
bash build-scripts/run-gpui.sh --release
bash build-scripts/package-gpui.sh
```

Sous Linux, le client nécessite le pilote graphique, ALSA/PipeWire,
un trousseau système et FFmpeg avec `ffprobe` dans PATH. Le portail du
bureau choisit l'écran partagé sous Wayland et confirme les raccourcis
globaux. Le profil est dans `~/.local/share/sion-gpui` ;
`SION_GPUI_DATA_DIR` permet un profil séparé. Un verrou empêche deux
instances d'ouvrir simultanément ce profil.

La session GPUI utilise un autre dossier et une autre entrée du trousseau
que la production. Les deux applications ne partagent pas leur magasin
Matrix.

## Portage réalisé

- Connexion, inscription par jeton, reprise, déconnexion, profil, appareils,
  vérification SAS, récupération et sauvegarde des clés.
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
  recherche, ajout, édition et suppression.
- ASR local avec armement et événements de session Matrix ; installation
  des modèles ASR, TTS et résumé, voix générées et comptes-rendus locaux.
- Administration par commandes du serveur ; conservation des messages
  et fichiers avec aperçu avant confirmation.
- Thèmes, accent, taille de texte, export/import de préférences sans
  jetons ni brouillons, modules déplaçables et raccourcis clavier.
  Portail de raccourcis globaux Linux et maintien de F10 pour parler.

Les moteurs `sion-matrix`, `sion-native-audio` et `sion-camera-effects`
sont réutilisés. `sion-asr` et `sion-inference` contiennent les moteurs
extraits du client existant, qui conserve de minces adaptateurs Tauri.
Le VAD Silero est inclus dans le binaire ; les gros modèles restent
téléchargés à la demande.

## Vérifications réalisées

- Compilation de développement GPUI avec voix et inférence locale réussie.
- `cargo check --lib` du client existant réussi après l'extraction des moteurs.
- 6 tests du binaire natif, 6 tests ASR et 21 tests TTS/résumé réussis.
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
de développement. Ils utilisent des données fictives et un profil temporaire.

## Essais et fonctions restant à valider

Le test vocal avec Picsou dans le Chihuahuatistant est reporté : il était
en réunion. Vérifier émission/réception, sourdine, périphériques, reconnexion,
partage écran/son, caméra, fenêtres détachées et sons entre GPUI et la 2.0.2.
Vérifier ensuite ASR et sessions mixtes, génération locale, récupération
depuis un autre appareil et pièces jointes chiffrées sur le serveur réel.

La gestion graphique détaillée des comptes serveur, la connexion par QR,
les imports par URL et découpe de médias, les notifications système et les
mises à jour automatiques ne sont pas encore à parité. Windows et macOS
n'ont pas été vérifiés. Ne pas remplacer la production avant ces essais.

Les modifications Android et de version 2.0.3 présentes avant le chantier
restent séparées des changements GPUI.
