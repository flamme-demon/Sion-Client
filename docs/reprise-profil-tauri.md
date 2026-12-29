# Reprise du profil Tauri dans Sion GPUI

> Lot C du plan `docs/superpowers/plans/2026-11-25-gpui-windows-ffmpeg-integre.md`.
> Décision utilisateur du 25/11/2026 : « on reprend tout ce que l’on peut ».
> La session Matrix est **déplacée**, jamais copiée : deux clients sur le même
> appareil avec deux bases de chiffrement divergentes cassent l’E2EE.

## Ce qui est repris

| Donnée | Tauri | GPUI après reprise |
|---|---|---|
| Session du moteur Rust | `<app>/matrix-rust/` | `<gpui>/matrix/` (dossier déplacé) |
| Secret de session | `matrix-rust/session.json` `secrets` (le `keyring-core` de Tauri n’a pas de backend enregistré) ou trousseau `com.sion.client` / `session-matrix-rust` pour une ancienne version | coffre `com.sion.gpui.matrix` / `session-<hash du dossier>` ; si le coffre refuse, les `secrets` restent dans le fichier privé (même règle que `Session::enregistrer` du moteur) |
| Réglages | `localStorage` de la WebView | `<gpui>/preferences.json` |
| Fonds de panneaux | `<app>/fonds/` + chemins du layout | `<gpui>/backgrounds/` + chemins réécrits |
| Fonds caméra | `<app>/camera-backgrounds/` + `cameraEffects.backgroundPath` | `<gpui>/camera-backgrounds/` + chemin réécrit |
| Position / taille PiP | `<app>/pip-state.json` | `preferences.layout.pip_origin`, `pip_size`, `pip_large` |
| Modèles ASR/TTS | `<app>/models`, `<app>/tts-models` | **non dupliqués** : `model_storage.rs` les lit déjà sur place |
| Marqueur de reprise | — | `<gpui>/tauri-import.json` |

Identifiant Tauri : `com.sion.client` (`src-tauri/tauri.conf.json`).
Identifiant GPUI : `fr.sion.sion-gpui` via `directories::ProjectDirs`, surchargeable par `SION_GPUI_DATA_DIR`.

### Emplacements exacts

| | Linux | Windows |
|---|---|---|
| Profil Tauri | `$XDG_DATA_HOME/com.sion.client` (`~/.local/share/…`) | `%APPDATA%\com.sion.client` |
| localStorage | `<app>/localstorage/tauri_localhost_0.localstorage` (+ `-wal`, `-shm`) | `%LOCALAPPDATA%\com.sion.client\EBWebView\Default\Local Storage\leveldb` |
| Coffre | `keyring` (Secret Service / KWallet) | Gestionnaire d’identification |

Surcharges réservées aux tests et aux copies :
`SION_TAURI_DATA_DIR` (dossier applicatif), `SION_TAURI_WEBVIEW_DIR` (dossier
qui contient directement le localStorage : `localstorage/` sous Linux,
`leveldb/` sous Windows).

## Lecture du localStorage (C1)

- **WebKitGTK** : SQLite. Le fichier, son `-wal` et son `-shm` sont copiés dans
  un dossier temporaire, puis lus par `rusqlite` (0.40.2, la version déjà tirée
  par `matrix-sdk-sqlite`). Table `ItemTable(key TEXT, value BLOB)`. Les
  valeurs sont de l’UTF-16LE brut, sans préfixe.
- **WebView2** : LevelDB, lu par `rusty-leveldb` 4.0.2 (pur Rust, maintenu,
  aucune dépendance C++ ; compatible Snappy). Le dossier est copié avant
  ouverture : aucun verrou ni écriture sur le profil d’origine.
  Clés `_<origine>\0\x01<clé>` (ou `_<origine>\0<clé>` pour les anciennes
  versions), origines acceptées `http://tauri.localhost`,
  `https://tauri.localhost`, `tauri://localhost`. Valeurs préfixées `0x00`
  (UTF-16LE) ou `0x01` (Latin-1).
- **Secrets** : `sion_auth_credentials*` est filtré **avant** tout décodage de
  valeur. Sur SQLite, les valeurs sont lues clé par clé et la clé secrète n’est
  jamais sélectionnée. Le `session.json` racine du profil Tauri (moteur JS) et
  les autres fichiers de credentials ne sont jamais ouverts.
- Les clés de cache (`sion_hierarchies:*`, `sion-cache-v4`,
  `mxjssdk_*`) sont ignorées.

## Correspondance des réglages (C2)

Fonction pure : `sion-gpui/src/tauri_import/settings.rs::map_tauri`.
Chaque conversion non triviale a un test unitaire.

### `sion-settings` (`{state, version}` Zustand)

| Clé Tauri | Champ GPUI | Conversion |
|---|---|---|
| `mutedSpeakAlert` | `muted_speak_alert` | bool |
| `joinMuted` | `join_muted` | bool |
| `micThreshold` | `mic_threshold` | nombre |
| `muteShortcut` | `mute_shortcut` | W3C `Ctrl+KeyM` → `ctrl-m` ; `F9` → `f9` ; vide = défaut GPUI |
| `deafenShortcut` | `deafen_shortcut` | idem |
| `notificationMode` | `notification_mode` | `all/minimal/mentions` |
| `channelSort` | `channel_sort` | `created/name/activity` |
| `echoCancellation` | `echo_cancellation` | bool |
| `autoGainControl` | `auto_gain_control` | bool |
| `aiNoiseSuppression` | `noise_suppression` | bool |
| `aiNoiseSuppressionMix` | `noise_mix` | 0–1 |
| `audioQuality` | `audio_quality` | `voice/voiceHD/musicStereo` |
| `linkPreviews` | `link_previews` | bool |
| `nativeAudioInputDevice` | `input_device` | identifiant natif (même module audio) |
| `nativeAudioOutputDevice` | `output_device` | identifiant natif |
| `cameraDeviceId` | `camera_device` | identifiant natif (`/dev/video0`, etc.) |
| `cameraEffects` | `camera_settings` | objet JSON identique (`backgroundPath` réécrit en C4) |
| `videoVolume` | `video_volume` | 0–1,5 |
| `ytdlpPath` | `ytdlp_path` | chemin |
| `ttsEnginePath` | `tts_engine` | `Some(path)` si non vide |
| `defaultChannel` | `default_channel` | identifiant de salon |
| `autoJoinVoice` | `auto_join_voice` | bool |
| `enableGifs` | `enable_gifs` | bool |
| `language` | `language` | `""/fr/en` |
| `soundboardEnabled` | `soundboard_enabled` | bool |
| `soundboardVolume` | `sound_volume` | 0–1 |
| `memeboardEnabled` | `memeboard_enabled` | bool |
| `memeboardVolume` | `meme_volume` | 0–1 |
| `memeboardPlayCounts` | `meme_counts` | objet `id → u64` |
| `soundboardPlayCounts` | `sound_counts` | objet `id → u64` |
| `memeboardView` | `board_top[1]` | `top` |
| `memeboardCategory` | `board_categories[1]` | chaîne |
| `soundboardView.mode` | `board_top[0]` | `all/top` |
| `soundboardView.category` | `board_categories[0]` | chaîne |
| `soundboardOpenAtLaunch` | `panels` | ajoute `soundboard` |
| `screenShareAudio` | `share_system_audio` | bool |
| `screenShareCursorOverlay` | `share_cursor_overlay` | bool |
| `screenShareQualityMode` | `share_quality_mode` | `auto/custom` |
| `screenShareResolution` | `share_resolution` | `720p/1080p/1440p` → `720/1080/1440` |
| `screenShareFramerate` | `share_framerate` | `5/15/30/60` |
| `screenShareCodec` | `share_codec` | `auto/av1/h264/vp9/vp8` |
| `screenShareSourceId` | `share_source_index` | `screen:N:0` → `N` |
| `transcribeModel` | `transcription_preset` | `whisper-base/small/medium`, `parakeet-v3` |
| `transcribeLang` | `transcription_language` | `auto/fr/en` |
| `volumesParticipants` | `participant_volumes` | `{volume, coupe}` → `{volume, muted}` |
| `voiceChannelSounds` | `voice_channel_sounds` | bool |
| `muteSoundsWhenDeafened` | `mute_sounds_when_deafened` | bool |
| `experimentalUpdates` | `beta_updates` | bool (préversions proposées par la mise à jour GPUI) |

Conversions de raccourcis : modificateurs `Ctrl/Shift/Alt/Meta` →
`ctrl/shift/alt/cmd`, touches nommées (F1–F24, espace, entrée, échap, tab,
retour arrière, insertion, suppression, début, fin, page haut/bas, flèches)
et `KeyA`/`Digit1`. Les codes physiques sans caractère stable (ponctuation,
pavé numérique) ne sont pas convertis : le défaut GPUI est conservé, avec une
raison dans le compte rendu.

### `sion-layout` (`{state, version}` Zustand)

| Clé Tauri | Champ GPUI | Conversion |
|---|---|---|
| `sidebarWidth` | `layout.sidebar_width` + `sidebar_width` | nombre |
| `sidebarMode` | `layout.sidebar_mode` | `full/rail/hidden` |
| `sidebarSide` | `layout.sidebar_side` | `left/right` |
| `panneaux` | `panels` | `transcript→transcription`, `pinned→pins` |
| `positionsPanneaux` | `panel_positions` | mêmes renommages |
| `largeurPanneau` | `layout.zone_sizes.right` | nombre |
| `largeurPanneauGauche` | `layout.zone_sizes.left` | nombre |
| `hauteurPanneauxBas` | `layout.zone_sizes.bottom` | nombre |
| `hauteurPanneauxHaut` | `layout.zone_sizes.top` | nombre |
| `positionEspaces` | `layout.navigation_position` | zone |
| `shareViewMaxVh` | `layout.share_height_vh` | nombre |
| `shareDock` | `layout.share_floating` | `floating` |
| `shareFloating` | `layout.share_rect` | `{x,y,w,h}` |
| `panelBackgrounds` | `layout.backgrounds` | portées `chat/channels/panneaux`, `path` réécrit en C4 |

`panneau` (panneau actif unique) n’a pas d’équivalent GPUI et est ignoré.

### `sion-theme`

| Clé Tauri | Champ GPUI | Conversion |
|---|---|---|
| `themeId` | `theme_id`, `dark`, `theme_tokens` | `sion-dark/light/amoled` ou `custom-*` ; mode du thème personnalisé |
| `customThemes` | `custom_themes` | id `custom-*`, nom, auteur, mode, tokens `color-*`/`font-family-*` |
| `accent` | `accent_custom` + `accent` | `#rrggbb` → `u32` |

### Autres clés

| Clé Tauri | Champ GPUI | Conversion |
|---|---|---|
| `sion-recent-emojis._usage` | `emoji_counts` | `{count, lastUsed}` → compteur |
| `sion-recent-emojis.recent` | `recent_emojis` | 8 premiers |
| `sion_last_homeserver` | `server` | chaîne brute, http(s) uniquement |
| `sion_espace_actif:<mxid>` | `active_space` | espace du compte Tauri (`sion_last_username`) ; ambiguïté = ignorée |
| `sion.soundboard.hotkeys` | `board_shortcuts` | `{eventId: "Ctrl+Digit1"}` → `ctrl-1`, sons seulement ; touche simple, ponctuation, pavé numérique ou touche déjà prise (voix, autre son) non reprise ; le nom arrive avec la board |

## Clés sans équivalent (et pourquoi)

| Clé | Raison |
|---|---|
| `sion_auth_credentials_rust` | Jeton d’authentification : **jamais lu**, jamais recopié. Le secret utile de la session Rust passe uniquement par le trousseau. |
| `sion-last-read` | Identifiants d’événement Matrix ; GPUI mémorise des horodatages (ms). Une conversion exigerait de résoudre chaque événement. |
| `sion-downloaded-files` | Liste de fichiers déjà ouverts par la WebView Tauri. |
| `sion-headset-action` | Bouton de casque Android, sans équivalent bureau. |
| `sion_last_username` | Préremplissage de connexion ; GPUI n’a pas de champ. Sert seulement à choisir `sion_espace_actif`. |
| `i18nextLng` | Cache de détection ; `sion-settings.language` fait foi. |
| `sion-cache-v4`, `mxjssdk_*`, `sion_hierarchies:*` | Caches reconstruits depuis le serveur. |
| `notifyDM` | GPUI suit `notification_mode`, sans réglage par MP. |
| `sidebarView` | Pas de vue « Messages directs » séparée dans la barre GPUI. |
| `audioInputDevice`, `audioOutputDevice` | Identifiants de périphérique WebView, non portables hors navigateur (les `nativeAudio*` sont repris). |
| `ttsModel` | GPUI choisit le modèle TTS par génération. |
| `voiceSounds` | Extraits avec `start`/`end` : un réencodage serait nécessaire ; les sons par défaut restent. |
| `hiddenCategories` | Masquage local des catégories soundboard, pas de champ GPUI. |
| `ffmpegPath` | Binaire FFmpeg de Tauri ; GPUI lie son module vidéo. |
| `partagesVideoReseauMobile` | Réglage mobile. |

Toute clé inconnue est ajoutée à `ImportReport.ignored` avec
« aucun équivalent GPUI ».

## Fichiers et PiP (C4)

1. Tous les fichiers de `<app>/fonds/` sont copiés dans
   `<gpui>/backgrounds/`, et ceux de `<app>/camera-backgrounds/` dans
   `<gpui>/camera-backgrounds/`. Les fichiers ne sont jamais déplacés.
2. Un fond de panneau référencé hors de ces dossiers (profil importé
   `.sionprofil`) est copié à la demande.
3. Les chemins repris dans `layout.backgrounds` et
   `camera_settings.backgroundPath` sont réécrits vers les copies.
4. Un fichier absent est retiré du réglage (avec une note), jamais laissé
   cassé. Un fichier > 100 Mio n’est pas copié.
5. `pip-state.json` (`x,y,width,height,large`) alimente
   `layout.pip_origin`, `layout.pip_size` et `layout.pip_large`.
6. Les modèles ASR/TTS ne sont pas dupliqués.

## Déclenchement

### Premier lancement d’un profil GPUI vierge

Dans `main.rs`, avant le chargement des préférences :

1. profil vierge = ni `preferences.json` ni `matrix/session.json` ;
2. pas de `tauri-import.json` ;
3. profil Tauri localisable et **aucun processus `sion-client` / `Sion Client.exe`** ;
4. réglages + fichiers, puis session si GPUI n’en a pas ;
5. marqueur écrit, préférences enregistrées, bandeau récapitulatif au premier affichage.

Si Sion (Tauri) tourne, rien n’est touché : la reprise est retentée au
prochain lancement (le profil reste vierge, le marqueur n’est pas écrit).

### Bouton manuel

`Réglages › Avancé › Reprise du profil Tauri › Reprendre depuis Sion (Tauri)`.
Même vérification « Tauri fermé ». La session n’est déplacée que si GPUI n’en
a pas déjà une ; sinon réglages et fichiers seulement. Le compte rendu
s’affiche dans la carte et un `Event::TauriImported` applique immédiatement
les préférences (palette, langue, fonds, disposition).

### Marqueur

`<gpui>/tauri-import.json` contient la date, les clés importées/ignorées avec
leur raison, les compteurs de fichiers et le résultat de session. Il empêche
toute reprise automatique ultérieure et porte l’état « bandeau déjà affiché ».
Aucune valeur de secret ni de jeton n’y figure.

## Déplacement de la session (C3)

Conditions vérifiées avant toute écriture :

- GPUI n’a pas de `matrix/session.json` ;
- Tauri a `matrix-rust/session.json` **et**
  `matrix-rust/magasin/matrix-sdk-crypto.sqlite3` ;
- aucun processus Tauri.

Étapes :

1. suppression d’un éventuel reliquat `<gpui>/matrix.reprise-en-cours`
   (reliquat d’une reprise interrompue : GPUI ne lit que `matrix`, il est donc
   inoffensif, mais on ne copie jamais par-dessus) ;
2. copie récursive `matrix-rust/` → `<gpui>/matrix.reprise-en-cours`
   (liens symboliques ignorés) ;
3. lecture du secret Tauri : d’abord le champ `secrets` de
   `matrix-rust/session.json` (source normale : le `keyring-core` de Tauri n’a
   aucun backend enregistré, donc `Session::enregistrer` laisse les jetons dans
   le fichier 0600), puis, en repli, l’entrée `com.sion.client` /
   `session-matrix-rust` du trousseau. Jamais d’affichage ; le trousseau n’est
   interrogé que si le fichier n’a pas de `secrets` ;
4. vérification **hors ligne** sur le dossier de travail : `session.json`
   complet, magasin présent, `SqliteCryptoStore::open(magasin, phrase_magasin)`
   réussit — aucun appel réseau. Le magasin est ensuite refermé explicitement
   (`CryptoStore::close`) avant tout renommage/suppression ;
5. coffre GPUI (`SystemVault`) :
   - coffre disponible → écriture, relecture vérifiée, puis retrait du champ
     `secrets` de la copie GPUI ;
   - coffre refusé → les `secrets` sont réécrits dans le fichier de session de
     la copie, en privé (0600), et un avertissement sans secret est journalisé.
     C’est la même règle que `Session::enregistrer` du moteur : `Session::charger`
     relit les deux formes ;
6. renommage `<gpui>/matrix.reprise-en-cours` → `<gpui>/matrix` : `matrix`
     n’existe qu’une fois toutes les vérifications passées, donc un échec ne
     laisse jamais un faux dossier de session ;
7. renommage `matrix-rust` → `matrix-rust.repris-par-gpui-<horodatage>`
   (réversible ; Tauri redemandera une connexion).

Échec à n’importe quelle étape : le dossier de travail est supprimé avec des
réessais bornés (20 × 100 ms — sous Windows, SQLite peut garder un fichier
ouvert un court instant après une ouverture ratée) et l’erreur d’origine est
renvoyée. Si la suppression échoue malgré tout, `matrix.reprise-en-cours`
reste en place : il est inoffensif, n’est jamais pris pour une session et sera
supprimé au prochain essai. L’entrée GPUI du coffre est effacée si elle a été
écrite. Le dossier Tauri reste intact.

Si le renommage Tauri (étape 7) échoue après la mise en place de `matrix`,
`matrix` est renommé en arrière vers `matrix.reprise-en-cours` puis supprimé
(à défaut supprimé directement) et l’entrée GPUI du coffre est effacée, pour ne
jamais laisser GPUI démarrer sur une session dont Tauri n’a pas été déplacée.

Le secret Tauri n’est **pas** supprimé du dossier renommé : le renommage reste
ainsi réversible. C’est un point de décision produit (voir plus bas). Sur les
versions actuelles de Tauri, le test de présence du trousseau affiche
`présence=non` puisque `keyring-core` n’a pas de backend ; c’est le fichier
`session.json` qui porte le secret, et il est bien repris.

## Tests

```bash
cd sion-gpui
cargo test tauri_import
```

Vérifications sur copie du profil réel (aucune valeur affichée, aucune
connexion Matrix) :

```bash
SION_TEST_TAURI_DATA=<copie> SION_TEST_TAURI_WEBVIEW=<copie>/localstorage \
  cargo test tauri_import::tests::real_profile -- --nocapture
```

Résultats Linux du 25/11/2026 : 32 tests `tauri_import` verts ; copie réelle
WebKitGTK : 14 clés lues, `sion_auth_credentials_rust` filtré ; 63 réglages
importés ; 6 fichiers (1 fond, 5 fonds caméra) ; PiP `[3772, 356]`.

Windows (LevelDB WebView2 + Gestionnaire d’identification) :

```powershell
$env:SION_TEST_REAL_KEYRING = "1"
$env:SION_TEST_TAURI_DATA = "C:\copie-tauri"
$env:SION_TEST_TAURI_WEBVIEW = "C:\copie-tauri\EBWebView\Default\Local Storage\leveldb"
cargo test tauri_import -- --nocapture
```

Le test `keyring_probe_reads_presence_and_length_only` n’affiche que
`présence=oui` et la longueur du secret, `présence=non`, ou
`trousseau inaccessible : <erreur>` — dans ce dernier cas (Windows par SSH,
`ERROR_NO_SUCH_LOGON_SESSION`) il ne fait plus échouer la suite : la reprise
lit d’abord le fichier de session et n’a pas besoin du trousseau.

Résultats Windows du 25/11/2026 (machine de test, copie `C:\sg\tauri-copie`) :
32 tests `tauri_import` verts, 0 échec ; trousseau inaccessible par SSH
signalé sans échec ; secret réel présent dans la copie (seule sa longueur est
affichée, jamais sa valeur).

## Décisions produit / UX restantes

1. **Secret Tauri conservé après reprise** : le champ `secrets` reste dans
   `matrix-rust.repris-par-gpui-*`, ce qui permet de restaurer le dossier
   renommé mais laisse un jeton en clair 0600. Faut-il l’effacer une fois la
   session GPUI confirmée ?
2. **`sion-last-read`** : accepter de perdre les compteurs de non-lus, ou
   résoudre les identifiants d’événement après la première synchronisation
   (nécessite une connexion, donc hors du périmètre « hors ligne ») ?
3. **Sons personnalisés (`voiceSounds`)** : les extraits `start/end` ne sont
   pas repris. Faut-il les réencoder à l’import (dépend du module vidéo) ?
4. **Position PiP** : coordonnées physiques Tauri copiées telles quelles dans
   GPUI (points logiques). Sur un écran à facteur d’échelle ≠ 1, la position
   peut être décalée ; GPUI la borne ensuite.
5. **Raccourcis de ponctuation** : non convertis faute de disposition connue
   dans une fonction pure. Les reprendre côté interface (avec la disposition
   active) serait possible.
6. **Réimport manuel** : le bouton peut être rejoué et réécrit les réglages
   GPUI existants. Faut-il une confirmation explicite ou un mode « fusion
   seulement si absent » ?
