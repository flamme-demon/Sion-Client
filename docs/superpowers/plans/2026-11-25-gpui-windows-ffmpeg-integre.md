# GPUI Windows : parité de base et FFmpeg intégré — plan d'implémentation

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** un paquet GPUI Windows sans console, avec raccourcis globaux, et un
seul module vidéo par plateforme contenant FFmpeg en statique, construit de
façon identique pour Linux et Windows.

**Architecture:** deux lots indépendants. Lot A touche `sion-gpui` (main,
raccourcis, toolchain). Lot B remplace les sept bibliothèques FFmpeg partagées
(BtbN sous Windows, « lite » partagé sous Linux) par un FFmpeg 9.0.2 lite
**statique**, compilé depuis les sources avec ses tiers, et lié dans
`libsion_video.so` / `sion_video.dll`. `sion_video.dll` est compilé depuis Linux
(`x86_64-pc-windows-gnu`, MinGW) ; la machine Windows ne compile plus que
`sion-gpui.exe` (MSVC).

**Tech Stack:** Rust 1.98.1, gpui, `windows` 0.62, ffmpeg-next 9.0.0 /
ffmpeg-sys-next 9.0.1, MinGW-w64 GCC 16, meson/cmake/nasm, Wine 11 pour la
fumée Windows.

**Spec:** cette conversation (validée par l'utilisateur le 25/11/2026) +
`docs/plan-ffmpeg-unique.md` (lots 9–11) + `docs/parite-partage-ecran.md`.

## Global Constraints

- Tauri est gelé : ne rien modifier sous `src-tauri/` sauf si un fichier est
  compilé par GPUI **et** que le changement est neutre pour Tauri. Le
  `ffmpeg.exe` de Tauri reste tel quel.
- Ne jamais lier `ffmpeg-next` dans le binaire principal `sion-gpui`.
- Aucun appel de programme `ffmpeg`/`ffprobe` (garde
  `no_gpui_site_spawns_ffmpeg_or_ffprobe`).
- Aucun composant GPL ou nonfree ; `--enable-version3 --disable-gpl
  --disable-nonfree --disable-autodetect`.
- Versions de toutes les sources tierces épinglées **avec SHA-256** vérifié
  avant extraction.
- Arbre git sale avec des modifications de l'utilisateur : **aucun commit,
  aucun `git add -A`, `git stash` ni `git checkout` de fichier**. Rapporter les
  fichiers modifiés.
- Ne jamais afficher ni copier une clé ou un secret.

## Review Focus

- Clavier AZERTY : un raccourci enregistré dans GPUI (`ctrl-alt-m`, `f8`,
  `²`…) doit déclencher la même touche physique en global que dans la fenêtre.
- Push-to-talk global sous Windows : le relâchement (touche **ou** modificateur
  requis) doit envoyer `pressed: false` ; sinon le micro reste ouvert.
- Une combinaison déjà prise par une autre application (`RegisterHotKey`
  échoue) doit produire une erreur visible, pas un silence.
- Le module statique ne doit exporter que `sion_video_*` : un `av_*` exporté
  sous Linux entrerait en conflit avec les symboles de LiveKit.
- La DLL MinGW ne doit importer que des DLL système Windows (pas de
  `libstdc++-6.dll`, `libgcc_s_seh-1.dll`, `libwinpthread-1.dll`).

---

## Lot A — parité Windows de `sion-gpui`

### Task A1: pas de console en release Windows

**Files:** Modify `sion-gpui/src/main.rs:1`

- [ ] Ajouter en tête : `#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]`
- [ ] Vérifier qu'aucun chemin n'exige une console (journal = fichier
  `…\sion-gpui\data\logs\sion-gpui.log` ; `eprintln!` devient inerte).
- [ ] `cargo check` Linux vert.

### Task A2: raccourcis globaux Windows

**Files:**
- Create: `sion-gpui/src/shortcuts_windows.rs` (déclaré `#[cfg(windows)] mod shortcuts_windows;` dans `shortcuts.rs`)
- Modify: `sion-gpui/src/shortcuts.rs` (branche `#[cfg(not(target_os = "linux"))]` → Windows), `sion-gpui/Cargo.toml` (feature `Win32_UI_Input_KeyboardAndMouse` du crate `windows`)
- Référence Tauri : `src-tauri/src/win_shortcuts.rs` (fil dédié + `RegisterHotKey` + `MOD_NOREPEAT` + arrêt par `PostThreadMessageW(WM_QUIT)`).

**Interfaces:**
- Consomme : `configure(runtime, events, enabled, bindings: [String; 3])` (ordre `mute`, `deafen`, `push`), `Event::ShortcutsActive(generation, bool)`, `Event::Shortcut { generation, action, pressed }`, `Event::Failed { id: None, message }`, clés i18n existantes `gpui.globalShortcutsError`, `gpui.shortcutsNotAssigned`.
- Produit : `pub(crate) fn keystroke_to_hotkey(spec: &str, layout: HKL) -> Option<(HOT_KEY_MODIFIERS, u32 /*vk*/)>` et `pub(crate) fn spawn(events, generation, bindings) -> u32 /*thread id*/`.

Règles :
- Format stocké = `gpui::Keystroke` (`ctrl-alt-m`, `f8`, `space`). Touches
  nommées → table VK fixe (F1–F24, space, enter, escape, tab, backspace,
  insert, delete, home, end, pageup, pagedown, flèches). Caractère →
  `VkKeyScanExW(ch, GetKeyboardLayout(0))` (dépend de la disposition, comme
  GPUI Windows qui produit `Keystroke.key` à partir du caractère).
- Modificateurs : `ctrl`→`MOD_CONTROL`, `alt`→`MOD_ALT`, `shift`→`MOD_SHIFT`,
  `cmd`/`super`/`win`→`MOD_WIN`, toujours `| MOD_NOREPEAT`.
- `WM_HOTKEY` → `Event::Shortcut{pressed:true}`. Push-to-talk : après
  l'appui, sonder toutes les 15 ms `GetAsyncKeyState(vk)` et les modificateurs
  requis ; dès que l'un est relâché → `pressed:false` (même sémantique que
  `required_modifiers_held`).
- Toutes les combinaisons enregistrées → `ShortcutsActive(generation, true)`.
  Un `RegisterHotKey` en échec → désenregistrer, `ShortcutsActive(false)` et
  `Event::Failed` avec `gpui.shortcutsNotAssigned` + l'action.
- Nouvelle génération ou `enabled=false` → `WM_QUIT` au fil précédent, qui
  désenregistre.
- Supprimer la clé i18n `gpui.ui.global_shortcuts_in_this_version_use_the_linux_portal_window_shortcuts` seulement si plus aucun code ne l'utilise (macOS : garder le message).

Tests (`#[cfg(all(test, windows))]` dans `shortcuts_windows.rs`, exécutés sur la
machine Windows) :
- `named_keys_map_to_fixed_vk` : `f8`→`VK_F8`, `space`→`VK_SPACE`, `f24`→`VK_F24`.
- `modifiers_include_norepeat` : `ctrl-alt-m` → mods `MOD_CONTROL|MOD_ALT|MOD_NOREPEAT`.
- `letter_follows_layout` : sur la disposition active, `keystroke_to_hotkey("a")` == `VkKeyScanExW('a')&0xff`.
- `invalid_spec_is_none` : `""`, `"ctrl-"` → `None`.

### Task A3: toolchain épinglée

**Files:** Create `sion-gpui/rust-toolchain.toml`, `crates/sion-video/rust-toolchain.toml`

```toml
[toolchain]
channel = "1.98.1"
profile = "minimal"
components = ["rustfmt", "clippy"]
targets = ["x86_64-unknown-linux-gnu", "x86_64-pc-windows-msvc", "x86_64-pc-windows-gnu"]
```

Pas de fichier à la racine (Tauri gelé). rustup lit le fichier du **répertoire
courant** : tout script qui compile ces crates doit faire `cd` dans le crate
(pas seulement `--manifest-path`).

### Vérification lot A

- Linux : `cd sion-gpui && cargo test shortcuts` et `cargo clippy` sans nouvel avertissement sur les fichiers touchés.
- Windows (SSH, voir annexe) : synchroniser les fichiers modifiés vers `C:\sg`, `cd C:\sg\sion-gpui; cargo test --release shortcuts_windows` puis `cargo build --release`.

---

## Lot B — FFmpeg intégré (statique) dans le module vidéo

### Task B1: script de build statique unique

**Files:** Create `build-scripts/build-ffmpeg-static.sh` (usage `build-ffmpeg-static.sh linux64|win64`), garder `build-ffmpeg-lite.sh` en redirection vers lui ou le supprimer avec ses références.

- Sources épinglées + SHA-256 : FFmpeg **9.0.2** (`8c3850283eb25fa026482078a04051e0be17347b09ef81a0849bec15a96e002e`), dav1d, libvpx, opus, libwebp (avec sharpyuv), SVT-AV1, aom, openh264 — dernières versions stables, URL officielles, SHA-256 relevé et écrit dans le script.
- Tiers compilés **statiques**, `-fPIC` sous Linux, dans un préfixe privé
  `~/.cache/sion-gpui/ffmpeg-static/<target>/prefix`; aucune dépendance au
  système hors glibc/libm/libpthread/libdl/libstdc++/libgcc (Linux) ou DLL système Windows.
- FFmpeg : mêmes listes de composants que `build-ffmpeg-lite.sh` (décodeurs,
  encodeurs, parseurs, bsf, demuxers, muxers, filtres dont `pad`, protocole
  `file`), `--enable-static --disable-shared --pkg-config-flags=--static`,
  indev `v4l2` (linux64) / `dshow` (win64). win64 : `--target-os=mingw32
  --arch=x86_64 --cross-prefix=x86_64-w64-mingw32-`.
- Cache revalidé sur la ligne de configure (comme l'existant).
- Écrire `FFMPEG-STATIC.txt` (version, configure, versions des tiers, SHA-256).

### Task B2: `sion-video` lié en statique

**Files:** Modify `crates/sion-video/Cargo.toml` (feature `static-ffmpeg = ["ffmpeg-next/static"]`), `crates/sion-video/build.rs`.

- Résolution par pkg-config isolé : `PKG_CONFIG_LIBDIR=<prefix>/lib/pkgconfig`, `PKG_CONFIG_ALLOW_CROSS=1`, sans `FFMPEG_DIR` (sinon ffmpeg-sys-next ne lie pas les tiers).
- win64 : `-static-libgcc -static-libstdc++` et winpthread statique.
- Linux : vérifier `nm -D --defined-only libsion_video.so` = uniquement `sion_video_*` ; `readelf -d` NEEDED ⊂ {libc, libm, libpthread, libdl, libstdc++, libgcc_s, ld-linux}.
- win64 : `x86_64-w64-mingw32-objdump -p sion_video.dll | grep 'DLL Name'` ⊂ DLL système ; exports = `sion_video_*`.

### Task B3: scripts de build et paquets

**Files:** Modify `build-scripts/build-gpui-video.sh` (modes `linux64`/`win64` sur le préfixe statique ; retirer `--lite` partagé et BtbN), `build-scripts/build-gpui-video-win.sh` (devient une simple invocation win64 + `--smoke` Wine), `build-scripts/package-gpui.sh`, `build-scripts/package-gpui.ps1` (paramètre `-VideoModule <chemin de sion_video.dll>` ; plus de `build-gpui-video.ps1` ; **échec** si un `av*`/`sw*` ou programme ffmpeg est présent), `build-scripts/check-ffmpeg-lite.py`, `build-scripts/check-gpui-package.py`, `.github/workflows/ci.yml` (job Linux qui produit `sion_video.dll` + fumée Wine ; job Windows qui le consomme). Supprimer `build-scripts/build-gpui-video.ps1`.

- `sion-gpui-libs/` ne contient plus que le module vidéo + `FFMPEG-LICENSE.txt` + `FFMPEG-STATIC.txt` (et les DLL ASR sous Linux).
- `FFMPEG-LICENSE.txt` : texte LGPL + mention « FFmpeg 9.0.2 lié statiquement dans ce module ; sources et script de build : build-scripts/build-ffmpeg-static.sh ».

### Task B4: preuves

- Linux : `run-gpui.sh --build-only` puis la suite GPUI sous un PATH sans ffmpeg (283 tests attendus au minimum) ; `check-ffmpeg-lite.py` sur le paquet final.
- win64 : `build-gpui-video-win.sh --smoke` sous Wine, PATH sans ffmpeg : sortie identique à l'annexe du lot 9 (check, versions 63.x, info, play, encoders `libsvtav1, libaom-av1, libopenh264, mpeg4 ; aac, libopus`, encode AV1 + H.264 relus).
- Mesurer et rapporter la taille de `libsion_video.so` et `sion_video.dll` (cible ≤ 40 Mo).
- Mettre à jour `docs/plan-ffmpeg-unique.md` (nouveau lot « FFmpeg statique ») avec les mesures brutes.

---

## Lot C — reprise du profil Tauri (session, chiffrement, réglages, fichiers)

Décision utilisateur (25/11) : « on reprend tout ce que l'on peut ». La session
est **déplacée** (pas copiée) : deux clients sur le même appareil Matrix avec
deux bases de chiffrement divergentes cassent l'E2EE.

### Où Tauri range ses données (identifiant `com.sion.client`)

| Donnée | Linux | Windows |
|---|---|---|
| Dossier applicatif (`app_data_dir`) | `$XDG_DATA_HOME/com.sion.client` (`~/.local/share/…`) | `%APPDATA%\com.sion.client` |
| Session moteur Rust | `<app>/matrix-rust/{session.json,magasin/,activite.json}` | idem |
| Secret de la session | trousseau `keyring::Entry::new("com.sion.client", "session-matrix-rust")` (`src-tauri/src/matrix_pont.rs:45`) | idem (Gestionnaire d'identification) |
| localStorage de la WebView | SQLite WebKitGTK `<app>/localstorage/tauri_localhost_0.localstorage`, table `ItemTable(key TEXT, value BLOB UTF-16LE)` (+ `-wal`) | LevelDB WebView2 `%LOCALAPPDATA%\com.sion.client\EBWebView\Default\Local Storage\leveldb` |
| Fonds, fonds caméra | `<app>/fonds/`, `<app>/camera-backgrounds/` | idem |
| Position PiP | `<app>/pip-state.json` | idem |
| Modèles ASR/TTS | `<app>/models`, `<app>/tts-models` (déjà lus par `sion-gpui/src/model_storage.rs`) | idem |

Clés localStorage observées : `sion-settings`, `sion-layout`, `sion-theme`
(objets zustand `{state, version}`), `sion-last-read`, `sion-recent-emojis`,
`sion-headset-action`, `sion-downloaded-files`, `i18nextLng`,
`sion_espace_actif:<mxid>`, `sion_hierarchies:<mxid>` (cache, ignorer),
`sion_auth_credentials_rust`, `sion_last_homeserver`, `sion_last_username`,
`sion.soundboard.hotkeys`. `sion-settings.state` contient notamment :
`muteShortcut`, `deafenShortcut`, périphériques audio/caméra, suppression de
bruit, AGC, écho, seuil micro, sons, partage d'écran (codec, résolution,
images/s, qualité, audio, curseur, source), notifications, aperçus de liens,
GIF, memeboard/soundboard (volumes, vues, compteurs), volumes des
participants, langue et modèle de transcription, TTS.

### Task C1: lecteurs du profil Tauri (`sion-gpui/src/tauri_import/`)

- `locate() -> Option<TauriProfile>` (chemins ci-dessus ; surcharge par
  `SION_TAURI_DATA_DIR` et `SION_TAURI_WEBVIEW_DIR` pour les tests).
- `read_local_storage(&TauriProfile) -> anyhow::Result<BTreeMap<String, String>>` :
  WebKitGTK via SQLite en lecture seule sur une **copie** (base + `-wal` +
  `-shm`) ; WebView2 via un lecteur LevelDB pur Rust sur une **copie** du
  dossier (clé = `_<origine>\0\x01<clé>`, valeur préfixée `0x00` UTF-16LE ou
  `0x01` Latin-1 ; origines `http://tauri.localhost` / `https://tauri.localhost`).
- Tests sur fixtures générées dans le test (SQLite et LevelDB synthétiques),
  jamais sur le profil réel de l'utilisateur.

### Task C2: correspondance des réglages

- Fonction pure `map_tauri(storage: &BTreeMap<String,String>, prefs: &mut Preferences, …) -> ImportReport`
  dans `sion-gpui/src/tauri_import/settings.rs`. Chaque clé Tauri ayant un
  équivalent GPUI est convertie (format des raccourcis Tauri W3C `Ctrl+KeyM`
  → `gpui::Keystroke` `ctrl-m`, périphériques, volumes…), les autres sont
  listées dans `ImportReport.ignored` avec la raison.
- Écrire `docs/reprise-profil-tauri.md` : table clé Tauri → champ GPUI →
  conversion, et liste des clés sans équivalent. Pas de valeur réelle de
  l'utilisateur dans la doc.
- Un test par conversion non triviale (raccourcis AZERTY/F-keys, volumes,
  codecs, langue).

### Task C3: déplacement de la session

- Conditions : profil GPUI sans session ; session Tauri Rust présente ;
  **Tauri fermé** (aucun processus `sion-client`/`Sion` ; sinon message
  « fermez Sion avant la reprise » et rien n'est touché).
- Étapes : copier `matrix-rust/` vers l'emplacement de la session GPUI,
  copier le secret du trousseau Tauri vers l'entrée GPUI (`SystemVault`),
  ouvrir la session **hors ligne** dans GPUI pour vérifier qu'elle se charge,
  puis seulement renommer le dossier Tauri en
  `matrix-rust.repris-par-gpui-<horodatage>` (réversible ; Tauri redemandera
  une connexion). Échec à n'importe quelle étape → tout ce qui a été copié
  côté GPUI est supprimé, Tauri intact.
- Ne jamais afficher, journaliser ou écrire ailleurs le secret.

### Task C4: fichiers et déclenchement

- Copier fonds, fonds caméra, position PiP vers leurs équivalents GPUI ;
  modèles : déjà lus sur place, ne rien dupliquer.
- Déclenchement automatique au premier lancement d'un profil GPUI vierge ;
  bouton « Reprendre depuis Sion (Tauri) » dans Réglages › Avancé pour un
  profil existant (réglages seulement si une session GPUI existe déjà).
- Marqueur `tauri-import.json` (date, ce qui a été repris, clés ignorées)
  pour ne jamais rejouer automatiquement ; bandeau récapitulatif une fois.

### Vérification lot C

- `cargo test tauri_import` vert sous Linux.
- Profil réel : uniquement sur des **copies**, via `SION_GPUI_DATA_DIR`,
  `SION_TAURI_DATA_DIR`, `SION_TAURI_WEBVIEW_DIR` ; **interdiction de se
  connecter au serveur** avec une session copiée (même appareil que Tauri) :
  le test réel s'arrête à l'ouverture hors ligne. Le vrai déplacement sur le
  profil de l'utilisateur se fait seulement avec son accord explicite.
- Windows (LevelDB WebView2 + Gestionnaire d'identification) : même
  vérification sur la machine de test, copies uniquement.

---

## Annexe — machine Windows

`ssh -i ~/.ssh/id_sion_win -o IdentitiesOnly=yes -o BatchMode=yes bubul@192.168.251.216`
(cmd.exe par défaut ; pour PowerShell, encoder le script en UTF-16LE base64 et
utiliser `powershell -NoProfile -EncodedCommand`). Sources dans `C:\sg`
(synchroniser par `tar -cf - <fichiers> | ssh … "tar -xf - -C C:/sg"`). Build
complet : `powershell -ExecutionPolicy Bypass -File C:\sg\build-gpui-win.ps1 >
C:\sg\build-gpui.log 2>&1` (~32 min à froid). Une session SSH n'a pas de
bureau : lancer l'appli par `schtasks /Create /TN X /TR <exe> /SC ONCE /ST 23:59
/IT /F` + `schtasks /Run /TN X`, puis supprimer la tâche.
