# Un seul FFmpeg pour Sion GPUI — audit et plan de suppression du programme externe

*Branche `feat/gpui-interface`, audit du 16 novembre 2026. Lecture seule : aucun
code n'a été modifié pour produire ce document.*

## 1. Décision et résumé

**Décision retenue (option B) : un seul FFmpeg, celui que `crates/sion-video`
lie déjà.** Le programme `ffmpeg` et le programme `ffprobe` disparaissent du
client GPUI. Tout ce qu'ils faisaient passe soit par l'ABI existante de
`sion-video` (lecture, information), soit par de nouvelles entrées d'ABI
(audio, caméras, mèmes, remux, conversion), soit par du code Rust sans FFmpeg
(énumération des caméras Linux, politique de taille et de repli).

Le périmètre est **GPUI uniquement**. L'application Tauri (`src-tauri`,
`build-scripts/build-appimage.sh`, `build-scripts/build-windows.ps1`,
`.github/workflows/release.yml`) continue de livrer son propre `ffmpeg` : elle
partage plusieurs fichiers avec GPUI (`camera_capture.rs`, `meme_overlay.rs`,
`meme_prepare.rs`) qu'il ne faut pas casser. La convergence Tauri pourra être
un chantier ultérieur, une fois l'ABI éprouvée côté GPUI.

### Ce que l'audit trouve

- **19 sites d'exécution** de `ffmpeg`/`ffprobe` dans le code compilé par GPUI
  (dont un repli partagé avec Tauri), plus les réglages et les tests, répartis
  en **8 capacités** : lecture vidéo, lecture audio, vignette,
  information média (`ffprobe`), import d'extrait audio, préparation de mème,
  import par URL (`yt-dlp` + fusion + découpe), capture et énumération de
  caméra, conversion vidéo, plus les cartes de réglages et l'auto-test.
- **`ffprobe` est déjà remplaçable sans nouveau code** : `sion_video_info_v1`
  rend exactement les champs utilisés (durée, largeur, hauteur, présence audio).
- **La lecture vidéo et audio est déjà couverte** par `sion_video_play_v1` et
  `sion_audio_play_v1` ; le programme n'est plus qu'un repli Linux et le seul
  chemin Windows.
- **Le point dur est l'encodage** : mème (GIF/WebP/H.264/MPEG-4), conversion
  d'import (AV1/H.264 + AAC), audio Opus. `ffmpeg-next` 9 expose bien
  `format::output`, les encodeurs et les filtres, mais **pas** les contextes
  matériels (`hwcontext`) : l'encodage VAAPI/NVENC/QSV demanderait du FFI brut.
- **Le second point dur est `yt-dlp`** : sans programme `ffmpeg`, il ne peut ni
  fusionner deux flux, ni découper (`--download-sections`). Il faut télécharger
  les flux séparément et les remuxer nous-mêmes.
- **Windows n'est pas un portage, c'est un chantier** : GPUI n'est pas encore
  construit ni testé sur une vraie machine Windows. Le lot 9 a levé les
  obstacles de code : `sion_video.dll` se cross-compile depuis Linux contre le
  lot BtbN, `video_loader::available()` accepte `sion_video.dll` (à côté de
  l'exe ou dans `sion-gpui-libs/`), `build-gpui-video.ps1` /
  `package-gpui.ps1` préparent l'empaquetage et un job CI `windows-latest`
  encode/décode sans programme ffmpeg. Restent à vérifier sur Windows réel :
  le binaire GPUI complet, la webcam physique et le mème (checklist au § 8,
  lot 9). En revanche, l'installeur Tauri Windows **livre déjà** les DLL
  `avcodec-63.dll` et consœurs : le passage à la bibliothèque y réutilise le
  même lot de DLL.

### Points bloquants (à trancher avant les lots concernés)

1. **Découpe `yt-dlp`** (lot 4) : `--download-sections` exige un exécutable
   `ffmpeg`. Sans lui, il faut télécharger la vidéo entière puis couper, ou
   renoncer à la découpe réseau. Voir § 4.7.
2. **Taille** (lot 10) : le lot BtbN `lgpl-shared` pèse **159 Mo** décompressé
   sous Linux (contre 136 Mo pour le binaire statique actuel) et **147,4 Mo**
   sous Windows. Il faut soit l'accepter, soit construire un FFmpeg allégé
   (§ 6.3).
3. **Encodage matériel** (lot 5b) : en processus, un plantage du pilote tue
   Sion. Le matériel doit rester optionnel et borné, ou être abandonné au
   profit du logiciel (SVT-AV1) dans un premier temps.
4. **Tests** (lot 11) : plusieurs tests unitaires génèrent leurs fixtures avec
   le programme `ffmpeg` ; ils doivent être réécrits (§ 8, lot 11).

## 2. État des lieux

### 2.1 Le module `sion-video`

`crates/sion-video` est une `cdylib` qui lie `ffmpeg-next = "=9.0.0"`
(features `format`, `codec`, `filter`, `software-scaling`,
`software-resampling`). Elle est chargée à la demande par
`sion-gpui/src/video_loader.rs` avec `RTLD_LOCAL | RTLD_NOW | RTLD_DEEPBIND`
(0x8) sous Linux GNU, pour empêcher les symboles `av_*` statiques de
`libwebrtc.a` de s'interposer. L'ABI est versionnée (`sion_video_check_v1`,
`sion_video_info_v1`, `sion_video_play_v1`, `sion_audio_play_v1`,
`sion_audio_decode_v1`, `sion_audio_encode_v1`,
`sion_video_play_vfr_v1`, `sion_video_probe_v1` en debug, plus, depuis les
lots 3 à 6, `sion_audio_decode_v1`, `sion_audio_encode_v1`,
`sion_video_remux_v1`, `sion_video_encoders_v1`, `sion_video_encode_v1` et
`sion_video_meme_v1`).

Sous Linux, `libsion_video.so` (555 Ko) déclare :

```
libavutil.so.61  libavformat.so.63  libavfilter.so.12
libswscale.so.10 libswresample.so.7 libavcodec.so.63
RUNPATH: $ORIGIN
```

et se résout aujourd'hui contre les bibliothèques **système** (ffmpeg 9.0.2
d'Arch, ABI `.so.63`). `libavdevice` n'est pas lié.

Conséquence : le paquet GPUI publié (`dist/gpui/sion-gpui-linux-x86_64.tar.gz`,
83 Mo au 9 novembre) **n'est pas autonome pour la vidéo** si la distribution
n'installe pas FFmpeg 9. C'est déjà une fragilité indépendante de ce chantier.

### 2.2 Le programme `ffmpeg` aujourd'hui

`tools::resolve("ffmpeg")` cherche, dans l'ordre : le chemin réglé dans les
préférences (`ffmpeg_path`), puis le nom dans `PATH` et quelques répertoires
connus (`~/.local/bin`, `/usr/bin`, `/opt/homebrew/bin`, etc.). GPUI **ne
regarde pas** `src-tauri/resources/ffmpeg` : le binaire embarqué par Tauri
n'est utilisé que par Tauri (`resolve_ffmpeg`, `src-tauri/src/lib.rs:1943`).
Sur la machine d'audit, `which ffmpeg` donne `~/.local/bin/ffmpeg`
(build BtbN GPL de 129 Mo, nuit du 21/05/2025), tandis que
`src-tauri/resources/ffmpeg` est un BtbN n9.0.2 **LGPL** statique de 136 Mo.

`ffprobe` n'a pas d'entrée propre dans `tools` : `resolve("ffprobe")` dérive le
chemin du `ffmpeg` réglé, sinon retombe sur le nom.

### 2.3 Build et packaging

| Canal | Script | FFmpeg livré ? |
|---|---|---|
| Tauri Linux (AppImage) | `build-scripts/build-appimage.sh` + `fetch-ffmpeg.sh` | Oui : binaire statique BtbN LGPL n9.0, 136 Mo, +~22 Mo compressés |
| Tauri Windows (NSIS/MSI) | `build-scripts/build-windows.ps1`, `release.yml` | Oui : `ffmpeg.exe` + **toutes les DLL** BtbN `win64-lgpl-shared` (≈147 Mo) |
| GPUI Linux (tar.gz) | `build-scripts/package-gpui.sh` | Non par défaut ; `SION_BUNDLE_FFMPEG=1` copie le binaire statique |
| GPUI Windows | **inexistant** | — |

Le build GPUI Linux construit `sion-video` seulement si `pkg-config` trouve
FFmpeg (`run-gpui.sh`), et `package-gpui.sh` copie `sion-gpui-libs/` sans
vérifier que `libsion_video.so` existe. Une machine sans en-têtes FFmpeg
produit donc un paquet silencieusement amputé, qui retombe sur le programme
`système`.

### 2.4 Pourquoi on ne peut pas lier FFmpeg dans le binaire GPUI

`libwebrtc.a` embarque sa propre copie de FFmpeg (1 684 symboles `av_*`, sans
aucun protocole). Un lien direct dans `sion-gpui` fait gagner ces symboles
statiques à l'édition de liens : `libavformat` système se retrouve avec
« 0 protocole(s) en entrée ». C'est la raison d'être de la `cdylib` et de
`RTLD_DEEPBIND`. Cette contrainte ne change pas : **la bibliothèque reste dans
un module séparé**, y compris sous Windows (une DLL a son propre tableau
d'imports, donc l'isolation y est naturelle).

## 3. Inventaire des usages du programme

Chaque ligne est un site réel du code compilé par GPUI. Les fichiers partagés
avec Tauri sont marqués « (partagé) ».

| # | Usage | Commande actuelle (résumée) | Ce qu'elle fait | Remplaçant | Linux | Windows | Risque | Coût |
|---|---|---|---|---|---|---|---|---|
| 1 | Lecteur vidéo, `media.rs:403` + `media.rs:600` | `ffmpeg -threads 1 -filter_threads 1 [-stream_loop -1] [-noaccurate_seek] -ss T -i F -an -vf fps=N:start_time=0,scale=W:H[,gblur=sigma=12] -pix_fmt bgra -f rawvideo pipe:1` | Décode, cadence, redimensionne, floute, boucle, sort du BGRA par tube | `sion_video_play_v1` (existant : `offset_ms`, `max_width/height`, `fps`, `blur`, `looping`) | Déjà utilisé quand la lib est là | Seul chemin aujourd'hui | Moyen : suppression du repli = plus de filet | 1 j |
| 2 | Lecteur audio, `media.rs:478` | `… -ss T -i F -vn -f s16le -ar 48000 -ac 2 pipe:1` | PCM stéréo 48 kHz pour le mixeur | `sion_audio_play_v1` (existant) | Déjà utilisé | Seul chemin | Faible | 0,5 j |
| 3 | Vignette au survol, `media.rs:722` | `ffmpeg -nostdin -v error -threads 1 -filter_threads 1 -protocol_whitelist file -noaccurate_seek -ss T -i F -an -frames:v 1 -vf fps=30:start_time=0,scale=W:H -pix_fmt bgra -f rawvideo pipe:1` | Une image BGRA silencieuse | `sion_video_play_v1` avec rappel qui s'arrête à la 1ʳᵉ image (déjà fait, `media.rs:694`) | OK | OK | Faible | 0,5 j |
| 4 | `ffprobe` lecteur, `media.rs:953` | `ffprobe -v error -show_streams -show_format -of json F` | Durée, dimensions, présence audio | `sion_video_info_v1` (existant) | OK | OK | Faible | 0,5 j |
| 5 | `ffprobe` import, `imports.rs:34` | idem + durée/width/height | Valide et dimensionne l'extrait | `sion_video_info_v1` | OK | OK | Faible | 0,5 j |
| 6 | `ffprobe` brouillon, `composer_backend.rs:329` | `ffprobe -v error -show_format -show_streams -of json` | Valide un fichier déposé | `sion_video_info_v1` | OK | OK | Faible | 0,5 j |
| 7 | `ffprobe` conversion, `chat_video.rs:226` | idem | Durée + dimensions avant calcul du débit | `sion_video_info_v1` | OK | OK | Faible | 0,5 j |
| 8 | Son d'interface, `media.rs:93` | `ffmpeg -hide_banner -loglevel error -nostdin -threads 1 -i F -t 20 -vn -f s16le -ar 48000 -ac 2 pipe:1` | Décode ≤ 20 s en PCM stéréo | `sion_audio_decode_v1` (nouveau, borné en durée) ou `sion_audio_play_v1` + compteur | OK | OK | Faible | 1 j |
| 9 | Import de son (cue), `settings_backend.rs:205` | `ffmpeg -v error -nostdin -threads 1 -i F -t 5 -vn -ac 1 -ar 48000 -f s16le pipe:1` | 5 s mono 48 kHz en PCM | `sion_audio_decode_v1` (mono) | OK | OK | Faible | 0,5 j |
| 10 | Publication TTS, `inference.rs:118` | `ffmpeg -v error -nostdin -y -i F -t 20 -vn -c:a libopus -b:a 64k OUT.ogg` | WAV → Ogg/Opus 64 kbit/s | `sion_audio_encode_v1` (nouveau) | OK | OK | Faible | 1 j |
| 11 | Extrait audio d'import, `imports.rs:207` | `ffmpeg -v error -nostdin -y -threads 1 -ss S -i F -t D -vn -c:a libopus -b:a 64k -ar 48000 -threads 1 OUT.ogg` | Coupe et encode en Opus | `sion_audio_encode_v1` (avec `start_ms`/`duration_ms`) | OK | OK | Faible | 1 j |
| 12 | Préparation de mème, `imports.rs:194` → `sion-inference::meme_prepare` | Jusqu'à 6 passes : palettegen/paletteuse GIF, `libx264` CRF 26/32, `libopenh264` 1800k/900k, `mpeg4` q6/q12, puis vignette `libwebp` 55 ou JPEG q4 | Ramène ≤ 10 s, ≤ 480 px, ≤ 3 Mio, GIF transparent si possible + vignette | `sion_video_meme_v1` (nouveau) | OK | OK | **Élevé** : filtres, alpha GIF, 3 Mio | 4 j |
| 13 | Import URL audio, `imports.rs:182` | `yt-dlp -f bestaudio/best --postprocessor-args ffmpeg:… --download-sections *S-E --force-keyframes-at-cuts --merge-output-format mkv -o source.mkv URL` | Télécharge et découpe via ffmpeg | Deux téléchargements + `sion_video_remux_v1` ; voir § 4.7 | OK | OK | **Élevé** : perte de la découpe réseau | 3 j |
| 14 | Import URL mème, `imports.rs:182` | `yt-dlp -f bestvideo[height<=720]+bestaudio/… --merge-output-format mkv …` | Fusionne vidéo+audio | `sion_video_remux_v1` après deux flux | OK | OK | Moyen | (inclus) |
| 15 | Import vidéo de chat, `chat_video.rs:415` | `yt-dlp … -S res,vcodec:av1,acodec:opus -f bv*[height<=H]+ba/b --ffmpeg-location F --download-sections … --downloader-args ffmpeg_i:-threads 4` | Télécharge, découpe, fusionne en MKV | Idem § 4.7 | OK | OK | **Élevé** | 2 j |
| 16 | Conversion d'import vidéo, `chat_video.rs:266,278,336` | `ffmpeg -encoders`, essais matériels `-frames:v 1 -f null -`, puis `ffmpeg … -c:v av1_vaapi/libsvtav1/libaom-av1/libx264/libopenh264 -b:v Xk -c:a aac -movflags +faststart -progress pipe:1 OUT.mp4` | Ramène sous la limite d'envoi, AV1 de préférence | `sion_video_encoders_v1` + `sion_video_encode_v1` (nouveaux) | OK | OK | **Élevé** : matériel = FFI brut | 4 j |
| 17 | Énumération caméras, `voice.rs:1301,3226` | Linux : `/sys/class/video4linux` + `VIDIOC_QUERYCAP` (pas ffmpeg). Windows/macOS : `ffmpeg -list_devices true -f dshow -i dummy` / `-f avfoundation -i ""` | Liste les caméras | Linux : garder. Windows : `sion_video_cameras_v1` (libavdevice/dshow) | Déjà sans ffmpeg | À faire | Moyen | 1,5 j |
| 18 | Capture caméra, `voice.rs:3251` → `camera_capture.rs:98` | `ffmpeg -f v4l2 [-input_format … -video_size … -framerate …] -i /dev/videoN` (ou `-f dshow -i video=Nom`) `-an -vf scale=1280:720:force_original_aspect_ratio=decrease,pad=…,fps=30 -pix_fmt yuv420p -f rawvideo pipe:1` | Flux I420 1280×720 à 30 im/s | `sion_video_camera_v1` (nouveau, libavdevice) | OK | OK | **Élevé** : latence, débranchement, dshow | 4 j |
| 19 | Repli mème, `memes.rs:189,253` (partagé avec Tauri) | `ffmpeg -loglevel level+info -i F -t 10 -vf scale=…,setsar=1,showinfo=checksum=0 -f rawvideo -pix_fmt rgba -fps_mode passthrough -` + audio mono | Repli quand la lib manque | Supprimer côté GPUI : la lib devient obligatoire | — | — | Faible | 0,5 j |
| 20 | Outillage, `tools.rs:233` | `ffmpeg -version` | Carte « outil disponible » | Supprimer l'outil ffmpeg | — | — | Faible | 0,5 j |
| 21 | Réglages, `ui/advanced_settings.rs:187,565`, `ui/dialogs.rs:627`, `ui/mod.rs:1999`, `config.rs:84` | Chemin `ffmpeg_path` + carte | Réglage utilisateur | Supprimer (garder `yt-dlp`) | — | — | Faible | 0,5 j |
| 22 | Tests, `media.rs:783,854`, `chat_video.rs:603,633,638`, `imports.rs:380`, `meme_prepare` | `ffmpeg -f lavfi … -c:v ffv1` etc. | Fixtures et preuves | Générateur de fixtures par la lib, ou fixtures commitées | À faire | À faire | Moyen | 2 j |

Total : **8 capacités**, **19 sites d'exécution** (+ réglages et tests), environ
**21 à 35 jours** de travail selon
le niveau d'exigence sur le matériel et la taille du paquet.

**Poids, ligne par ligne :** les lignes 1 à 16 n'ajoutent aucun octet — les
bibliothèques `avcodec/avformat/avfilter/swscale/swresample/avutil` sont déjà
liées par `sion-video`. Les lignes 17 et 18 ajoutent `libavdevice`
(+5,5 Mo Linux, +4,8 Mo Windows). Les lignes 19 à 21 retirent le binaire
(−136 Mo Linux, −0,5 Mo Windows) et le programme `ffprobe` (jamais livré).
La ligne 22 ne change pas le paquet livré.

## 4. Remplaçants, capacité par capacité

### 4.1 Information média (`ffprobe`)

`decode::info()` ouvre l'entrée avec `protocol_whitelist=file`, lit la durée du
conteneur (repli sur la durée du flux), les dimensions du meilleur flux vidéo,
applique la rotation et renvoie `duration_ms`, `width`, `height`, `audio`.
C'est **strictement** ce que les quatre appels `ffprobe` consomment.

À prévoir :
- exposer la fonction sans passer par `Decoder` (elle ne dépend pas de la
  lecture) pour les appels synchrones depuis `composer_backend` ;
- conserver le repli « durée du flux » pour les MKV/TS sans durée de conteneur ;
- `sion_video_info_v1` reste **obligatoire** (déjà requis par `Decoder::load`).

Aucun coût de code nouveau : remplacement direct, suppression de 4 sites.

**Fait au lot 1 (16 novembre 2026).** Les quatre sites passent par
`video_loader::info()` (donc `sion_video_info_v1`) : `media.rs` (lecteur),
`imports.rs` (extrait), `chat_video.rs` (conversion) et `composer_backend.rs`
(brouillon). Aucun champ supplémentaire n'a manqué : les quatre appels ne
lisaient que durée, dimensions et présence audio — le codec, le fps et la
rotation n'étaient consommés nulle part, et `decode::info()` applique déjà la
rotation. Aucune entrée `v2` n'a donc été créée. Seule la borne de
`decode::info()` est passée de 8192 à 16384 px (métadonnées seulement ; le
décodage d'images garde sa borne de 8192 dans `graph()`), pour conserver la
borne des appelants. Détail des preuves et tableau des fixtures : § 8, lot 1.

### 4.2 Lecture vidéo et audio

Déjà couvert. `Options { offset_ms, max_width, max_height, fps, blur, looping }`
couvre les six paramètres du processus, y compris `gblur` et
`-stream_loop -1`. `sion_video_play_vfr_v1` couvre les GIF à cadence variable.

Le seul travail est de **rendre la bibliothèque obligatoire** :
- supprimer les branches processus de `Player::start_video`/`start_audio` et de
  `preview_frame` ;
- supprimer `SION_GPUI_VIDEO_BACKEND=process` ;
- supprimer le repli de `memes.rs` (le fichier `meme_overlay.rs` reste pour
  Tauri, mais GPUI ne l'appelle plus) ;
- échouer avec un message explicite si `libsion_video` manque, au lieu de
  retomber silencieusement sur un binaire.

Le fichier partagé `src-tauri/src/meme_overlay.rs` conserve sa fonction
`lire()` et `probe_video` pour Tauri : elles resteront compilées dans GPUI mais
**ne seront plus appelées**. Les supprimer demanderait de dupliquer le fichier
ou d'attendre la migration Tauri ; c'est un ménage à faire au lot 11, pas un
bloqueur.

**Fait au lot 2 (16 novembre 2026).** `Player` exige le module
(`Arc<Decoder>` non optionnel) ; `Player::command`, le champ `children` et les
deux branches processus audio/vidéo sont supprimés. `preview_frame` n'a plus de
repli et ne prend plus `MediaInfo`. `memes.rs` renvoie
`gpui.ui.native_video_module_required` par `Event::Failed` (et dans le JSON de
`--check-meme-overlay`) au lieu d'appeler `Requete::lire`. La variable
`SION_GPUI_VIDEO_BACKEND` disparaît ; `check-gpui-inline-video.py` n'accepte
plus que `--backend native` et `measure-gpui-video.py` ne mesure que le natif.
Détail des preuves : § 8, lot 2.

### 4.3 Audio hors lecture

Deux besoins distincts :

1. **Décoder en PCM borné** : extraits de son (20 s stéréo), cues (5 s mono),
   mème (10 s mono, déjà fait en natif).
2. **Encoder en Opus/Ogg** : TTS (20 s, 64 kbit/s), extrait d'import (≤ 20 s,
   64 kbit/s, 48 kHz).

Nouvelle ABI proposée :

```c
int32_t sion_audio_decode_v1(const char *path,
                             uint64_t offset_ms, uint32_t max_ms,
                             uint32_t channels,      /* 1 ou 2 */
                             uint32_t sample_rate,   /* 48000 */
                             SionAudioCallback cb, SionCancel cancel, void *user,
                             uint8_t *err, size_t cap);

int32_t sion_audio_encode_v1(const char *input, const char *output,
                             const char *codec,       /* "opus" */
                             uint32_t bitrate_kbps,
                             uint64_t start_ms, uint64_t duration_ms,
                             SionCancel cancel, void *user,
                             uint8_t *err, size_t cap);
```

- PCM signé 16 bits entrelacé, 48 kHz ; le rappel prête le tampon le temps de
  l'appel, comme `sion_audio_play_v1`.
- `sion_audio_encode_v1` écrit via un fichier temporaire puis `rename` : jamais
  de sortie partielle visible (le code GPUI supprime déjà en cas d'erreur).
- Refus des chemins non locaux (`protocol_whitelist=file`), comme la lecture.

Les encodeurs `libopus` et `aac` sont présents dans le build LGPL BtbN
(vérifié : `A....D aac`, `A....D libopus`). Le rééchantillonnage passe par
`swresample`.

**Fait au lot 3 (16 novembre 2026).** `sion_audio_decode_v1` et
`sion_audio_encode_v1` sont exportées par `crates/sion-video/src/audio.rs` et
déclarées dans `abi.rs` (types `AudioDecodeFn`/`AudioEncodeFn`, chargées
optionnellement par `video_loader.rs`). Le PCM de décodage est `s16`
entrelacé à 48 kHz, 1 ou 2 canaux ; l'encodage coupe `start_ms`/`duration_ms`,
écrit Ogg/Opus 48 kHz à 64 kbit/s et publie par fichier temporaire + `rename`
(mode 0600). `libopus` recevant `fltp` est refusé par le build : la conversion
se fait dans `swresample`, y compris pour les sources 5.1 (6 canaux conservés
comme le faisait `ffmpeg`). Les quatre sites (`play_clip`, `install_cue`,
`tts-publish`, extrait d'import) passent par le module ; plus aucun `ffmpeg`
audio n'est exécuté. Preuves : § 8, lot 3.

### 4.4 Caméras

**Décision recommandée : `libavdevice` dans `sion-video`.** C'est le seul
choix qui garde **un seul FFmpeg** et **un seul format d'échange** (I420
1280×720) sur Linux et Windows, avec le même comportement qu'aujourd'hui :

- Linux : indev `v4l2`, options `input_format`, `video_size`, `framerate`
  reprises de `sion_camera_effects::linux_camera::mode()` (MJPG, YUYV, NV12,
  YUV420P) ;
- Windows : indev `dshow`, URL `video=<Nom>` ;
- macOS (hors périmètre immédiat) : `avfoundation`.

Vérifications faites :
- `libavdevice` est bien dans le lot BtbN Linux (`video4linux2,v4l2` listé par
  `-devices`) **et** Windows (`strings avdevice-63.dll` contient `dshow` et
  `Alternative name "%s"`) ;
- `ffmpeg-next` 9 a la feature `device` (`ffmpeg-sys-next/avdevice`) et
  `device::input::video()` pour parcourir les indev ; l'énumération fine passe
  par `ffi::avdevice_list_input_sources`, présente dès que la feature est
  active (les bindings incluent `libavdevice/avdevice.h`) ;
- `device::Info` expose `name()` et `description()`.

**Mesure du 16 novembre 2026 :** sur la machine d'audit,
`avdevice_list_input_sources(v4l2)` rend **deux** entrées (`/dev/video0` et
`/dev/video1`) pour une seule webcam UVC C920 : il ne filtre pas le nœud de
métadonnées. La décision de **garder l'énumération sysfs + `VIDIOC_QUERYCAP`
sous Linux** est donc confirmée ; `libavdevice` ne sert qu'à Windows (dshow).

Ce qu'il faut écrire :
- `sion_video_cameras_v1` : JSON `[{id,label,front}]`. Sous Linux, **garder**
  l'énumération sysfs + `VIDIOC_QUERYCAP` actuelle (elle écarte déjà les nœuds
  de métadonnées et n'ouvre pas la caméra) ; sous Windows, dshow via
  `avdevice_list_input_sources`.
- `sion_video_camera_v1` : ouvre l'indev, décode, met à l'échelle avec
  `swscale` vers 1280×720 (letterbox), convertit en I420, appelle le rappel.
  Cadence 30 im/s, une seule image en attente côté appelant (le
  `sion_camera_effects::latest::Latest` existant).
- Annulation : drapeau `cancel` consulté avant chaque lecture ; un
  débranchement remonte une erreur courte (300 caractères, comme aujourd'hui).

**Alternative écartée pour l'instant : `nokhwa`.** Elle ajoute une pile
dépendante de la plateforme (`v4l`, Media Foundation, AVFoundation), ne décode
pas le MJPEG des webcams (il faudrait le faire avec `image`), et change les
libellés de périphériques. Elle ne se justifierait que si `libavdevice`
s'avérait instable ou trop lourd (+5,5 Mo Linux, +4,8 Mo Windows). Elle reste
le plan de repli si le lot caméras échoue.

**Important :** `src-tauri/src/camera_capture.rs` est partagé avec Tauri. Ne pas
le modifier. Créer `sion-gpui/src/camera.rs` (ou `camera_native.rs`) qui reprend
l'API publique `devices()` / `CameraCapture` et branche `voice.rs` dessus. Le
fichier Tauri reste sur son processus.

**Fait au lot 7 (17 novembre 2026).** `crates/sion-video/src/camera.rs` exporte
les deux entrées ; la feature `device` de `ffmpeg-next` est désormais permanente
dans `crates/sion-video/Cargo.toml` (elle ajoute `libavdevice` aux `NEEDED` et
`avdevice` à `sion_video_check_v1`). `sion-gpui/src/camera.rs` remplace
l'inclusion `#[path]` de `src-tauri/src/camera_capture.rs` : mêmes types
`CameraDevice`/`CameraCapture`, mais la liste et le flux viennent du module.
Le fichier Tauri reste intact et n'est plus compilé par GPUI. Détails et
preuves : § 7 (ABI) et § 8, lot 7.

### 4.5 Mèmes

C'est la capacité la plus riche. `meme_prepare` fait, dans l'ordre :

1. sonde la source, borne la durée (300 ms à 10 s) et le début ;
2. si la source est un GIF : `scale` + `split` + `palettegen=reserve_transparent=1:stats_mode=diff`
   + `paletteuse=dither=bayer:alpha_threshold=128`, encode en GIF animé si
   ≤ 3 Mio ;
3. sinon, six passes vidéo : `libx264` CRF 26 puis 32, `libopenh264`
   1800k puis 900k, `mpeg4` q6 puis q12, avec `scale` (480 px puis 360 px),
   `yuv420p`, `-movflags +faststart`, audio `aac 96k`, `vfr` ;
4. vignette du clip produit : `libwebp` qualité 55 (12 im/s, 220 px max) ou
   JPEG q4 en repli ;
5. vérifie dimensions (≤ 480), durée (≤ 10 s + 100 ms) et taille (≤ 3 Mio).

Nouvelle ABI : `sion_video_meme_v1(input, dir, start_ms, duration_ms, limits,
json_out, cap, progress, cancel, err, err_cap)`, qui rend le même JSON que
`PreparedMeme` (`video`, `mime`, `apercu`, `apercu_mime`, `largeur`,
`hauteur`, `duree_ms`, `taille`). La politique (3 Mio, 480 px, 10 s) reste
côté appelant et est passée en paramètres.

Pourquoi une fonction dédiée plutôt que des primitives :
- les six passes et la préférence GIF/alpha sont une règle produit, partagée à
  terme avec Tauri ;
- trois allers-retours ABI (encode, vignette, sonde) coûteraient plus cher en
  code d'orchestration qu'une fonction unique ;
- les filtres `palettegen`/`paletteuse` sont dans `libavfilter` (présents),
  `libwebp` et `mjpeg` aussi.

Codes encodeurs dans le build LGPL : `libx264` **absent** (GPL), `libopenh264`
présent, `mpeg4` présent, `libwebp` présent. La première passe x264 sera donc
simplement sautée par la détection d'encodeur ; le résultat reste ≤ 3 Mio via
OpenH264/MPEG-4, au prix d'une qualité légèrement inférieure sur certains
contenus. À mesurer au lot 6.

**Contraintes d'ouverture mesurées (annexe C.4) :** `libsvtav1`, `libaom-av1`,
`libopenh264`, `mpeg4`, `libwebp`, `gif`, `mjpeg`, `aac` et `libopus`
s'ouvrent tous. Mais l'encodeur `gif` n'accepte **pas** `bgra` (formats
acceptés : `rgb8`, `bgr8`, `rgb4_byte`, `bgr4_byte`, `gray`, `pal8`) : la
chaîne GIF du lot 6 devra insérer un filtre `format`/`paletteuse` vers un
format accepté, et non passer directement du BGRA. `libopus` n'accepte que
`s16` ou `flt` (pas `fltp`) : conversion `swresample` obligatoire au lot 3.

**Fait au lot 6 (17 novembre 2026).** `sion_video_meme_v1` est exportée par
`crates/sion-video/src/meme.rs` (type `MemeFn` dans `abi.rs`, chargement
optionnel par `video_loader.rs`) : `imports.rs` ne résout plus `ffmpeg` et
n'appelle plus `meme_prepare`. La politique de la commande est reproduite pas
à pas — sonde native, début borné à `durée − 100 ms`, durée ramenée entre 300 ms
et 10 s, GIF préféré si la source en est un, passes vidéo 480 px puis 360 px,
vignette, contrôle dimensions/durée/taille — mais la **mécanique** reste dans
le module :

- **GIF** : graphe `scale=…:force_divisible_by=2,split` +
  `palettegen=reserve_transparent=1:stats_mode=diff` +
  `paletteuse=dither=bayer:alpha_threshold=128,format=pal8`, encodeur `gif` sur
  les trames `pal8` (leur palette est celle de `palettegen`, l'alpha binaire est
  conservé). La cadence source est conservée : chaque paquet porte sa durée en
  centisecondes, donc un GIF à 5 im/s reste animé à 5 im/s. Si `libavfilter`
  n'a pas les filtres palette, un quantiseur fixe documenté (cube 6×6×6,
  index 0 transparent) prend le relais ;
- **vidéo** : `libopenh264` 1800 kbit/s à 480 px puis 900 kbit/s à 360 px, puis
  `mpeg4` 1200 kbit/s à 480 px puis 600 kbit/s à 360 px, via
  `sion_video_encode_v1` (échelle, `yuv420p`, audio AAC 96 kbit/s, MP4
  `+faststart`, fichier temporaire + `rename`). `libx264` est absent du build
  LGPL et refusé par l'entrée d'encodage ; AV1 ne fait pas partie de la
  politique du mème. Un encodeur non ouvrable est sauté (c'est le cas
  d'OpenH264 sur le FFmpeg système de la machine d'essai, où le repli effectif
  est MPEG-4) ;
- **vignette** : première image du clip préparé, largeur ≤ 220 px, hauteur
  paire, `swscale` lanczos, WebP fixe `libwebp` qualité 55 (le paquet est une
  image complète écrite telle quelle) ; repli JPEG `mjpeg` (`-q:v 4`). GPUI
  affiche une image fixe de toute façon, et le champ `apercu_mime` reste
  `image/webp` ;
- **sortie** : JSON identique au contrat de `PreparedMeme` (`video`, `mime`,
  `apercu`, `apercu_mime`, `largeur`, `hauteur`, `duree_ms`, `taille`) ;
- **fichiers** : `meme_<horodatage>_<pid>_<série>.gif|mp4` +
  `_apercu.webp|jpg`, créés en 0600, supprimés si une passe échoue ou si
  l'appel est annulé ; rien de partiel n'est rendu ;
- **annulation** : `imports.rs` passe le drapeau du `MediaJob` (nouvelle
  accesseur `MediaJob::cancellation()`), pollé à chaque image et par
  `encode()` ; `CancelOperation` interrompt donc le mème comme il interrompait
  le processus.

Preuves : 9 tests dans `crate::meme` (GIF transparent, 60 im/s, durée courte,
source préservée, ≤ 3 Mio, ≤ 480 px, GIF à faible cadence animé, quantiseur de
repli, bornes/JSON des options, vignettes WebP/JPEG complètes) ; un test GPUI d'ABI réelle
(`video_loader::meme_tests`) prépare un GIF transparent et une vidéo bornée,
relit l'alpha et rejoue les fichiers par le lecteur du même module. Tableau
avant/après et journaux : § 8, lot 6.

### 4.6 Conversion vidéo (imports et envois trop lourds)

Politique côté GPUI (inchangée, elle reste dans `chat_video.rs`) :
`debit_selon_resolution` (900/1800/3200/6000 kbit/s), budget =
`limite × 8 × 0,86 / durée − audio`, audio 96k ou 32k, puis deux essais au
débit `budget` et `budget × 2/3` sur les encodeurs **ouvrables** dans l'ordre
`libsvtav1` (preset 8, `lp=4`, GOP 8 s), `libaom-av1` (realtime, cpu-used 8),
`libopenh264`, `mpeg4`. Sortie MP4 (`+faststart`) avec AAC. Ce que la
conversion processus faisait en plus a disparu : `ffmpeg -encoders`, l'essai
`-f lavfi … -f null -` des encodeurs matériels et `tools::resolve("ffmpeg")`.
Le matériel reste hors périmètre (lot 5b).

Nouvelle ABI :

```c
int32_t sion_video_encoders_v1(char *json, size_t cap, uint8_t *err, size_t err_cap);
int32_t sion_video_encode_v1(const char *input, const char *output,
                             const char *video_codec, uint32_t bitrate_kbps,
                             uint32_t max_side, uint32_t max_fps,
                             uint64_t start_ms, uint64_t duration_ms,
                             const char *audio_codec, uint32_t audio_kbps,
                             SionProgress progress, void *progress_user,
                             SionCancel cancel, void *cancel_user,
                             uint8_t *err, size_t err_cap);
```

- La **politique** (choix du débit, du côté, des replis, vérification de
  taille) reste dans `chat_video.rs` ; la **mécanique** (filtres, encodeur,
  muxeur, progression) est dans la lib. C'est le découpage actuel, il est bon.
- `sion_video_encoders_v1` remplace `ffmpeg -encoders` et l'essai
  `-f lavfi … -f null -`. Pour le matériel, l'essai réel reste nécessaire :
  un encodeur listé peut échouer faute de pilote. On peut le faire en
  in-process (ouvrir l'encodeur, envoyer une frame synthétique, fermer) mais
  **cela reste du logiciel** tant que `hwcontext` n'est pas implémenté.
- **Matériel** : `ffmpeg-next` 9 n'expose pas `AVBufferRef`/`av_hwdevice_ctx_create`.
  Le support VAAPI/NVENC demande du FFI brut (`av_hwdevice_ctx_create`,
  `av_hwframe_transfer_data`, `AVHWFramesContext`) et des options
  d'encodeur. Recommandation : **lot 5 en logiciel seulement** (SVT-AV1),
  puis lot 5b optionnel pour le matériel, avec un garde-fou : un plantage
  pilote en processus tue l'application. Si le matériel est requis, la seule
  isolation propre est un **worker ré-exécuté** (`sion-gpui --media-worker`)
  qui charge la même `libsion_video` : pas un second FFmpeg, juste un
  processus jetable.
- Conséquence provisoire : conversion 1080p en ~60 s au lieu de ~12 s sur une
  carte compatible. À valider avec l'utilisateur avant de trancher.

### 4.7 `yt-dlp`

**Ce que `yt-dlp` sait faire sans `ffmpeg` :**

- télécharger **un** flux déjà combiné (`-f "b[height<=H]"` ou
  `best[acodec!=none][vcodec!=none]`) : oui, aucun post-traitement ;
- télécharger deux flux séparés (`bv` + `ba`) : oui, mais il échoue ensuite à
  la fusion (« ffmpeg is not installed ») ;
- découper (`--download-sections`, `--force-keyframes-at-cuts`) : **non**,
  même pour un fichier unique ;
- fusionner, remuxer, extraire l'audio : non.

Historiquement, les formats combinés de YouTube plafonnaient en 360p ; les
formats 720p+ sont DASH, donc séparés. Le produit demande 720p/AV1 : **il faut
donc fusionner nous-mêmes**.

**Mesure du 16 novembre 2026 (annexe C.5) :** avec `yt-dlp` 2026.08.19 et son
client YouTube par défaut, **aucun format combiné n'est proposé** (24 formats,
12 vidéo seuls, 12 audio seuls sur la vidéo d'essai) et
`best[acodec!=none][vcodec!=none]` échoue. Le raccourci « un seul fichier » ne
s'appliquera donc qu'aux hébergeurs progressifs ; sur YouTube, deux
téléchargements sont la norme.

**Décision recommandée : deux téléchargements + `sion_video_remux_v1`.**

```
yt-dlp --ignore-config --no-playlist --playlist-items 1 --no-warnings \
       --no-simulate --quiet --progress --newline --socket-timeout 20 \
       --retries 3 --max-filesize <cap> --hls-prefer-native \
       -f "bv[height<=H]/b[height<=H]" --print "after_move:SION_VIDEO:%(filepath)j" \
       -o "<work>/video.%(ext)s" -- <url>

yt-dlp … -f "ba/b" --print "after_move:SION_AUDIO:%(filepath)j" \
       -o "<work>/audio.%(ext)s" -- <url>
```

Puis `sion_video_remux_v1(video, audio, sortie, format, start_ms, duration_ms)`
en copie de flux quand les codecs sont compatibles, avec ré-encodage AAC si la
sortie est MP4 (Opus dans MP4 n'est pas universel). Si le premier flux contient
déjà de l'audio (`acodec != none`), on saute le second téléchargement.

**Ce qu'on perd :** `--download-sections`. Le contournement est de télécharger
la vidéo entière puis de couper. Pour les vidéos longues, cela peut représenter
plusieurs centaines de Mo (les garde-fous actuels sont 256 Mio pour un mème,
2 Gio pour un import de chat, et une plage obligatoire au-delà de 300 s).
Trois options, à trancher :

**Piège mesuré (annexe C.5) :** sans ffmpeg, `yt-dlp` termine avec le code
**0** après avoir téléchargé les deux flux, et imprime quand même un chemin
`after_move` qui n'existe pas (`source.mp4`) ; la fusion est seulement annoncée
par un `WARNING`. Le code GPUI doit vérifier l'existence du fichier attendu et
ne jamais se fier au code de sortie ni au marqueur `after_move` seul.

1. **Accepter** et plafonner la hauteur pour les plages (v1 recommandée) :
   simple, mais régression réseau visible ;
2. **Worker `ffmpeg` minimal** : un binaire à nous (pas FFmpeg) qui implémente
   les quelques arguments utilisés par `yt-dlp` (`-ss`, `-t`, `-i`, `-c copy`,
   `concat`, `-f mp4/mkv`) en s'appuyant sur `libsion_video`. Techniquement
   « un seul FFmpeg », mais c'est un vrai projet (CLI compatible, concat,
   progression) ;
3. **Téléchargement par plages HTTP** pour les formats progressifs seulement :
   utile pour quelques hébergeurs, pas pour YouTube/DASH.

Recommandation : **(1) pour la v1**, avec un message explicite sur la taille
téléchargée, puis (2) seulement si la régression est jugée inacceptable.

**Détail** : `-S res,vcodec:av1,acodec:opus` reste utilisé pour le choix des
formats ; `--merge-output-format` et `--ffmpeg-location` disparaissent.
`--postprocessor-args`/`--downloader-args ffmpeg:*` aussi (ils n'ont plus de
sens). Ajouter `--hls-prefer-native` pour éviter l'invocation ffmpeg sur HLS.

**Fait au lot 4 (17 novembre 2026).** `sion-gpui/src/ytdlp.rs` remplace toutes
les invocations : aucun argument ffmpeg n'est plus transmis. Le format combiné
est essayé d'abord (`-f "b[height<=H]/bv*[height<=H]"`) ; s'il n'existe pas, une
seconde invocation télécharge `ba/b`. Les fichiers sont **découverts sur le
disque** (`video.*` / `audio.*`, `.part` ignoré), jamais d'après le code de
sortie ni `after_move` : le piège de l'annexe C.5 est neutralisé. `yt-dlp` ne
fusionne ni ne découpe plus ; `sion_video_remux_v1` assemble et découpe.
`--hls-prefer-native`, `--no-simulate`, `--socket-timeout`, `--retries`,
`--max-filesize` sont conservés ; `--download-sections`,
`--force-keyframes-at-cuts`, `--merge-output-format`, `--ffmpeg-location`,
`--postprocessor-args` et `--downloader-args` ont disparu. L'UI affiche
`extVideo.fullDownload` (taille estimée du fichier complet) dès qu'une plage
est demandée dans l'import vidéo, et `gpui.ui.url_import_downloads_the_whole_media`
dans l'import de board. Détail des preuves : § 8, lot 4.

### 4.8 Outillage et réglages

- `tools.rs` : retirer `"ffmpeg"` de `index()`, `PATHS` devient un seul
  chemin (`yt-dlp`), `resolve("ffprobe")` disparaît, `status()` ne teste plus
  que `yt-dlp`.
- `config.rs` : retirer `ffmpeg_path` (le `#[serde(default)]` du struct
  ignorera l'ancien champ dans les profils existants). Ne pas réutiliser ce
  champ pour la bibliothèque : elle n'est pas un outil réglable.
- `ui/advanced_settings.rs` : retirer la carte ffmpeg (garder yt-dlp).
- `ui/dialogs.rs` (page À propos) : retirer le champ ffmpeg.
- `ui/mod.rs` : retirer la branche `settings-tool-set` pour ffmpeg.
- `settings_backend.rs` : `matches!(tool, "ffmpeg" | "yt-dlp")` → `"yt-dlp"`.
- locales `fr.json`/`en.json` : retirer `ffmpegPath`/`ffmpegHint`.
- `SION_BUNDLE_FFMPEG` dans `package-gpui.sh` : supprimer.
- `build-scripts/fetch-ffmpeg.sh` : reste pour Tauri, ne plus l'appeler dans
  le chemin GPUI.

**Fait au lot 8 (17 novembre 2026).** Les huit premiers points sont appliqués
tels quels. La carte ffmpeg n'est pas seulement retirée : elle est remplacée
par une carte **lecture seule** « Module vidéo intégré » qui affiche l'état
`sion_video_check_v1`, les versions `avcodec`/`avformat`/`avdevice` réellement
liées et les encodeurs utilisables de `sion_video_encoders_v1` ; le statut
vient de `video_loader::status()`, joint à `Query::Models` sous
`video_module`. Le champ ffmpeg disparaît aussi de l'inventaire de la page
À propos. `libopus` est ajouté à la sonde d'encodeurs (format `s16` packed) :
il apparaît dans la carte, sans élargir l'encodage de conversion, qui reste
limité au format `f32` planaire. Détail et preuves : § 8, lot 8.

## 5. Codecs requis et licences

| Besoin | Codec / conteneur | Décodeur | Encodeur | Présent en LGPL BtbN | Licence |
|---|---|---|---|---|---|
| Lecture fil | H.264 | `h264` natif | — | oui | LGPL |
| Lecture fil | HEVC | `hevc` natif | — | oui | LGPL |
| Lecture fil | VP9 | `libvpx` | — | oui | BSD |
| Lecture fil | AV1 | `libdav1d` (lié statiquement) | — | oui | BSD-2 |
| Lecture fil | AAC | `aac` natif | — | oui | LGPL |
| Lecture fil | Opus | `libopus`/natif | — | oui | BSD |
| Lecture fil | Vorbis, MP3 | natifs | — | oui | LGPL |
| Conteneurs | MP4, MKV/WebM, Ogg, WAV, AVI, FLV, TS | natifs | natifs | oui | LGPL |
| Mème | GIF (alpha) | `gif` natif | `gif` + `palettegen/paletteuse` | oui | LGPL |
| Mème | WebP | `libwebp` | `libwebp` | oui | BSD |
| Mème | H.264 | — | `libopenh264` (x264 absent) | oui | BSD + licence brevets Cisco |
| Mème | MPEG-4 part 2 | — | `mpeg4` natif | oui | LGPL |
| Mème | JPEG | `mjpeg` | `mjpeg` | oui | LGPL |
| Conversion | AV1 | — | `libsvtav1`, `libaom-av1` | oui | BSD-3 + brevets |
| Conversion | H.264 | — | `libopenh264` | oui | BSD + brevets |
| Conversion | AAC | — | `aac` natif | oui | LGPL |
| Audio | Opus | `libopus` | `libopus` | oui | BSD |
| Caméra | MJPEG, YUYV, NV12, YUV420P | natifs | — | oui | LGPL |

**Licence du lot :** BtbN `lgpl-shared` est compilé avec
`--enable-version3 --disable-gpl --disable-nonfree` → **LGPL v3 ou ultérieure**
(vérifié par `ffmpeg -L`). Conséquences :

- liaison **dynamique** obligatoire (c'est le cas : `.so`/`.dll`), pas de
  static dans `sion-gpui` ;
- livrer les textes de licence FFmpeg et des bibliothèques tierces
  (`COPYING.LGPLv3`, `LICENSE.md` du build, licences dav1d/SVT-AV1/aom/vpx/
  opus/webp/OpenH264) ;
- permettre le remplacement des bibliothèques (fichiers à côté de l'exe/`.so`,
  pas de verrouillage) ;
- **pas de `libx264`/`libx265`** : la variante LGPL ne les contient pas. Le
  chemin mème doit donc accepter l'absence de x264 (déjà prévu par les replis
  OpenH264/MPEG-4) ; la conversion vidéo utilise SVT-AV1/AOM.
- **OpenH264** : la licence de brevets gratuite de Cisco couvre les binaires
  distribués par Cisco ; un binaire recompilé peut ne pas en bénéficier. C'est
  un point juridique à valider, pas un point technique — il existe déjà
  aujourd'hui dans le binaire statique livré.
- Sous Linux, le FFmpeg **système** d'Arch est GPL (x264/x265). Si l'on garde
  la liaison système, la contrainte change : c'est pourquoi le lot de
  distribution recommande de livrer le même build LGPL sur les deux OS.

## 6. Distribution d'une seule copie des bibliothèques

### 6.1 Linux

Le module est déjà cherché à `sion-gpui-libs/libsion_video.so` avec
`RUNPATH=$ORIGIN`. Il suffit de poser les bibliothèques **dans le même
répertoire** :

```
sion-gpui/
  sion-gpui
  sion-gpui-libs/
    libsion_video.so
    libavcodec.so.63      -> libavcodec.so.63.1.102
    libavcodec.so.63.1.102
    libavformat.so.63 …
    libavfilter.so.12 …
    libavdevice.so.63 …
    libavutil.so.61 …
    libswscale.so.10 …
    libswresample.so.7 …
```

Points vérifiés :

- `libdav1d` **n'est pas à livrer** avec le build BtbN : dav1d y est lié
  statiquement dans `libavcodec` (aucune entrée `NEEDED`). Avec les
  bibliothèques système, il faut `libdav1d.so.7` (1,8 Mo).
- Les bibliothèques BtbN n'ont comme `NEEDED` que les `libav*`, `libm`,
  `libdl`, `libpthread`, `librt`, `libgcc_s`, `libc`, `ld-linux` et `libmvec`
  (ces deux derniers font partie de la glibc) ; baseline glibc ≥ 2.28.
  `libva`, `libvpl`, `OpenCL` sont chargés **à la demande** (`dlopen`), pas au
  link : une machine sans VAAPI charge quand même le décodeur logiciel.
- `RUNPATH=$ORIGIN` du module couvre ses dépendances directes ; un essai réel
  (`ldd` avec les sept bibliothèques dans le même répertoire, sans
  `LD_LIBRARY_PATH`) résout toute la chaîne. Garder néanmoins
  `LD_LIBRARY_PATH="$here/sion-gpui-libs"` dans `lancer.sh` comme filet.
  **Mesure du 16/11 (annexe C.3) :** la résolution complète dépend de ce que
  `libsion_video` déclare les sept bibliothèques en `NEEDED` ; si **une seule**
  manque du répertoire, le chargeur prend silencieusement la copie système de
  même SONAME (constaté : `libavfilter`/`libavutil` résolus dans `/usr/lib`).
  Le contrôle de paquet doit donc vérifier le **chemin résolu** de chaque
  bibliothèque, pas seulement l'absence d'erreur de `ldd`.
- `check-gpui-package.py` vérifie déjà `ldd` sur `libsion_video.so` après
  extraction. Il doit en plus : exiger les sept fichiers, exiger
  `sion_video_check_v1 == 0`, et faire un décodage réel d'une fixture.
- `package-gpui.sh` doit **échouer** si `sion-gpui-libs/libsion_video.so`
  manque (aujourd'hui il copie ce qui existe).
- `build-gpui-video.sh` doit compiler contre les **mêmes** en-têtes que les
  bibliothèques livrées : `FFMPEG_DIR=<racine BtbN extraite>` plutôt que le
  `pkg-config` système, et activer la feature `device`.
- Si GPUI est un jour livré en AppImage : placer les bibliothèques dans
  `usr/lib/sion-client/sion-gpui-libs/` et ajouter ce répertoire à
  `LD_LIBRARY_PATH` dans `AppRun` (il ne contient aujourd'hui que
  `usr/lib/sion-client`).

**Ce qui existe aujourd'hui (lot 11, 17 novembre) :** l'archive GPUI contient
`sion-gpui-libs/libsion_video.so`, les sept `.so` FFmpeg **et les huit tiers du
build lite** (dav1d, vpx, aom, SVT-AV1, OpenH264, opus, webp, sharpyuv), tous
résolus depuis le dossier de l'archive ; aucun programme `ffmpeg`/`ffprobe` n'y
figure. `package-gpui.sh` accepte `--ffmpeg lite|btbn` (défaut `lite` dès que
le préfixe existe), refuse un paquet où le module, une des sept bibliothèques
ou un tier de la fermeture `NEEDED` manque, et `check-gpui-package.py` vérifie
les SONAMEs, la fermeture, le chemin résolu de chaque `libav*`/`libsw*`/tier
(jamais `/usr/lib`) et décode une fixture H.264 par l'ABI. Mesures et preuves
au § 8 (lots 10 et 11).

### 6.2 Windows

Ce qui existe déjà : `build-windows.ps1` et `release.yml` téléchargent
`ffmpeg-n9.0-latest-win64-lgpl-shared-9.0.zip`, copient `ffmpeg.exe` et **toutes
les DLL** dans `src-tauri/resources`, puis les emballent via
`tauri.conf.json` (`resources/*`). Le paquet Windows contient donc **déjà**
`avcodec-63.dll` (88 Mo), `avfilter-12.dll` (31 Mo), `avformat-63.dll`
(19 Mo), `avdevice-63.dll` (4,8 Mo), `avutil-61.dll` (2,9 Mo),
`swscale-10.dll` (2,3 Mo), `swresample-7.dll` (0,73 Mo) : **147,4 Mo**.
Passer à la bibliothèque ne coûte donc **aucun octet nouveau** sous Windows ;
on retire seulement `ffmpeg.exe` (0,5 Mo) et on ajoute `sion_video.dll`
(≈ 0,6 Mo).

Pour GPUI Windows (à créer) :

1. **Compiler `sion-video`** :
   - `FFMPEG_DIR` = racine extraite (contient `include\` et `lib\`) ;
   - `LIBCLANG_PATH` = `C:\Program Files\LLVM\bin` (bindgen) ;
   - `cargo build --release --manifest-path crates/sion-video/Cargo.toml` →
     `sion_video.dll` ;
   - les `.lib` d'import BtbN (`avcodec.lib`, etc.) sont bien présents dans
     `lib\` ; `ffmpeg-sys-next` les lie par nom.
   - Ordre de résolution de `ffmpeg-sys-next` : `FFMPEG_DIR`, puis `vcpkg`,
     puis `pkg-config`. Sous Windows, `pkg-config` n'est pas fiable hors
     MSYS2 : **`FFMPEG_DIR` est le chemin à utiliser**, `vcpkg` une solution de
     repli (`vcpkg install ffmpeg:x64-windows` fournit les mêmes `.lib`).
   - Source du build : **BtbN** (`win64-lgpl-shared`). Les builds
     `gyan.dev` sont GPL (x264/x265 inclus) et ne conviennent pas à la
     stratégie de licence ; ne pas les utiliser.
   - `dav1d` est lié statiquement dans `avcodec-63.dll` : **aucun `dav1d.dll`**
     à livrer. Un build qui lierait `libdav1d` dynamiquement devrait, lui,
     poser `dav1d.dll` à côté de l'exe.
2. **Charger** : `video_loader::available()` doit accepter
   `sion-gpui-libs\sion_video.dll` (aujourd'hui le chemin est codé en `.so` et
   la fonction renvoie `None` hors Linux). Utiliser
   `libloading::os::windows::Library::load_with_flags(path,
   LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS)` pour
   que les DLL voisines de `sion_video.dll` soient trouvées, ou placer toutes
   les DLL à la racine de l'installation (recherche par défaut).
3. **Empaqueter** : ajouter `sion-gpui-libs\*` et les DLL `av*/sw*` au
   manifeste NSIS/MSI de GPUI. Ne pas réutiliser `src-tauri/resources` (c'est
   le paquet Tauri).
4. **CI** : job Windows GPUI (build, package, smoke test de décodage AV1 et
   H.264, vérification que `ffmpeg.exe` est absent).

Isolation : sous Windows, `sion_video.dll` a son propre tableau d'imports ; les
symboles `av_*` statiques de `libwebrtc` dans l'exe ne peuvent pas s'interposer.
Pas besoin de `RTLD_DEEPBIND` (spécifique ELF).

**État au lot 9 (17 novembre 2026) — écrit, cross-compilé et testé sous Wine.**
Le module se construit depuis Linux sans SDK Windows :

```sh
FFMPEG_DIR=$S/ffmpeg-n9.0-latest-win64-lgpl-shared-9.0
BINDGEN_EXTRA_CLANG_ARGS_x86_64_pc_windows_gnu=\
  "--target=x86_64-w64-mingw32 -I$S/win-stubs -I/usr/x86_64-w64-mingw32/include"
CARGO_TARGET_DIR=$S/target
cargo build --release --lib --example smoke \
  --manifest-path crates/sion-video/Cargo.toml \
  --target x86_64-pc-windows-gnu --target-dir "$CARGO_TARGET_DIR"
```

- Les `.dll.a` de BtbN (`libavcodec.dll.a`, …) sont présents à côté des `.lib` :
  mingw lie directement le lot, sans conversion.
- `win-stubs/` contient des `d3d11.h`, `d3d12.h`, `d3d12sdklayers.h`,
  `d3d12video.h` et `initguid.h` **vides**. Les en-têtes d3d de mingw incluent
  `windows.h` *avant* leur garde, que le wrapper de `ffmpeg-sys-next` définit
  pourtant pour éviter le SDK ; sans stub, bindgen parse `winnt.h`/AVX-512 et
  produit `__tile1024i_str` (`packed` + `align`), que rustc refuse
  (`E0587`/`E0080`). Le script de cross-build crée ces stubs automatiquement.
- Sous Windows natif (MSVC), `FFMPEG_DIR` suffit ; `LIBCLANG_PATH` pointe vers
  `C:\Program Files\LLVM\bin` pour bindgen.

Chargement : `video_loader::open()` utilise
`libloading::os::windows::Library::load_with_flags(path, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS)`
(0x100 | 0x1000), donc les sept DLL voisines de `sion_video.dll` sont trouvées
même quand le module est dans `sion-gpui-libs/`. `module_path()` cherche
d'abord `sion_video.dll` **à côté de l'exe** (installation portable), puis dans
`sion-gpui-libs/` (paquet). Linux garde exactement son chemin et son
`RTLD_DEEPBIND`.

### 6.3 Tailles mesurées

| Lot | Taille décompressée | Archive |
|---|---|---|
| Binaire statique actuel (Linux) | 136 Mo | +~22 Mo dans l'AppImage |
| Bibliothèques système Arch (Linux) | 36,4 Mo (dont dav1d 1,8) | 0 (dépend du système) |
| BtbN `linux64-lgpl-shared` (7 libs) | **159 Mo** | **60 MiB en xz** (63,0 Mo) |
| Lite 9.0.2 (7 libs + 8 tiers) | **36,9 MiB** (38 689 528 o) | **100,8 MiB** avec le binaire GPUI (lot 11) |
| BtbN `win64-lgpl-shared` (7 DLL) | **147,4 Mo** | 73,0 MiB (zip complet, avec ffmpeg/ffplay/ffprobe) |

Re-mesuré le 16 novembre 2026 (annexe C.6) : Linux 166 666 592 octets
(158,9 MiB) pour les sept `.so`, **67,4 MiB en tar.gz** ; Windows 154 556 416
octets (147,4 MiB). L'archive GPUI Linux actuelle pèse 82,5 MiB
(`dist/gpui/sion-gpui-linux-x86_64.tar.gz`, 9 novembre) : y ajouter les
bibliothèques porterait l'archive publiée à **environ 150 MiB**, soit près du
double — le binaire statique actuel ne coûtait que ~22 MiB compressés.

Détail Linux BtbN : avcodec 89 Mo, avfilter 32 Mo, avformat 23 Mo, avutil
8,3 Mo, avdevice 5,5 Mo, swscale 2,2 Mo, swresample 0,49 Mo.

**Constat :** le lot BtbN est **plus gros** que le binaire statique actuel,
parce qu'il contient tous les encodeurs/décodeurs et bibliothèques tierces
(aom, SVT-AV1, dav1d, vpx, openh264, webp…) non strippés. Il reste néanmoins
la solution la plus rapide et la plus sûre pour supprimer le programme.

**Recommandation en deux temps :**

- **lot 10a** : livrer BtbN tel quel, mesurer l'archive GPUI finale et le temps
  de démarrage ; c'est le chemin court.
- **lot 10b (critère de release)** : construire un FFmpeg allégé et **pinné**
  avec seulement les composants du tableau § 5 (`--disable-everything` +
  démuxeurs/muxeurs/décodeurs/encodeurs/filtres/indevs listés,
  `--enable-shared`, `--disable-static`, LGPL). Objectif : **≤ 40 Mo
  décompressé**, soit moins que le binaire actuel. Le script
  `build-scripts/build-ffmpeg-slim.sh` devient la source unique des
  bibliothèques pour Linux et Windows (cross-compilation MinGW ou build sur le
  runner Windows). Tant que 10b n'est pas fait, la taille est un risque assumé.

**Décision après mesures (annexe C.6) :** 10a est confirmé pour valider le
chantier (dev + bêta interne), mais **10b reste un critère de release** : une
archive Linux à ~150 MiB pour un client de chat est un coût visible, et le
binaire statique qu'on remplace n'en coûtait que ~22 MiB compressés. Sous
Windows, 10a est neutre : les DLL sont déjà livrées par Tauri (147,4 MiB), on
retire `ffmpeg.exe` et on ajoute `sion_video.dll` (~0,6 Mo).

## 7. Nouvelles entrées d'ABI

Toutes suivent les conventions existantes : nom versionné `_v1`, `extern "C"`,
`catch_unwind`, tampon d'erreur appelant, aucun objet Rust ni FFmpeg ne
traverse la frontière, appels **synchrones** exécutés sur un fil de travail.

| Fonction | Rôle | Remplace |
|---|---|---|
| `sion_video_info_v1` (existant) | durée, dimensions, audio | 4 × `ffprobe` |
| `sion_video_play_v1` / `_vfr_v1` (existant) | images BGRA, cadence, flou, boucle | lecteur vidéo, vignette |
| `sion_audio_play_v1` (existant) | PCM stéréo 48 kHz | lecteur audio |
| `sion_audio_decode_v1` | PCM borné, 1 ou 2 canaux | son d'interface, cue |
| `sion_audio_encode_v1` | Opus/Ogg avec découpe | TTS, extrait audio |
| `sion_video_remux_v1` | fusion vidéo+audio, découpe, copie de flux | `yt-dlp` merge/sections |
| `sion_video_encoders_v1` | liste JSON des encodeurs | `ffmpeg -encoders` |
| `sion_video_encode_v1` | conversion bornée avec progression | conversion d'import |
| `sion_video_meme_v1` | mème + vignette + GIF alpha | `meme_prepare` |
| `sion_video_cameras_v1` | liste JSON des caméras | `-list_devices` |
| `sion_video_camera_v1` | flux I420 1280×720 | capture caméra |
| `sion_video_versions_v1` (lot 9) | versions FFmpeg liées, JSON | lecture `dlsym` (Windows) |

Règles communes :

- **Annulation** : `Cancel` pollé au moins à chaque paquet ; pour l'encodage,
  toutes les 10 images. Un retour non nul interrompt et nettoie les sorties.
- **Progression** : `Progress(user, done_us, total_us)` pour
  `encode/remux/meme` ; l'appelant en fait un pourcentage (comme aujourd'hui
  avec `out_time_us`).
- **Erreurs** : message court (≤ 2 048 octets), jamais de panique à travers la
  frontière.
- **Chemins** : uniquement des fichiers locaux réguliers ; `protocol_whitelist=file`.
- **Version** : `sion_video_check_v1` doit inclure `avdevice` quand la feature
  `device` est active ; un module ancien reste détecté et refusé proprement.
- **Compatibilité** : les nouvelles fonctions sont **optionnelles** côté
  chargeur (`get().ok()`), comme `sion_video_play_vfr_v1`, pour qu'un module
  plus ancien dégrade avec un message clair plutôt qu'un crash.

### État au lot 1 — aucune nouvelle entrée

`sion_video_info_v1` suffit aux quatre sites `ffprobe`. Les champs qu'un
`ffprobe -show_streams` expose en plus (`codec_name`, `r_frame_rate`, side data
de rotation) n'étaient lus par aucun appel : le type de flux ne servait qu'à
choisir la première piste vidéo et à détecter l'audio, déjà rendus par
`Info { duration_ms, width, height, audio }`. La rotation est appliquée dans
`decode::info()` (permutation des dimensions à 90°/270°), donc les appelants
reçoivent des dimensions déjà orientées.

Deux ajustements, sans changement de disposition :

- `decode::info()` accepte désormais jusqu'à 16384 px (au lieu de 8192) : les
  appelants capaient à 16384, et cette fonction ne lit que l'en-tête du flux
  (aucune allocation d'image). `graph()` conserve sa borne de 8192 pour le
  décodage réel.
- Les tests du binaire chargent le module depuis `sion-gpui-libs` un niveau
  au-dessus de `target/debug/deps`, afin d'exercer le même chemin natif que
  l'application (aucun `ffprobe` en test).

Si un futur site a besoin du codec, du fps ou de la rotation brute, la règle
reste celle du tableau : ajouter `sion_video_info_v2` en gardant `v1`.

### État au lot 5 — deux entrées de conversion

```c
int32_t sion_video_encoders_v1(char *json, size_t cap, uint8_t *err, size_t err_cap);
int32_t sion_video_encode_v1(const char *input, const char *output,
                             const char *video_codec, uint32_t bitrate_kbps,
                             uint32_t max_side, uint32_t max_fps,
                             uint64_t start_ms, uint64_t duration_ms,
                             const char *audio_codec, uint32_t audio_kbps,
                             SionProgress progress, void *progress_user,
                             SionCancel cancel, void *cancel_user,
                             uint8_t *err, size_t err_cap);
```

- Signatures **conformes au tableau ci-dessus**, à une exception près : le
  conteneur n'est pas un paramètre, il suit l'extension de `output`
  (`mp4`/`m4v` → MP4 `+faststart`, `mkv`/`mka`/`webm` → Matroska, défaut MP4).
  Un seul des deux appels (`sion_video_remux_v1`) porte donc un conteneur
  explicite.
- `sion_video_encoders_v1` ouvre chaque encodeur de la politique avec les
  paramètres réels (256×256, `yuv420p`, 300 kbit/s, 1/25) et écrit un JSON
  NUL-terminé : `{"video":[{"name","codec","usable","error"}],"audio":[…],
  "hardware":{"supported":false,"reason":…}}`. Tampon trop petit → `-1` et
  message, jamais de troncature silencieuse.
- `sion_video_encode_v1` : `max_side`/`max_fps` à 0 conservent taille et
  cadence ; `duration_ms == 0` encode jusqu'à la fin ; `audio_codec` vide ou
  `"none"` produit une piste muette. `progress` reçoit
  `done_us`/`total_us` (100 ms de média minimum entre deux rapports, dernier
  rapport à `total_us`), `cancel` est pollé à chaque paquet et toutes les dix
  images.
- Chargement **optionnel** (`get().ok()`) dans `video_loader.rs` : un module
  antérieur rend « Native module does not list video encoders » /
  « Native module does not support video conversion ».
- Les deux fonctions passent par `boundary()` (aucune panique à travers la
  frontière) et `local_path`/`local_target` (fichiers locaux réguliers,
  `protocol_whitelist=file`).

### État au lot 6 — une entrée de mème

```c
int32_t sion_video_meme_v1(const char *input, const char *directory,
                           const char *options,
                           char *json, size_t capacity,
                           SionProgress progress, void *progress_user,
                           SionCancel cancel, void *cancel_user,
                           uint8_t *err, size_t err_cap);
```

- Une seule différence avec le tableau ci-dessus : les paramètres `start_ms`,
  `duration_ms` et `limits` sont regroupés en un **JSON d'options**
  (`{"start_ms","duration_ms","max_side","max_bytes","max_duration_ms"}`), pour
  que la politique reste modifiable sans nouvelle entrée d'ABI et que les
  bornes du produit soient partagées par `abi.rs`
  (`MEME_MAX_BYTES`/`MEME_MAX_DURATION_MS`/`MEME_MAX_SIDE`). Toutes les clés
  sont optionnelles ; les valeurs sont bornées avant d'atteindre un encodeur.
- Réponse : JSON NUL-terminé, mêmes champs que `PreparedMeme` (`video`, `mime`,
  `apercu`, `apercu_mime`, `largeur`, `hauteur`, `duree_ms`, `taille`) ;
  tampon trop petit → `-1` et message, jamais de troncature.
- `progress` reçoit `done_us`/`total_us` (progression de la passe vidéo, ou de
  la passe GIF toutes les 100 ms de média, dernier rapport à `total_us`) ;
  `cancel` est pollé à chaque image et à chaque paquet. Une annulation rend
  `-1` avec « Meme preparation cancelled » et **aucun** fichier.
- Chargement **optionnel** (`get().ok()`) : un module antérieur rend
  « Native module does not prepare memes ».
- `imports.rs` construit le JSON avec les constantes d'`abi.rs`, appelle
  `Decoder::meme`, remappe les champs vers le formulaire d'import
  (`file`/`thumbnail`/`thumbnail_mime`/`width`/`height`/`duration`/`size`) et
  passe `MediaJob::cancellation()`.

### État au lot 7 — deux entrées caméra

```c
int32_t sion_video_cameras_v1(char *json, size_t cap,
                              uint8_t *err, size_t err_cap);
int32_t sion_video_camera_v1(const char *device,
                             const char *options /* nullable JSON */,
                             SionCameraCallback callback, void *callback_user,
                             SionCancel cancel, void *cancel_user,
                             uint8_t *err, size_t err_cap);
```

- `SionCameraFrame` (nouveau type `abi::CameraFrame`) :
  `{ const uint8_t *data; size_t length; uint32_t width; uint32_t height;
  uint64_t timestamp_ms; }`. `data` est **contigu** (I420 complet,
  `length == width * height * 3 / 2`, pas de stride) et n'est valide que
  pendant le rappel ; un retour 0 arrête la capture.
- Géométrie partagée par `abi.rs` : `CAMERA_WIDTH = 1280`,
  `CAMERA_HEIGHT = 720`, `CAMERA_FPS = 30`. Le module applique exactement la
  chaîne de l'ancien processus (`scale=…:force_original_aspect_ratio=decrease`,
  `pad`, `fps=30`, puis `format=yuv420p`, dans cet ordre) ; la caméra en basse
  lumière livrant ~15 im/s, l'ordre compte : le `fps` final duplique sans
  refaire le redimensionnement.
- `options` : `{"input_format","width","height","fps"}`, toutes optionnelles
  et bornées (2…8192 px, 1…120 im/s). `input_format` n'est appliqué qu'à
  l'indev `v4l2` (les noms `mjpeg`, `yuyv422`, `nv12`, `yuv420p` de
  `sion_camera_effects::linux_camera::mode()`). Aucune option n'est requise :
  sans JSON, la caméra ouvre son mode par défaut et le module rend toujours du
  1280×720 I420.
- `sion_video_cameras_v1` : JSON `[{id,label,front}]`, trié par id (Linux).
  Linux garde le filtre sysfs + `VIDIOC_QUERYCAP` (le nœud de métadonnées UVC
  est écarté ; mesuré : `/dev/video0` seul pour une C920 qui expose `video0`,
  `video1` et `media0`). Windows passe par
  `avdevice_list_input_sources(dshow)` : `id = device_name` (nom PnP
  alternatif), `label = device_description`, comme l'ancienne analyse de
  `-list_devices`.
- La feature `ffmpeg-next/device` est activée en permanence dans
  `crates/sion-video/Cargo.toml` ; `sion_video_check_v1` compare désormais
  aussi `avdevice` (63 ici) et refuse un module dont l'ABI diffère. Un module
  antérieur au lot 7 reste chargeable (`cameras_fn`/`camera_fn` en `get().ok()`)
  et rend « Native module does not list cameras » / « … does not capture
  cameras ».
- Annulation : `cancel` est consulté avant chaque lecture bloquante ; un
  débranchement fait échouer la lecture et remonte une erreur courte
  (`Open camera /dev/video99: No such file or directory` mesuré, 58 octets).
  `lib.rs` garde `catch_unwind`, donc aucune panique ne traverse l'ABI.

### État au lot 4 — une entrée de remux

```c
int32_t sion_video_remux_v1(const char *video, const char *audio /* nullable */,
                            uint64_t start_ms, uint64_t end_ms,
                            const char *container /* "mp4" | "mkv" */,
                            const char *output,
                            SionProgress progress, void *progress_user,
                            SionCancel cancel, void *cancel_user,
                            uint8_t *err, size_t cap);
```

- Exportée par `crates/sion-video/src/remux.rs`, type `RemuxFn` dans `abi.rs`,
  chargée par `get().ok()` dans `video_loader.rs` (un module antérieur rend
  « Native module does not support media remuxing »).
- Copie de flux : vidéo H.264/HEVC/AV1/VP9/MPEG-4 acceptée en MP4 ; les autres
  codecs doivent aller en MKV (le module refuse explicitement, l'appelant
  réessaie en MKV). Audio AAC copié en MP4 ; tout autre codec est réencodé AAC
  96 kbit/s (l'encodeur natif `aac` du lot BtbN), comme le fait déjà Tauri.
  MKV copie vidéo et audio sans réencodage.
- Découpe : `avformat_seek_file` sur l'image clé précédente. MP4 garde le
  préroll en timestamps négatifs et l'expose en edit list : durée exacte
  `end-start`. Matroska n'a pas d'edit list : la sortie commence à l'image clé
  et dure jusqu'à un GOP de plus (documenté ; les plages visibles passent par
  MP4). `end_ms == 0` signifie jusqu'à la fin.
- Écriture temporaire voisine puis `rename` (0600) ; une annulation ou une
  erreur ne laisse aucun `.part` ; `cancel` est pollé à chaque paquet ;
  `progress` reçoit `done_us`/`total_us` au plus toutes les 100 ms de média et
  une dernière fois à `total_us`.
- `SionProgress` est un nouveau type ABI (`(*mut c_void, u64, u64)`), distinct
  de `SionCancel` ; les deux pointeurs `user` sont séparés.

### État au lot 3 — deux entrées audio, aucune rupture

`sion_audio_decode_v1` et `sion_audio_encode_v1` suivent exactement les
signatures du tableau ci-dessus :

```c
int32_t sion_audio_decode_v1(const char *path, uint64_t offset_ms,
                             uint32_t max_ms, uint32_t channels,
                             uint32_t sample_rate, SionAudioCallback cb,
                             SionCancel cancel, void *user,
                             uint8_t *err, size_t cap);
int32_t sion_audio_encode_v1(const char *input, const char *output,
                             const char *codec, uint32_t bitrate_kbps,
                             uint64_t start_ms, uint64_t duration_ms,
                             SionCancel cancel, void *user,
                             uint8_t *err, size_t cap);
```

- `SionAudioCallback` réutilise `AudioFrame` : `samples` compte les `i16`
  entrelacés (trames × canaux), pas les trames. Le commentaire du struct dans
  `abi.rs` a été corrigé en conséquence.
- Le décodeur normalise un `cancel` nul vers un sondage no-op, pour qu'un
  appelant puisse passer `NULL` sans comportement indéfini.
- L'encodeur n'a pas de rappel de données : le pointeur `user` ne sert qu'à
  `cancel`. Il accepte 1 à 8 canaux (libopus/Ogg avec famille de mapping) et
  ramène au stéréo au-delà ; le décodeur, lui, reste borné à 1 ou 2 canaux
  comme le demande le tableau.
- Les deux fonctions sont chargées par `get().ok()` : un module antérieur au
  lot charge l'application et rend « Native module does not support bounded
  audio decoding/encoding » au lieu de casser.
- `sion_video_check_v1` n'a pas changé (mêmes bibliothèques liées).

### État au lot 9 — une entrée de diagnostic

```c
int32_t sion_video_versions_v1(char *json, size_t cap,
                               uint8_t *err, size_t err_cap);
```

Rend `{"avcodec":"63.1.102","avformat":"63.1.102","avdevice":"63.1.102"}`.
Raison : la carte « Module vidéo intégré » lisait les versions par `dlsym` sur
le handle du module. Sous ELF, `dlsym(handle)` cherche aussi dans les
dépendances ; sous Windows, `GetProcAddress` ne cherche **que** dans le module,
donc les trois versions sortaient `null` (mesuré sous Wine). L'entrée est
optionnelle côté chargeur : `video_loader` essaie `dlsym` puis retombe sur
`sion_video_versions_v1`, et un ancien module garde `null` sans casser.

## 8. Plan de lots

Estimations en jours-homme, hors revue et hors aléas pilotes.

### Lot 0 — Cadrage et mesures (0,5 j)

- Construire `sion-video` avec la feature `device` et `FFMPEG_DIR` BtbN ;
  vérifier `sion_video_check_v1`, `-devices` (v4l2/dshow), la taille des lots.
- Vérifier le comportement réel de `yt-dlp` sans ffmpeg sur une URL courte
  (téléchargement séparé, échec de fusion, échec de `--download-sections`).
- **Critère** : rapport de mesures (tailles, codecs disponibles, résultats
  yt-dlp) annexé à ce document ; décision confirmée sur la taille (10a/10b).

**Fait le 16 novembre 2026 — résultats bruts en annexe C.** Aucun fichier du
dépôt modifié pour les mesures (seule cette annexe et les corrections
ci-dessus), build hors dépôt dans
`~/.hermes/cache/scratch/ffmpeg-lot0/`.

### Lot 1 — `ffprobe` supprimé (1–2 j) — **FAIT le 16 novembre 2026**

Fichiers : `media.rs`, `imports.rs`, `chat_video.rs`, `composer_backend.rs`,
`main.rs`, `tools.rs`, `video_loader.rs`, `crates/sion-video/src/decode.rs`,
locales FR/EN.

- Les quatre appels `ffprobe` (`media.rs` lecteur, `imports.rs` extrait,
  `chat_video.rs` conversion, `composer_backend.rs` brouillon) passent par
  `video_loader::info()` ; `composer_backend` perd son repli `probe()` et
  `media.rs` ne retombe plus sur un lecteur externe quand le module manque :
  l'erreur visible est la nouvelle clé `gpui.ui.native_video_module_required`
  (FR/EN). La résolution spéciale `ffprobe` de `tools.rs` et les deux clés
  locales `ffprobe_*` sont supprimées. Le test de conversion de `chat_video`
  vérifie son fichier produit par `video_loader::info()`, plus par `ffprobe`.
- Bornes conservées : durée > 0 là où elle l'était (`imports`, `chat_video`),
  dimensions ≤ 16384 partout (`MediaInfo::from_native`, `probe_metadata`,
  `conversion_metrics`) ; `decode::info()` accepte 16384 px.
- Tests de conversion purs (3) : `MediaInfo::from_native` (clamp 16384, audio),
  `probe_metadata` (secondes, dimensions nulles, refus durée 0) et
  `conversion_metrics` (côté borné, 720 par défaut, refus durée 0).
- **Critère atteint** : `grep -rn '"ffprobe"' sion-gpui/src` → **aucune ligne**
  (les deux occurrences restantes sont des commentaires, sans guillemets).
- `bash build-scripts/run-gpui.sh --check` vert ; `--test -- --test-threads=1`
  → **272 passed, 0 failed, 3 ignored** ; traductions → 1163 clés FR/EN.

Tableau avant/après, mesuré le 16 novembre sur le binaire `22:52:37` et le
module `libsion_video.so` (même build, sha256 `24a6a05a…`), via
`--check-video-playback` (`sion_video_info_v1`) ; fixtures
du dépôt (`sion-gpui/artifacts/video-native/`) plus OGG/WAV générés une fois
dans le scratch :

| Fixture | `ffprobe` avant : durée ; dimensions ; audio | `sion_video_info_v1` après | Verdict |
|---|---|---|---|
| `fixture-h264.mp4` (H.264/MP4) | 1,000 s ; 160×96 ; non | 1000 ms ; 160×96 ; non | identique |
| `fixture-hevc.mkv` (HEVC/MKV) | 1,000 s ; 160×96 ; non | 1000 ms ; 160×96 ; non | identique |
| `fixture-av1.mkv` (AV1/MKV) | 1,000 s ; 160×96 ; non | 1000 ms ; 160×96 ; non | identique |
| `fixture-vp9.webm` (VP9/WebM) | 1,000 s ; 160×96 ; non | 1000 ms ; 160×96 ; non | identique |
| `fixture-ffv1.mkv` (FFV1/MKV) | 1,000 s ; 160×96 ; non | 1000 ms ; 160×96 ; non | identique |
| `fixture-transparent-vfr.gif` (GIF) | 0,920 s ; 160×96 ; non | 920 ms ; 160×96 ; non | identique |
| `fixture-ogg.ogg` (Opus/OGG) | 1,5065 s ; — ; oui | 1506 ms ; 0×0 ; oui | identique à la troncature ms |
| `fixture-wav.wav` (PCM/WAV) | 1,500 s ; — ; oui | 1500 ms ; 0×0 ; oui | identique |
| `fixture-rotation-90.mp4` | 1,000 s ; 160×96 ; non | 1000 ms ; 160×96 ; non | identique (pas de DisplayMatrix dans la fixture) |
| `fixture-rotation-270.mp4` | 1,000 s ; 160×96 ; non | 1000 ms ; 160×96 ; non | identique |

Sorties brutes : `native-after.txt` et `ffprobe-before.json` dans
`~/.hermes/cache/scratch/sion-lot1/fixtures/`. Non-régression graphique
rejouée sur le binaire du lot : `check-gpui-chat-media.py` (documents,
historique et trois visionneuses), `check-gpui-inline-video.py --backend
native`, `--video-import-only`, `--albums-only`, `--composer-only` — toutes
vertes.

### Lot 2 — Lecteur natif obligatoire (1 j) — **FAIT le 16 novembre 2026**

Fichiers : `media.rs`, `memes.rs`, `video_loader.rs`, `backgrounds.rs`,
`composer_backend.rs`, `ui/inline_player.rs`, locales FR/EN,
`build-scripts/check-gpui-inline-video.py`, `build-scripts/check-gpui-memes.py`,
`build-scripts/measure-gpui-video.py`.
- Supprimé : `Player::command`, le champ `children`, les branches processus
  audio et vidéo, le repli de `preview_frame`, le repli de `memes.rs` (lecture et
  aperçu ; la préparation/encodage des mèmes reste au lot 6),
  `SION_GPUI_VIDEO_BACKEND` et le choix `--backend process` des contrôles.
  `Player` porte désormais un `Arc<Decoder>` obligatoire ; `preview_frame` ne
  prend plus `MediaInfo` et échoue avec `gpui.ui.native_video_module_required`.
  `memes.rs` renvoie l'erreur explicite dans `Event::Failed` et dans le JSON de
  `--check-meme-overlay`. `backgrounds.rs` journalise l'échec au lieu de
  l'avaler. Quatre clés locales devenues mortes sont retirées
  (`cannot_start_audio_decoding`, `audio_decoder_output_missing`,
  `cannot_start_video_decoding`, `video_decoder_output_missing`).
- **Critère atteint** : `grep -rn 'SION_GPUI_VIDEO_BACKEND' sion-gpui/src
  build-scripts` → aucune ligne. Avec un `PATH` de liens symboliques **sans
  `ffmpeg` ni `ffprobe`** (tous les autres outils conservés), sous Xvfb +
  Lavapipe : `check-gpui-inline-video.py --backend native` vert (lecture en
  message, changement d'images, pause/recherche, aperçu au survol, volume,
  plein écran, mini, erreurs et fermeture) ; `check-gpui-chat-media.py` vert sur
  ses 5 scénarios (documents, historique, trois visionneuses) après une relance
  sur l'assertion `assert rows` déjà connue comme intermittente ; albums vert
  (deux scénarios) ; `check-gpui-feedback.py background` vert ; mèmes
  `check-gpui-memes.py --require-native` vert sur les quatre cas X11 (vidéo,
  annulation 1,2 s, GIF transparent, GIF lent), aucun enfant `ffmpeg`/`ffprobe`
  observé ; `check-gpui-images.py` (memeboard, 1600 entrées) vert.
- Test unitaire neuf `native_player_and_thumbnail_open_mp4_mkv_webm_and_av1` :
  `Player` ouvre et rend une première image, puis `preview_frame` produit une
  vignette pour H.264/MP4, HEVC/MKV, VP9/WebM et AV1/MKV, avec le même `PATH`
  sans ffmpeg. `run-gpui.sh --test -- --test-threads=1` → **273 passed,
  0 failed, 3 ignored**.
- **Module retiré** : binaire copié dans un répertoire de test avec
  `sion-gpui-libs/` privé de `libsion_video.so` (jamais le module de
  l'utilisateur). Le lecteur en message affiche « Le module vidéo intégré est
  nécessaire pour lire les médias » (`player_id: null`, aucune image), et
  `--check-meme-overlay` rend `native:false` avec la même erreur ; aucun
  `[panic]` dans les journaux.
- Appels `ffmpeg` restants après ce lot, par lot qui les supprimera :
  - lot 3 : `media.rs::play_clip` (son d'interface), `settings_backend.rs`
    (import de cue), `inference.rs` (publication TTS), `imports.rs` (extrait
    audio d'import, encodeur Opus) ;
  - lot 4 : `imports.rs` et `chat_video.rs` (arguments `yt-dlp`
    `--postprocessor-args`/`--downloader-args`/`--merge-output-format`/
    `--ffmpeg-location`) ;
  - lot 5 : `chat_video.rs` (conversion et essais d'encodeurs) ;
  - lot 6 : `imports.rs` (`meme_prepare`, encodage des mèmes) ;
  - lot 7 : `voice.rs` (énumération et capture caméra) ;
  - lot 8 : `tools.rs`, `settings_backend.rs`, `ui/advanced_settings.rs`,
    `ui/dialogs.rs`, `ui/mod.rs`, `config.rs` (carte outil et chemin
    `ffmpeg_path`).
- Les fixtures de `media.rs` viennent maintenant de
  `sion-gpui/artifacts/video-native/` (`fixture-short-loop.mkv`,
  `fixture-h264.mp4`, `fixture-hevc.mkv`, `fixture-vp9.webm`,
  `fixture-av1.mkv`) : les tests de lecture ne lancent plus `ffmpeg`.

### Lot 3 — Audio (2–3 j) — **FAIT le 16 novembre 2026**

Fichiers : `crates/sion-video/src/{lib.rs,abi.rs,decode.rs,audio.rs}`,
`sion-gpui/src/{media.rs,settings_backend.rs,inference.rs,imports.rs}`,
`video_loader.rs`.

- `sion_audio_decode_v1` (PCM `s16` entrelacé, 1 ou 2 canaux, 48 kHz, borné par
  `max_ms` et `offset_ms`) et `sion_audio_encode_v1` (coupe
  `start_ms`/`duration_ms`, Ogg/Opus 48 kHz, 64 kbit/s, 1 à 8 canaux) sont
  exportées. Le module normalise un `cancel` nul, refuse les chemins non
  locaux (`protocol_whitelist=file`), et publie la sortie par fichier
  temporaire puis `rename` (0600) : une annulation ou une erreur ne laisse
  jamais de `.part` ni de fichier visible.
- `libopus` n'accepte que `s16` ou `flt` (pas `fltp`, mesuré en C.4) : tout
  passe par `swresample` (`s16` packed en sortie), y compris le downmix
  stéréo→mono (0,5/0,5, coefficient identique à `ffmpeg`) et les sources 5.1.
- Remplacés : `media.rs::play_clip` (20 s stéréo), `settings_backend.rs::
  install_cue` (5 s mono), `inference.rs::tts-publish` (WAV → Ogg/Opus 20 s),
  `imports.rs` extrait audio d'import (coupe + Ogg/Opus). `video_loader.rs`
  expose `Decoder::decode_audio` et `Decoder::encode_audio` ; les deux symboles
  sont chargés en option. Les erreurs de module absent rendent
  `gpui.ui.native_video_module_required`.
- **Critère atteint** : son d'interface ≤ 20 s, cue 5 s mono, TTS Ogg/Opus
  lisible, extrait ≤ 20 s ; durées et niveaux mesurés ci-dessous ; aucun
  `ffmpeg` dans le chemin.

**Tableau avant/après** (16 novembre 2026, fixtures et sorties brutes dans
`~/.hermes/cache/scratch/sion-lot3/{fixtures,before,after}/`). « Avant » est le
programme `ffmpeg` résolu par GPUI (`~/.local/bin/ffmpeg`, build du
21/05/2025), commandes de l'annexe A ; « après » est
`sion_audio_decode_v1`/`sion_audio_encode_v1` du module du lot, appelé par
`ctypes` sur le même fichier.

| Cas | Avant (ffmpeg) | Après (module) | Verdict |
|---|---|---|---|
| Son d'interface, 3 s 44,1 kHz stéréo | 576 000 o ; 144 000 trames ; −9,03/−15,05 dBFS ; crête 16384/8192 | idem | **identique octet pour octet** (`sha256 39e02602…`) |
| Son d'interface, 25 s mono → 20 s | 3 840 000 o ; 960 000 trames ; −12,50 dBFS ; crête 13901 | idem | identique octet pour octet (`3af96f85…`) |
| Cue, 3 s 44,1 kHz stéréo → mono 5 s max | 288 000 o ; 144 000 trames ; −14,08 dBFS ; crête 11698 | idem | identique octet pour octet (`7056febb…`) |
| Cue, 25 s mono → 5 s | 480 000 o ; 240 000 trames ; −7,45 dBFS ; crête 19660 | idem | identique octet pour octet (`87fb3eda…`) |
| TTS, 25 s mono → Ogg 20 s | Ogg/Opus, 48 kHz, mono, 20,0065 s, 202 544 o | Ogg/Opus, 48 kHz, mono, 20,0065 s, 202 549 o | conforme (+5 o) |
| Extrait import, 8 s stéréo, 1,5 s + 4 s | Ogg/Opus, 48 kHz, stéréo, 4,0065 s, 43 503 o ; −10,96/−10,97 dBFS | Ogg/Opus, 48 kHz, stéréo, 4,0065 s, 39 421 o ; −10,98/−10,99 dBFS | conforme (durée exacte, niveaux à 0,02 dB ; VBR 9 % plus petit) |
| Extrait import, source 5.1 | Ogg/Opus, 48 kHz, **6 canaux**, 5.1, 2,0065 s | Ogg/Opus, 48 kHz, **6 canaux**, 5.1, 2,0065 s | conforme |

Contrôle `ffprobe` système fait **une fois** dans le scratch sur les sorties
« après » : `codec_name=opus`, `format_name=ogg`, `sample_rate=48000`,
`channels=1/2/6`, `extradata_size=19` (`OpusHead`), durées identiques. Les
quatre PCM « après » sont **bit à bit** ceux de `ffmpeg` (mêmes tailles,
mêmes hashs, mêmes RMS et crêtes) : le chemin `swresample` reproduit
exactement le programme pour les cas du client.

**Tests.** 8 tests unitaires dans `crates/sion-video/src/audio.rs` :
décodage 44,1 kHz → 48 kHz borné, downmix mono, troncature 25 s → 5 s,
encodage Ogg/Opus relu par la sonde native, extrait avec début/durée (silence
puis tonalité), conservation 5.1, refus d'encodeur inconnu/canaux invalides,
annulation sans sortie partielle. Côté GPUI, nouveau test
`video_loader::audio_tests::bounded_pcm_and_opus_use_the_native_module_only`
(aller-retour ABI réel) et le test `imports::tests::
converts_an_excerpt_without_changing_the_original` n'est plus `#[ignore]` : il
exerce `media_import` de bout en bout (WAV → Ogg, durée et permissions 0600).
Avec un `PATH` de liens symboliques **sans `ffmpeg` ni `ffprobe`**, ces trois
tests passent (`1 passed` chacun) ; `run-gpui.sh --test -- --test-threads=1`
rend **275 passed, 0 failed, 2 ignored**. Non-régression graphique (Xvfb +
Lavapipe) : `check-gpui-controls.py` vert sur ses 5 scénarios (dont éditeur de
son et de mème), `check-gpui-ui.py audio import-sound parity-soundboard` verts,
`check-gpui-chat-media.py` vert sur ses 5 scénarios,
`check-gpui-inline-video.py --backend native` vert ; aucun `[panic]` dans les
journaux. Traductions : **1159 clés** FR/EN (aucune clé ajoutée).

**Appels `ffmpeg` restants après ce lot**, par lot qui les supprimera :

- lot 4 : `imports.rs` et `chat_video.rs` (arguments `yt-dlp`
  `--postprocessor-args`, `--downloader-args`, `--merge-output-format`,
  `--ffmpeg-location`) ;
- lot 5 : `chat_video.rs` (conversion et essais d'encodeurs) ;
- lot 6 : `imports.rs` (`meme_prepare`) ;
- lot 7 : `voice.rs` et `camera_capture.rs` (énumération et capture caméra) ;
- lot 8 : `tools.rs`, `settings_backend.rs`, `ui/advanced_settings.rs`,
  `ui/dialogs.rs`, `ui/mod.rs`, `config.rs` (carte outil et chemin
  `ffmpeg_path`).
- Hors code GPUI : `build-scripts/prepare-gpui-sounds.py` prépare les sons
  embarqués avec `ffmpeg` (outil de développement, pas un chemin d'exécution) ;
  `build-scripts/check-gpui-video-import.py` génère sa fixture avec `ffmpeg`
  (lot 11).

Binaire : **00:06:13** ; module `libsion_video.so` **00:05:19** (`--build-only`
final ; même source). Limites : le TTS lui-même (moteur local + envoi Matrix)
n'a pas été lancé de bout en bout, seule sa primitive d'encodage est couverte ;
un son d'interface réel (cue de message en session) n'est pas déclenché par les
harnais graphiques, mais ses deux primitives (décodage borné, lecture PCM)
sont exercées.

### Lot 4 — Remux et `yt-dlp` (2–3 j) — **FAIT le 17 novembre 2026**

Fichiers : `crates/sion-video/src/{remux.rs,abi.rs,lib.rs}`,
`sion-gpui/src/{ytdlp.rs,chat_video.rs,imports.rs,video_loader.rs,main.rs}`,
`ui/chat_video.rs`, `ui/board_import.rs`, locales FR/EN,
`build-scripts/fixtures/chat-video-ytdlp.py`,
`build-scripts/check-gpui-video-import.py`.

- `sion_video_remux_v1` (copie de flux, découpe, MP4/MKV, AAC si MP4) est
  exportée (`remux.rs`, type `RemuxFn`, chargement optionnel). MP4 accepte
  H.264/HEVC/AV1/VP9/MPEG-4 (vérifié par `avformat_query_codec`) et copie
  l'audio AAC ; tout autre audio y est réencodé AAC 96 kbit/s. MKV copie tout.
  Une vidéo incompatible MP4 échoue avec un message explicite, et `chat_video`
  réessaie en MKV.
- **Correctif du 17 novembre (reel Instagram VP9).** `CopyReader::open`
  demandait un **encodeur** pour le codec d'entrée
  (`ffmpeg::encoder::find(parameters.id())`) avant `output.add_stream` : une
  copie de flux n'encode rien, et le build **lite** n'a ni encodeur VP9 ni
  encodeur HEVC, d'où « Native media: Video codec unavailable » sur le reel
  Instagram 1080x1920 VP9. Le flux de sortie est maintenant créé sans codec
  (`avformat_new_stream(ctx, NULL)` via `add_stream(None::<Codec>)`), ses
  `codecpar` sont copiés (`codec_tag = 0`) et la seule question posée au
  conteneur est `avformat_query_codec` (MP4 accepte VP9/AV1/HEVC/H.264 +
  AAC/Opus ; sinon MKV). Tests unitaires : VP9+Opus, VP9+AAC, AV1+Opus,
  HEVC+AAC et H.264+AAC vers MP4 **et** MKV (fixtures de 80 Ko au total),
  passés contre le FFmpeg système **et** le lite ; test réseau ignoré sur le
  reel Instagram réel, lancé une fois. La durée inconnue d'Instagram
  (`duration: null` dans yt-dlp) n'est plus affichée « 0:00 » mais « ? », comme
  Tauri.
- Découpe : image clé précédente. MP4 (edit list) tient la durée demandée ;
  Matroska commence à l'image clé et peut durer jusqu'à un GOP de plus. Ce
  compromis de copie de flux est documenté dans l'en-tête du module et testé :
  `cuts_a_keyframe_aligned_excerpt_within_100ms` (GOP 500 ms, 1,5 s → 4 s,
  MP4 **et** MKV = 2,5 s ±100 ms) et
  `matroska_unaligned_cuts_start_at_the_previous_keyframe` (GOP 1 s : MP4
  2,5 s, MKV 3,0 s).
- `chat_video` télécharge désormais deux flux (`ytdlp::media`), assemble en
  MP4 (ou MKV si le codec vidéo ne rentre pas dans MP4), puis découpe
  localement. `imports.rs` télécharge l'audio entier puis le fait couper par
  `sion_audio_encode_v1` ; l'import de mème télécharge vidéo+audio et les
  assemble en MKV avant `meme_prepare`.
- Aucune option ffmpeg vers yt-dlp : `--download-sections`,
  `--force-keyframes-at-cuts`, `--merge-output-format`, `--ffmpeg-location`,
  `--postprocessor-args` et `--downloader-args` supprimés ;
  `--hls-prefer-native` ajouté. Les fichiers réels sont découverts sur le
  disque (jamais le code de sortie ni `after_move`, cf. annexe C.5).
- Message explicite : `extVideo.fullDownload` (taille estimée) dans l'import
  vidéo dès qu'une plage est demandée ; `url_import_downloads_the_whole_media`
  dans l'import de board.
- **Critère atteint** : 6 tests unitaires dans `remux.rs` (MKV/MP4, découpe,
  Opus→AAC, audio interne, annulation sans `.part`) ; test GPUI
  `remux_joins_and_cuts_through_the_native_module` (aller-retour ABI réel,
  progression 0→2 500 000 µs) ; test `chat_video` sur le faux yt-dlp (deux
  téléchargements + un combiné, aucun argument ffmpeg) ; test `imports` URL
  audio (téléchargement entier + coupe Opus) ; test réseau **réel** ignoré par
  défaut `real_short_youtube_download_is_joined_and_cut_without_ffmpeg`. Ce
  dernier a été lancé sur `https://www.youtube.com/watch?v=jNQXAC9IVRw` avec
  un `PATH` ne contenant que `yt-dlp`, `python3`, `node`, `deno`, `bun` et
  `tools::set("ffmpeg", "/nonexistent/ffmpeg")` : deux flux téléchargés,
  MP4 de 6,000 s ±100 ms avec audio. `run-gpui.sh --test -- --test-threads=1`
  → **277 passed, 0 failed, 3 ignored** ; `--check` vert ; traductions
  **1161 clés** FR/EN. `check-gpui-video-import.py` (Xvfb + Lavapipe) :
  remux natif 4 s avec audio, plage 5→20 s découpée à 15 s, aucun
  `--download-sections`, annulations et portées intactes ; `chat-media` et
  `composeur` verts (une relance chacun sur leurs assertions intermittentes
  connues).
- **Appels `ffmpeg` restants après ce lot**, par lot qui les supprimera :
  - lot 5 : `chat_video.rs` (conversion et essais d'encodeurs) ;
  - lot 6 : `imports.rs` (`meme_prepare`) ;
  - lot 7 : `voice.rs` (caméras, via `camera_capture.rs` partagé) ;
  - lot 8 : `tools.rs`, `config.rs`, `settings_backend.rs`,
    `ui/advanced_settings.rs`, `ui/dialogs.rs`, `ui/mod.rs` (outil et
    `ffmpeg_path`) ;
  - hors exécution : `prepare-gpui-sounds.py`, fixtures de contrôles,
    `check-gpui-video-import.py` (outillage de développement).
- Limites : le réseau réel n'a été exercé que sur une URL courte ; Matroska ne
  peut pas rendre une plage exacte sans réencodage vidéo (lot 5) ; aucune
  vérification Windows.

### Lot 5 — Conversion vidéo (3–4 j) — **FAIT le 17 novembre 2026**

Fichiers : `crates/sion-video/src/{encode.rs,abi.rs,lib.rs}`,
`sion-gpui/src/{chat_video.rs,video_loader.rs}`,
`crates/sion-video/tests/fixtures/fixture-av-320x240.mp4`.

- `sion_video_encoders_v1` ouvre réellement chaque encodeur de la politique
  (`libsvtav1`, `libaom-av1`, `libopenh264`, `mpeg4`, `aac`) et rend un JSON
  `{"video":[{name,codec,usable,error}],"audio":[…],"hardware":{…}}` : un
  encodeur seulement *listé* par le build est marqué `usable:false` avec son
  erreur. Plus de `ffmpeg -encoders`, plus d'essai `-f lavfi -f null -`.
- `sion_video_encode_v1(input, output, codec, kbps, max_side, max_fps,
  start_ms, duration_ms, codec_audio, kbps_audio, progress, cancel)` décode,
  met à l'échelle (`swscale`, plus grand côté borné, dimensions paires, jamais
  d'agrandissement), plafonne la cadence (trames en trop jetées, jamais
  dupliquées), convertit en `yuv420p`, encode, muxe et écrit un fichier
  temporaire renommé à la fin (0600). Le conteneur suit l'extension de sortie
  (`mp4` avec `+faststart`, `mkv`/`webm` sinon) : la signature de §7 est
  conservée telle quelle, sans paramètre de conteneur.
- Progression `done_us/total_us` toutes les 100 ms de média (601 rapports sur
  le reel de 60 s) et `cancel` pollé à chaque paquet et à chaque dixième
  image ; une annulation rend `Ok` sans sortie visible ni `.part`.
- `chat_video.rs` : la **politique** reste là (part audio 96/32 kbit/s, budget
  = `limite × 8 × 0,86 / durée − audio`, plafond
  `debit_selon_resolution`, deux essais à `budget` puis `budget × 2/3`,
  vérification de la taille réelle). Les **essais processus** disparaissent :
  l'ordre est `libsvtav1`, `libaom-av1`, `libopenh264`, `mpeg4`, filtré par
  `encoders()` ; `tools::resolve("ffmpeg")` n'est plus lu par ce module.
- **Découpe exacte en MKV** : quand la copie de flux ne rentre pas dans MP4
  (VP8/VP9…), le repli Matroska assemble **sans couper** puis
  `sion_video_encode_v1` coupe et borne la taille en une passe (la coupe est
  alors exacte, Matroska n'ayant pas d'edit list) ; si l'encodage échoue, la
  coupe sur image clé du lot 4 est rejouée comme avant.
- **Preuves** (fixture générée une fois avec le `ffmpeg` système dans
  `~/.hermes/cache/scratch/sion-lot5`, jamais utilisée par les tests) : reel
  `testsrc2` 1920×1080 30 im/s 60 s + sinus AAC, 222 331 378 o :

  | Cas | Avant | Après | Codec | Durée | Encodage | Débit vidéo+audio |
  |---|---|---|---|---|---|---|
  | limite 20 Mio, AV1 | 212,0 Mio | **16,55 Mio** (17 350 211 o) | AV1 `libsvtav1` preset 8, `lp=4` | 60,01 s | **18,6 s** (125,7 s CPU ≈ 6,7 cœurs, `nice 15`) | 2 313 kbit/s pour 2 291 visés (+1,0 %) |
  | limite 20 Mio, repli | 212,0 Mio | **16,50 Mio** (17 300 271 o) | MPEG-4 `mpeg4` | 60,01 s | **11,6 s** (14,1 s CPU, 1 cœur) | 2 306 kbit/s (+0,7 %) |

  Les deux sorties sont relues par le module lui-même : `sion_video_info_v1`
  rend 1920×1080, audio=1, 60 010 ms, et `sion_video_play_v1` décode 720 images
  (échantillonnage 12 im/s). **OpenH264 est absent** du FFmpeg système que le
  module lie sur cette machine (le build Arch ne le compile pas), donc le repli
  effectif y est MPEG-4 ; sur le build BtbN LGPL de l'annexe C.4, OpenH264
  s'ouvre et passe avant lui. Le débit d'un AV1 à 300 kbit/s sur un clip
  synthétique 320×180 dépassait la cible de 33 % — mesuré identique avec
  `ffmpeg -c:v libsvtav1 -b:v 300k` : c'est le plancher de QP de l'encodeur,
  pas la conversion.
- **Tests** : `sion-video` 22 tests (dont 8 pour `encode` : liste des encodeurs
  réellement ouvrables, fichier court 2 s 320×240 relu par la sonde native,
  repli MPEG-4 à ±15 % du débit demandé, échelle 160×120 + cadence 12, MKV,
  annulation sans sortie ni `.part`, refus des entrées invalides, calcul des
  bornes) ; GPUI `video_loader::encode_tests` (ABI réelle : liste puis
  conversion 160×120/12 im/s et 6 images relues) et
  `chat_video::tests::oversized_video_is_encoded_to_a_valid_bounded_file_using_its_actual_duration`
  (source 1,5 Mio produite par le module, convertie sous 700 Kio, durée et
  dimensions vérifiées).
- **Aucun `ffmpeg`** : la suite GPUI complète (278 passed, 0 failed,
  3 ignored) passe avec un `PATH` ne contenant que des liens vers `python3`,
  `sh`, `env` et les outils de base — `command -v ffmpeg` et `ffprobe` y
  échouent. `run-gpui.sh --check` vert, traductions 1161 clés (aucune clé
  ajoutée).
- **Bruit** : SVT-AV1 v3 imprime sa bannière de configuration sur `stderr`
  (~30 lignes) à chaque ouverture, y compris avec `log-level=0` ; elle finit
  dans le journal de l'application. Rien dans le code ne peut la taire sans
  rediriger `stderr` du processus. **Corrigé au lot 6** : `SVT_LOG=1` (variable
  lue par SVT à l'initialisation du handle, posée par `decode::initialize()`)
  supprime la bannière et laisse passer les erreurs — mesuré, 44 lignes → 0.
- **Appels `ffmpeg` restants après ce lot**, par lot qui les supprimera :
  - lot 6 : `imports.rs` (`meme_prepare`, module partagé avec Tauri) ;
  - lot 7 : `voice.rs` (caméras, via `camera_capture.rs` partagé) ;
  - lot 8 : `tools.rs`, `config.rs`, `settings_backend.rs`,
    `ui/advanced_settings.rs`, `ui/dialogs.rs`, `ui/mod.rs` (outil et
    `ffmpeg_path`) ;
  - hors exécution : `prepare-gpui-sounds.py`, fixtures de contrôles,
    `check-gpui-video-import.py`.
- **Lot 5b (optionnel, 3–5 j)** : matériel via FFI `hwcontext`, ou worker
  ré-exécuté ; décision séparée. **Rien n'a été fait** : `sion-video` reste
  logiciel et `encoders()` rend `"hardware": {"supported": false}`. Les
  encodeurs matériels restent donc listés par FFmpeg et inutilisables ; les
  essais par processus qui les écartaient ont disparu avec la conversion
  processus, ce qui est sans effet tant que le module ne les ouvre pas.

### Lot 6 — Mèmes (3–4 j) — **FAIT le 17 novembre 2026**

Fichiers : `crates/sion-video/src/{meme.rs,abi.rs,lib.rs,decode.rs,encode.rs}`,
`sion-gpui/src/{imports.rs,video_loader.rs,backend.rs}`,
`crates/sion-inference/src/lib.rs` (accesseur d'annulation),
`crates/sion-video/tests/fixtures/meme-*`.

- `sion_video_meme_v1` (type `MemeFn`, chargement optionnel) prépare le mème
  dans le module : sonde native, début borné à `total − 100 ms`, durée ramenée
  entre 300 ms et la limite, GIF transparent par `palettegen`/`paletteuse` avec
  la cadence source (chaque paquet porte sa durée en centisecondes), passes
  `libopenh264` 1800/900 kbit/s puis `mpeg4` 1200/600 kbit/s à 480/360 px via
  `sion_video_encode_v1`, vignette WebP `libwebp` qualité 55 (repli JPEG
  `mjpeg`), JSON identique à `PreparedMeme`, fichiers 0600 supprimés si une
  passe échoue ou si l'appel est annulé.
- `imports.rs` n'appelle plus `sion-inference::meme_prepare` ni
  `tools::resolve("ffmpeg")` ; il passe `start_ms`/`duration_ms` et les bornes
  (`abi::MEME_MAX_*`) en JSON d'options, remappe le JSON vers les champs
  d'import et transmet `MediaJob::cancellation()` (nouvel accesseur ; la
  politique Tauri de `meme_prepare` n'est pas touchée). Les deux dernières
  références à `meme_prepare::MAX_BYTES` (`imports.rs`, `backend.rs`) passent
  sur la constante partagée d'`abi.rs`.
- `sion-inference::meme_prepare` reste **intact** pour Tauri (aucune ligne
  modifiée dans le module ; seul un accesseur additif a été ajouté à
  `MediaJob`).
- **Bannière SVT-AV1** : `decode::initialize()` pose `SVT_LOG=1` (si l'appelant
  ne l'a pas déjà fixé) avant toute ouverture d'encodeur. Mesuré : sur un
  encodeur ouvert après chargement de `libavcodec`, `SVT_LOG=1` fait passer la
  bannière de 44 lignes à **0** tout en laissant les vraies erreurs
  (`Svt[error]: …` reste). Le journal de l'utilisateur ne reçoit plus la
  configuration d'encodage à chaque conversion ou mème.

**Critère atteint** : les tests de `meme_prepare` passent contre la nouvelle
fonction, avec en plus le GIF à faible cadence resté animé :

- `crate::meme` (9 tests) : source non média refusée sans sortie et sans
  toucher la source ; annulation (fichiers partiels supprimés) ; vidéo 12 s
  ramenée à 10 s, 480×270, ≤ 3 Mio, vignette WebP, source identique octet pour
  octet, extrait 500 ms à 400–600 ms ; 60 im/s conservé (76 images, dernière
  image bleue) ; GIF transparent (alpha 0 au coin, 255 sur la pastille, 10
  images) ; GIF à 5 im/s (10 images, écarts de 200 ms) ; quantiseur de repli
  (index 0 transparent, cube 6×6×6) ; vignettes WebP (alpha) et JPEG (plein cadre) complètes ; bornes/JSON des options.
- `video_loader::meme_tests` (1 test GPUI, ABI réelle) : GIF transparent préparé
  et relu par le lecteur du module (alpha [0, 255]), vidéo 10 s bornée à
  480×270/≤ 3 Mio avec vignette, 6 images relues.
- `cargo test` de `sion-video` : **31 passed, 0 failed, 1 ignored** (22 avant
  le lot). Suite GPUI : **279 passed, 0 failed, 3 ignored**, dont la même suite
  avec un `PATH` de liens symboliques **sans `ffmpeg` ni `ffprobe`** (279
  passed). Traductions : **1161 clés** FR/EN (aucune clé ajoutée).

**Tableau avant/après** (17 novembre 2026, fixtures générées une fois avec le
`ffmpeg` système dans `~/.hermes/cache/scratch/sion-lot6/fixtures`, sorties et
`measure.json` dans le même scratch). « Avant » = les lignes de commande
exactes de `meme_prepare` avec le `ffmpeg` que GPUI résolvait
(`~/.local/bin/ffmpeg`, build BtbN GPL avec x264) ; « Après » =
`sion_video_meme_v1` du module, appelé par `ctypes` sur les mêmes fixtures et
les mêmes plages. Dimensions, cadence, images, durée et taille sont relues par
`ffprobe` **dans le scratch uniquement** ; l'alpha est lu sur la première
image RGBA décodée.

| Cas | Avant (meme_prepare) | Après (module) | Verdict |
|---|---|---|---|
| GIF transparent, 0–1 s | 1 459 o ; 64×64 ; 10 im/s ; 10 images ; 1 000 ms ; alpha coin 0 / pastille 255 ; vignette WebP animée 2 596 o | 1 411 o ; 64×64 ; 10 im/s ; 10 images ; 1 000 ms ; alpha 0 / 255 ; vignette WebP fixe 222 o | conforme (−3 %, alpha et animation identiques) |
| GIF 5 im/s, 0–2 s | 2 013 o ; 64×64 ; 5 im/s ; 10 images ; 2 000 ms ; vignette 4 768 o | 1 965 o ; 64×64 ; 5 im/s ; 10 images ; 2 000 ms ; vignette 122 o | conforme (−2 %, animation conservée) |
| Vidéo 12 s → 10 s, début 1 s | 6 221 o ; 480×270 ; 12 im/s ; 120 images ; 10 000 ms ; x264 CRF 26 ; vignette 28 770 o | 37 541 o ; 480×270 ; 12 im/s ; 120 images ; 10 000 ms ; MPEG-4 1200 kbit/s ; vignette 796 o | conforme (≤ 3 Mio, mêmes dimensions/cadence/durée) |
| Vidéo, extrait 500 ms | 2 896 o ; 480×270 ; 12 im/s ; 6 images ; 500 ms ; vignette 5 070 o | 9 698 o ; 480×270 ; 12 im/s ; 6 images ; 500 ms ; vignette 796 o | conforme (durée exacte) |
| Vidéo 60 im/s, 0,517–1,774 s | 3 427 o ; 32×32 ; 60 im/s ; 76 images ; 1 267 ms ; vignette 1 424 o | 1 837 o ; 32×32 ; 60 im/s ; 76 images ; 1 266 ms ; vignette 80 o | conforme (cadence et dernière image conservées) |

Les écarts de taille viennent de l'encodeur : l'« avant » utilise `libx264`
(présent dans le `ffmpeg` GPL de la machine), l'« après » le repli `mpeg4`
parce que le FFmpeg **système** lié par le module n'a pas OpenH264. Sur le lot
BtbN LGPL livré, OpenH264 est présent et passe avant MPEG-4. La vignette est
désormais une image **fixe** : GPUI ne joue pas les WebP animés de toute
façon, et le contrat `apercu`/`apercu_mime` ne change pas.

**Appels `ffmpeg` restants après ce lot**, par lot qui les supprimera :

- lot 7 : `voice.rs` (caméras, via `camera_capture.rs` partagé) ;
- lot 8 : `tools.rs`, `config.rs`, `settings_backend.rs`,
  `ui/advanced_settings.rs`, `ui/dialogs.rs`, `ui/mod.rs` (outil et
  `ffmpeg_path`) ;
- hors exécution : `prepare-gpui-sounds.py`, fixtures de contrôles,
  `check-gpui-video-import.py`, `check-gpui-memes.py` (outillage de
  développement) ;
- aucun autre : la préparation de mème ne résout plus `ffmpeg` et aucun
  `Command` n'est lancé pour elle.

**Non-régression graphique** (Xvfb + Lavapipe, `SION_GPUI_HEADLESS=1`) :
`check-gpui-memes.py --require-native` vert sur ses quatre cas X11
(`x11-video` 3 317 ms, `x11-cancel` 1 201 ms, `x11-gif` 1 049 ms,
`x11-slow` 1 731 ms), aucun enfant `ffmpeg`/`ffprobe` ; `check-gpui-imports.py`
vert (memeboard et soundboard, préparation unique, vignette décodée,
annulation) ; `check-gpui-video-import.py` vert après une relance sur
l'assertion de clic instable déjà connue (`video-url`) ; `check-gpui-images.py`
(memeboard, 1600 entrées) vert. Aucun `[panic]` dans les journaux.

**Limites** : la vignette est fixe (pas de WebP animé) ; l'encodage effectif
sur la machine d'essai est MPEG-4 (OpenH264 absent du FFmpeg système, comme au
lot 5) ; la qualité des passes MPEG-4 repose sur un débit (1200/600 kbit/s) et
non sur les `-q:v 6/12` d'origine, le point d'entrée partagé étant piloté au
débit ; aucun essai Windows ; le GIF à 60 im/s n'a pas été mesuré (le format
GIF est limité à 2 cs par image par le muxeur).

### Lot 7 — Caméras (3–4 j)

**Fait le 17 novembre 2026.** Fichiers : `crates/sion-video/src/camera.rs`
(nouveau), `abi.rs` (entrées caméra et géométrie), `lib.rs` (exports),
`decode.rs` (`avdevice` dans `check_v1`), `Cargo.toml` (feature `device`
permanente), `sion-gpui/src/camera.rs` (nouveau), `video_loader.rs`
(`cameras`/`camera` optionnels), `voice.rs` (trois sites), `main.rs` (le
`#[path]` vers `src-tauri/src/camera_capture.rs` disparaît), `run-gpui.sh`
(`pkg-config` exige `libavdevice`).

- `sion_video_cameras_v1` (Linux : sysfs + `VIDIOC_QUERYCAP` existant ;
  Windows : `avdevice_list_input_sources` dshow),
  `sion_video_camera_v1` (v4l2/dshow → I420 1280×720 à 30 im/s). Signatures et
  options : § 7, état au lot 7.
- `src-tauri/src/camera_capture.rs` n'est pas modifié et n'est plus compilé
  par GPUI ; Tauri garde son processus (`meme_capture`/`camera_capture`
  restent dans son binaire).

**Mesures réelles (Logitech C920, 17 novembre 2026).** La caméra est libre
pendant les essais (`fuser /dev/video0` vide avant et après chaque capture, y
compris après arrêt) ; `v4l2-ctl --list-devices` montre une seule webcam avec
`/dev/video0`, `/dev/video1` et `/dev/media0`.

| Contrôle | Résultat |
|---|---|
| Liste (module) | `[{id:"/dev/video0", label:"HD Pro Webcam C920", front:false}]` — le nœud `video1` est écarté comme dans l'ancien chemin |
| Capture 3 s (fenêtre à partir de la première image) | **92 images en 3,141 s** (29,29 im/s ; PTS 30,0 im/s), toutes `1280×720`, `1 382 400` octets |
| I420 | Y 921 600 / U 230 400 / V 230 400 octets ; Y 1…27 (pièce sombre, lentille couverte), U/V de moyenne 128,01 et non constants ; première image convertie en PNG et regardée |
| CPU natif (module + rappels, 3 s de flux) | **0,320 s CPU = 10,0 % d'un cœur** (rappels sans copie) ; 0,376 s / 12,0 % avec la copie Python de chaque image |
| CPU ancien processus `ffmpeg` (même commande, même mode, 3 s) | **0,34 s CPU = 10,8 %** (auto-threads) ; 0,33 s / 10,3 % avec `-threads 1 -filter_threads 1` |
| Débranchement simulé (`/dev/video99`) | code `-1`, erreur **58 octets** : `Open camera /dev/video99: No such file or directory`, aucune panique |
| Arrêt | retour sur `cancel`, descripteur libéré (`fuser` vide), réouverture immédiate réussie par le test GPUI |

La cadence de la caméra en basse lumière est ~15 im/s uniques ; le filtre
`fps=30` les duplique (92 images de sortie pour 47 paquets). La copie I420 du
module est faite en trois `memcpy` (une par plan) ; une première version
copiant ligne par ligne en build debug coûtait 4,9 ms/image et portait le CPU
à 23 %, la version finale est sous l'ancien processus.

**Tests.** `crates/sion-video` : 5 tests caméra (filtre `VIDIOC_QUERYCAP` avec
nœud de métadonnées, copie I420 avec lignes rembourrées, options bornées et
typées, `/dev/video99` en erreur courte, liste sans doublon) — **36 passed,
0 failed, 1 ignored** au total avec la crate. GPUI : test ABI
`video_loader::camera_tests::camera_listing_and_the_missing_device_error_go_through_the_native_module`
et test ignoré de bout en bout
`camera::tests::real_camera_reaches_the_video_source_and_releases_the_device`
(module → `Latest` → effets → `NativeVideoSource`, puis `Drop` et réouverture ;
lancé à la main : **1 passed en 1,73 s**). Suite complète :
`run-gpui.sh --test -- --test-threads=1` → **278 passed, 0 failed, 4 ignored**
(les deux tests de parsing dshow/avfoundation de `camera_capture.rs` partent
avec le module, remplacés par le test de filtre du module) ; la même suite
passe avec un `PATH` de liens symboliques **sans `ffmpeg` ni `ffprobe`** ;
`--check` vert ; `check-gpui-translations.py` **1161 clés** (aucune ajoutée).

**Appels `ffmpeg` restants après ce lot**, par lot qui les supprimera :

- lot 8 : `tools.rs` (`status()` exécute encore `ffmpeg -version` et
  `resolve("ffmpeg")`), `config.rs`, `settings_backend.rs`,
  `ui/advanced_settings.rs`, `ui/dialogs.rs`, `ui/mod.rs` ;
- hors exécution : `prepare-gpui-sounds.py`, fixtures de contrôles,
  `check-gpui-video-import.py`, `check-gpui-memes.py` ;
- aucun autre : plus aucune commande `ffmpeg` n'est lancée pour la liste ou la
  capture des caméras.

**Limites** : Windows (`dshow`) est écrit derrière `cfg(windows)` et suit la
même ABI, mais n'a pas été compilé ni exécuté ici ; le débranchement réel n'est
pas provoqué (nœud inexistant à la place) ; la pièce d'essai est sombre, donc
la preuve visuelle est une image 1280×720 presque noire dont la structure I420
et les statistiques de plans sont valides. L'aperçu dans un appel réel demande
un second participant et n'est pas couvert par les harnais.

### Lot 8 — Suppression de l'outil (1 j) — **FAIT le 17 novembre 2026**

Fichiers : `tools.rs`, `config.rs`, `ui/advanced_settings.rs`,
`ui/dialogs.rs`, `ui/mod.rs`, `settings_backend.rs`, `video_loader.rs`,
`main.rs`, `crates/sion-video/src/encode.rs`, locales natives FR/EN,
`build-scripts/check-gpui-settings.py`, `build-scripts/check-gpui-advanced.py`.
- Retirer ffmpeg/ffprobe de la résolution, des réglages, de l'UI, des cartes
  de diagnostic.
- **Critère** : `grep -rn '"ffmpeg"\|"ffprobe"' sion-gpui/src` vide (hors
  commentaires et tests historiques) ; `tools::status()` ne rend que `yt-dlp` ;
  un profil ancien avec `ffmpeg_path` se charge sans erreur.

**Fait.** `tools` ne connaît plus qu'un programme : `PATHS` est un tableau à une
entrée, `configure` ne lit que `ytdlp_path`, `index("ffmpeg")` n'existe plus et
`status()` ne teste que `yt-dlp --version` (test
`tools::tests::status_reports_the_only_external_tool` : une seule clé).
`Preferences` perd `ffmpeg_path` ; serde ignore les clés inconnues, donc un
profil qui la porte encore se charge **entier** (thème, serveur, brouillons,
`ytdlp_path`…), et le premier enregistrement réécrit le fichier sans elle —
prouvé par `config::tests::legacy_profile_with_an_ffmpeg_path_still_loads_every_other_setting`
sur un JSON réel. La carte ffmpeg des Réglages avancés est remplacée par une
carte **lecture seule « Module vidéo intégré »** (`render_video_module_card`) :
état `sion_video_check_v1` (vert/rouge avec le message d'erreur du module), versions
FFmpeg réellement liées (`avcodec`/`avformat`/`avdevice`, lues par `dlsym` sur
le handle du module — `Decoder::libraries()`), et encodeurs utilisables rendus
par `sion_video_encoders_v1` sous forme de codecs (AV1, H.264, MPEG-4, AAC,
Opus). Aucun champ, aucun bouton Parcourir, aucun bouton de mise à jour. Le
statut est calculé une fois par processus (`video_loader::status()`, mis en
cache) et joint à `Query::Models` par `settings_backend` sous `video_module` ;
l'inventaire de la page À propos ne porte plus que le champ yt-dlp. Les clés
natives `ffmpegPath`/`ffmpegHint` sont supprimées et remplacées par
`videoModule*` FR/EN. `sion_video_encoders_v1` sonde désormais aussi `libopus`
avec le format qu'il accepte (s16 packed) : la carte affiche donc Opus, et
l'encodage de conversion reste limité aux encodeurs au format `f32` planaire
(AAC seul), comme avant. `probe_video` (mort, signé `_ffmpeg`) est supprimé de
`main.rs`, et le test réseau ignoré de `chat_video` ne fabrique plus de faux
chemin ffmpeg. Vérifications : `grep -rn '"ffmpeg"\|"ffprobe"' sion-gpui/src`
**vide** ; `--check` vert ; `--test -- --test-threads=1` → **282 passed,
0 failed, 4 ignored**, y compris avec un `PATH` sans `ffmpeg` ni `ffprobe` ;
`cargo test --lib` de `sion-video` → 36 passed, 0 failed, 1 ignored ;
traductions **1167 clés** FR/EN ; `check-gpui-settings.py` FR et EN verts
(carte du module contenue dans sa carte et dans le panneau de 280 px, aucun
champ ffmpeg, `tools` = `{yt-dlp}`) ; captures `settings-advanced-module.png`
et `en/advanced-module-en.png` regardées ; `check-gpui-video-import.py`,
`check-gpui-memes.py --require-native`, `check-gpui-chat-media.py` (une relance
sur son `assert rows` intermittent connu) et `check-gpui-ui.py camera` verts ;
aucun `[panic]`. Limite : `check-gpui-advanced.py` vérifie la nouvelle carte et
la disparition du champ, mais son parcours de purge reste instable sous
Lavapipe (échec « Cache non vidé » / saisie yt-dlp non reproductible d'une
passe à l'autre), sans rapport avec ce lot.

### Lot 9 — Windows (3–5 j) — **écrit et prouvé par cross-build le 17 novembre 2026 ; validation sur Windows réel à faire**

Fichiers : `build-scripts/build-gpui-video.ps1`, `build-scripts/package-gpui.ps1`,
`build-scripts/build-gpui-video-win.sh`, `crates/sion-video/examples/smoke.rs`,
`sion-gpui/src/video_loader.rs`, `crates/sion-video/{abi.rs,lib.rs,camera.rs,Cargo.toml}`,
`.github/workflows/ci.yml` (job `gpui-windows-video`).

**Compilation croisée (Linux → `x86_64-pc-windows-gnu`).** Variables exactes :

```sh
FFMPEG_DIR=$S/ffmpeg-n9.0-latest-win64-lgpl-shared-9.0
BINDGEN_EXTRA_CLANG_ARGS_x86_64_pc_windows_gnu=\
  "--target=x86_64-w64-mingw32 -I$S/win-stubs -I/usr/x86_64-w64-mingw32/include"
CARGO_TARGET_DIR=$S/target
nice -n 15 cargo build --release --lib --example smoke \
  --manifest-path crates/sion-video/Cargo.toml --target x86_64-pc-windows-gnu -j4
```

Le lot BtbN (SHA-256 `80b2e241…c059`, revérifié) fournit `lib/*.dll.a` en plus
des `.lib`, donc mingw lie sans conversion. `sion_video.dll` produit :
**≈ 997 Ko** (996 913–996 929 o selon le build), imports = les sept DLL `av*/sw*` + KERNEL32/UCRT, exports =
`check`, `versions`, `info`, `play`, `play_vfr`, `audio_play`, `audio_decode`,
`audio_encode`, `remux`, `encoders`, `encode`, `meme`, `cameras`, `camera`.

Deux obstacles corrigés :
- **bindgen/mingw** : les `d3d11.h`/`d3d12.h` de mingw incluent `windows.h`
  avant leur garde, que le wrapper de `ffmpeg-sys-next` définit pour éviter le
  SDK. Sans stubs vides, bindgen parse `winnt.h`/AVX-512 et génère
  `__tile1024i_str` (`packed` + `align`) → `E0587` puis `E0080`. Le script
  `build-gpui-video-win.sh` crée `d3d11.h`, `d3d12.h`, `d3d12sdklayers.h`,
  `d3d12video.h`, `initguid.h` vides et les met en tête de `-I`.
- **cdylib et example** : `cargo build --example smoke` ne construit pas la
  cdylib ; il faut `--lib --example smoke`.

**Chargement.** `video_loader::open()` sous Windows utilise
`LoadLibraryExW` via `libloading::os::windows::Library::load_with_flags` avec
`LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS`
(0x100 | 0x1000). `module_path()` cherche `sion_video.dll` **à côté de l'exe**,
puis dans `sion-gpui-libs/`. Linux garde `sion-gpui-libs/libsion_video.so` +
`RTLD_DEEPBIND`. `cargo check` du module `video_loader` isolé pour
`x86_64-pc-windows-gnu` : vert. Preuve d'exécution sous Wine 11.19
(`video-loader-check.exe`) : `available=true`, `"ok":true`, module trouvé
d'abord à côté de l'exe puis dans `sion-gpui-libs`, versions
`63.1.102`. Le binaire GPUI complet, lui, ne cross-compile pas : `webrtc-sys`
0.3.49 compile ses sources C++ avec des drapeaux MSVC
(`/std:c++20`, `/EHsc`) passés à `x86_64-w64-mingw32-g++`, qui les prend pour
des fichiers :
`x86_64-w64-mingw32-g++: error: /std:c++20: linker input file not found`. Ce
n'est pas notre code ; le job CI Windows natif (MSVC) construit, lui, la bonne
cible.

**Deux défauts trouvés par l'exécution Windows/Wine, corrigés :**
1. **Versions null** : `Decoder::libraries()` lisait `avcodec_version` par
   `dlsym` sur le handle du module ; sous Windows, `GetProcAddress` ne cherche
   pas dans les dépendances. Nouvelle entrée `sion_video_versions_v1` (voir
   § 7), utilisée en repli : la carte des Réglages affiche à nouveau
   `avcodec 63.1.102 · avformat 63.1.102 · avdevice 63.1.102`.
2. **Micros listés comme caméras** : `avdevice_list_input_sources` sur `dshow`
   renvoie aussi les entrées audio (six micros autour de la C920 sous Wine).
   La liste filtre sur `media_types` quand FFmpeg les renseigne, sinon sur le
   GUID de catégorie DirectShow `CLSID_VideoInputDeviceCategory`
   (`860bb310-5d01-11d0-bd3b-00a0c911ce86`) encodé dans l'id
   `@device_cm_{GUID}\…`. Résultat Wine : une seule caméra.

**Test de fumée Wine 11.19, sortie brute (fixture H.264 320×180, 6 s) :**

```
[smoke] check: code=0 err=""
[smoke] versions: code=0 json={"avcodec":"63.1.102","avdevice":"63.1.102","avformat":"63.1.102"}
[smoke] info fixture-video-h264.mp4: code=0 duration_ms=6000 width=320 height=180 audio=0
[smoke] play fixture-video-h264.mp4: code=0 frames=1 first=(width=640 height=360 stride=2560 length=921600)
[smoke] encoders: code=0 — libsvtav1, libaom-av1, libopenh264, mpeg4 ; aac, libopus
[smoke] cameras-json: [{"id":"@device_cm_{860BB310-…}\\video0","label":"HD Pro Webcam C920"}]
[smoke] encode "libsvtav1" -> out\smoke-av1.mp4: code=0 bytes=38336
[smoke] info out\smoke-av1.mp4: code=0 duration_ms=750 width=320 height=180
[smoke] play out\smoke-av1.mp4: code=0 frames=1 (640×360, 921600 o)
[smoke] encode "libopenh264" -> out\smoke-h264.mp4: code=0 bytes=29223
[smoke] info/play out\smoke-h264.mp4: code=0 duration_ms=750
[smoke] OK
```

Ce que Wine ne prouve pas : les pilotes dshow réels, la capture d'une webcam
physique (Wine relaie les périphériques de l'hôte), le rendu GPUI Windows et
la présence de `sion-gpui.exe`.

**Empaquetage.** `build-gpui-video.ps1` compile le module (MSVC natif),
copie `sion_video.dll` + les sept DLL dans `<target>\release\sion-gpui-libs`
(148,4 MiB mesurés), avec `FFMPEG-BUILD.txt` et `FFMPEG-LICENSE.txt`.
`package-gpui.ps1` construit `sion-gpui.exe`, assemble le dossier, **échoue**
si une des huit DLL manque ou si `ffmpeg.exe`/`ffprobe.exe`/`ffplay.exe`
apparaît, vérifie les imports avec `dumpbin` s'il est présent, puis produit
`sion-gpui-windows-x64.zip` + `.sha256`. `build-gpui-video-win.sh` est
l'équivalent Linux : téléchargement SHA-256, stubs d3d, build, staging,
`--smoke` sous Wine (prouvé de bout en bout).

**CI.** Job `gpui-windows-video` dans `ci.yml` : `windows-latest`, BtbN
téléchargé et vérifié par SHA-256 (échec explicite si upstream change), build
du module, build du test de fumée, exécution avec un `PATH` réduit à
System32 (aucun ffmpeg externe joignable), encodage AV1 + H.264 relu, liste
caméras, contrôle des sept DLL et absence de programme ffmpeg. **Workflow
écrit et validé syntaxiquement (`yaml.safe_load`) mais pas poussé ni exécuté ;
`actionlint` absent de cette machine.**

**Checklist de validation sur Windows réel** (critère du lot, non vérifiable
depuis Linux) :

```powershell
# 1. Lot FFmpeg : hash identique à l'annexe C.
$zip = "$env:TEMP\ffmpeg-n9.0-latest-win64-lgpl-shared-9.0.zip"
Invoke-WebRequest "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-n9.0-latest-win64-lgpl-shared-9.0.zip" -OutFile $zip
(Get-FileHash $zip -Algorithm SHA256).Hash.ToLower()
# attendu 80b2e241f49a06b73e085fe0100382b28d37a39eea17c7f0c94d4a64eff0c059

# 2. Build + paquet.
Expand-Archive $zip "$env:TEMP\ffmpeg-win64" -Force
$ff = (Get-ChildItem "$env:TEMP\ffmpeg-win64" -Directory | Select-Object -First 1).FullName
.\build-scripts\build-gpui-video.ps1 -FFmpegDir $ff
.\build-scripts\package-gpui.ps1 -FFmpegDir $ff

# 3. Autonomie : aucune trace d'un programme ffmpeg.
where.exe ffmpeg            # doit echouer
Get-ChildItem dist\gpui -Recurse -Filter ffmpeg.exe   # doit etre vide
dumpbin /dependents src-tauri\target\release\sion-gpui-libs\sion_video.dll
# attendu : avcodec-63, avdevice-63, avfilter-12, avformat-63, avutil-61,
#           swresample-7, swscale-10

# 4. Lancer le paquet, puis dans Reglages > Avance :
#    carte « Module video integre » verte, versions 63.1.102, encodeurs
#    AV1 et H.264 visibles.

# 5. Lire dans le chat une video AV1 puis une H.264 (et leurs vignettes).

# 6. Camera : liste une seule webcam, capture visible, ~30 im/s.

# 7. Meme : preparer un meme depuis une video (H.264/OpenH264) et depuis un
#    GIF ; verifier que le fichier produit se lit.

# 8. Test de fumee natif, sans ffmpeg dans le PATH :
#    copier sion-gpui-libs\*.dll + examples\smoke.exe + la fixture dans un
#    dossier, puis  .\smoke.exe sion_video.dll fixture-video-h264.mp4 out
```

Tant que cette checklist n'a pas été exécutée sur une machine Windows, le
critère du lot reste **écrit / cross-compilé / testé sous Wine**, pas
« validé Windows ».

### Lot 10 — Distribution Linux (2–3 j) — **FAIT le 17 novembre 2026 (10a) ; 10b construit et mesuré**

Fichiers : `build-scripts/build-gpui-video.sh`, `package-gpui.sh`,
`check-gpui-package.py`, éventuel `build-appimage.sh`.
- `FFMPEG_DIR` BtbN, feature `device`, copie des sept bibliothèques, contrôle
  de complétude, `lancer.sh`, test de décodage.
- Contrôler que **chaque** `NEEDED` se résout dans `sion-gpui-libs/`
  (chemin rendu par le chargeur), pas seulement que `ldd` ne signale pas
  d'erreur : une bibliothèque manquante est remplacée en silence par la copie
  système de même SONAME (mesuré en C.3).
- **Critère** : archive installée dans un conteneur **sans ffmpeg** ; lecture
  vidéo et audio OK ; `check-gpui-package.py --no-gui` passe ; taille mesurée
  et consignée.
- **Lot 10b** : FFmpeg allégé pinné, objectif ≤ 40 Mo.

**Fait — 10a (17 novembre 2026).**

- `build-gpui-video.sh` a deux modes : `--system` (défaut, dev : pkg-config
  système, aucun téléchargement) et `--btbn` (archive et paquet). Le mode BtbN
  télécharge `ffmpeg-n9.0-latest-linux64-lgpl-shared-9.0.tar.xz` dans
  `~/.cache/sion-gpui/ffmpeg-linux64`, **vérifie le SHA-256**
  `a1cfccbb…404a` avant extraction, exporte `FFMPEG_DIR` et
  `PKG_CONFIG_PATH`, compile `sion-video` avec `ffmpeg-next/device`, pose
  `RUNPATH=$ORIGIN` par `patchelf` et copie le module + les sept `.so` dans
  `<target>/<profil>/sion-gpui-libs/`. Un `FFMPEG_DIR` hérité d'un autre lot
  (constaté : le lot Windows) est rejeté et non utilisé. `run-gpui.sh` garde le
  **FFmpeg système en dev** ; `SION_VIDEO_FFMPEG=btbn` bascule le build (c'est
  ce que fait `package-gpui.sh`). Limite : la compilation release du binaire
  échouait déjà avant ce lot sur `preview_share_started/applied`
  (`share_options.rs`, appels d'aperçu non compilés en release) ; corrigé par
  le même `#[cfg(debug_assertions)] if self.preview_mode` que les autres
  hooks, sinon aucune archive n'était produisible.
- `package-gpui.sh` **échoue** si `libsion_video.so` ou une des sept
  bibliothèques manque, copie tout `sion-gpui-libs/`, refuse tout programme
  `ffmpeg`/`ffprobe`/`ffplay` dans le dossier, et `lancer.sh` pose
  `LD_LIBRARY_PATH="$here/sion-gpui-libs"` en filet (le `RUNPATH=$ORIGIN` du
  module suffit déjà).
- `check-gpui-package.py --no-gui` : empreinte SHA-256, sept SONAMEs exigées,
  sept `NEEDED` dans `readelf -d`, chaque `libav*`/`libsw*` de `ldd` résolue
  **dans `sion-gpui-libs/`** (aucune dans `/usr/lib`), `check_v1 == 0` et
  décodage réel d'une fixture H.264 320×180 6 s par `info_v1` + `play_v1`
  (1 image BGRA, stride 1280, 230 400 o). Nouvelle option `--extract-dir`
  (garder l'extraction pour un test externe) et `--fixture`.

**Tailles mesurées.** Archive : 159 456 382 o = **152,1 MiB**
(SHA-256 `8ff68adcac95bcc49ceff4796e6e14ea8a079e46399bd2f4923d7f77cb017640`) ;
installée : 382 680 308 o = **365,0 MiB** ; binaire strippé 182 364 928 o ;
module 973 840 o ; sept bibliothèques FFmpeg 166 666 592 o = 158,9 MiB.
Empreinte SHA-256 de l'archive dans
`dist/gpui/sion-gpui-linux-x86_64.tar.gz.sha256`.

**Preuve sans FFmpeg (17 novembre).** Trois environnements :

1. **bwrap**, `--dev-bind / /` + `--ro-bind /dev/null` sur les 51 fichiers
   `libav*`/`libsw*` réels de `/usr/lib` et sur `/usr/bin/ffmpeg`, PATH réduit
   à `/usr/bin:/bin` : `ffmpeg` y est inutilisable (`Permission non accordée`)
   et `check-gpui-package.py --no-gui --extract-dir …` sort **0** avec les sept
   chemins `ldd` sous `…/archive-run/sion-gpui/sion-gpui-libs/`.
2. **Docker** (`nousresearch/hermes-agent`, Debian 13, `--tmpfs /usr/local/bin`
   pour retirer le ffmpeg de l'image) : `command -v ffmpeg` vide,
   `ldconfig -p | grep -c libavcodec` = **0**, et le module extrait de
   l'archive charge `check_v1=0` puis décode la fixture (6 000 ms, 320×180,
   1 image, 230 400 o) ; les sept `libav*` viennent toutes de
   `/pkg/out/sion-gpui/sion-gpui-libs`.
3. **LD_DEBUG=libs** sur le scénario GPUI : les sept `calling init:` pointent
   vers `…/sion-gpui-libs/libav*.so` et `libsion_video.so`, aucune vers
   `/usr/lib`.

**Scénario vidéo depuis l'archive.** Le binaire **release** refuse
`--preview` par conception (`Le mode aperçu est réservé aux compilations de
développement.`), donc le scénario `parity-inline-video` a été joué en headless
avec le binaire GPUI **debug** et le dossier `sion-gpui-libs/` **extrait de
l'archive** (module BtbN release + sept `.so`), sous Xvfb + Lavapipe et sous
le masque bwrap ci-dessus. Deuxième passe verte (la première a manqué le clic
synthétique de mute, défaut connu du harnais) :
`OK in-message playback, frame changes, pause/seek, hover preview, volume/mute,
fullscreen, mini, channel change and close`. La release elle-même n'a pas de
harnais de scénario ; ce point est une limite du harnais, pas du paquet.

**Lot 10b — construit et mesuré (17 novembre).** `build-ffmpeg-lite.sh`
construit FFmpeg **9.0.2** (`--enable-shared --disable-static --enable-version3
--disable-gpl --disable-nonfree --disable-everything`) avec la liste exacte des
composants de `sion-video` : décodeurs h264/hevc/av1+libdav1d/vp8/vp9+libvpx/
mpeg4/mjpeg/gif/webp/rawvideo/ffv1/aac/opus/vorbis/mp3/flac/PCM ; encodeurs
libsvtav1/libaom_av1/libopenh264/mpeg4/aac/libopus/gif/libwebp/mjpeg ;
démuxeurs mov/matroska/ogg/wav/avi/flv/mpegts/gif/image_webp_pipe/mp3/flac/aac ;
muxeurs mp4/matroska/ogg/gif ; filtres buffer(sink)/abuffer(sink)/setpts/
asetpts/trim/atrim/fps/scale/format/gblur/transpose/hflip/vflip/aformat/
aresample/split/palettegen/paletteuse/null/anull ; BSF h264/hevc_mp4toannexb,
aac_adtstoasc, extract_extradata, vp9_superframe ; protocole `file`, indev
`v4l2` ; codecs tiers liés dynamiquement (dav1d, vpx, opus, webp+SVT-AV1, aom,
OpenH264). Mesures locales (Manjaro, `-j4`, nice 15) : build complet en
**≈ 5–6 min** ; sept bibliothèques **12,1 MiB** (12 734 672 o) ; bibliothèques
tierces à livrer avec elles **24,5 MiB** (`libaom.so.3` 9,2 Mo, `libSvtAv1Enc`
5,4, `libopus` 4,2, `libvpx` 3,3, `libdav1d` 1,8, `libopenh264` 1,2, `libwebp`
0,54, `libsharpyuv` 0,03) → **total 36,7 MiB**, sous le critère de 40 Mo.
Preuve : la suite `sion-video` complète liée à ce build passe **36 passed,
0 failed, 1 ignored** (dont AV1/H.264/mèmes/remux/décodage WebP) ; les six
encodeurs s'ouvrent (`libsvtav1`, `libaom-av1`, `libopenh264`, `mpeg4`, `aac`,
`libopus`). **Intégré au paquet au lot 11** (§ 8) : `build-ffmpeg-lite.sh`
copie les huit `.so` tiers sous leur SONAME et refuse toute dépendance hors du
préfixe ; `build-gpui-video.sh --lite` et `package-gpui.sh --ffmpeg lite`
les embarquent ; 10b est la source de release, 10a reste disponible en secours.

**Non-régression (17 novembre)** : `run-gpui.sh --check` vert ;
`--test -- --test-threads=1` → **282 passed, 0 failed, 4 ignored** ;
`sion-video` système → **36 passed, 0 failed, 1 ignored** ; binaire debug
`04:46:59`, module `04:46:32`. Windows (lot 9) inchangé.

### Lot 11 — Tests, CI, documentation (2–3 j) — **FAIT le 17 novembre 2026**

Fichiers : `build-scripts/build-ffmpeg-lite.sh`, `build-gpui-video.sh`,
`package-gpui.sh`, `check-gpui-package.py`, `run-gpui.sh`,
`build-scripts/fixtures/media/*` (nouveaux), `prepare-gpui-sounds.py`,
`check-gpui-video-import.py`, `check-gpui-memes.py`, `check-gpui-pins.py`,
`check-gpui-composer.py`, `check-gpui-inline-video.py`, `measure-gpui-video.py`,
`check-gpui-advanced.py`, `sion-gpui/src/no_external_ffmpeg.rs` (nouveau),
`sion-gpui/src/main.rs`, `.github/workflows/ci.yml`, `docs/video-gpui.md`,
`docs/migration-gpui.md`, `docs/suivi-gpui.md`.

- **FFmpeg lite intégré.** `build-ffmpeg-lite.sh` reste la source unique des
  bibliothèques ; il active **explicitement** les seuls tiers utiles (dav1d,
  vpx, opus, webp+SVT-AV1, aom, OpenH264) avec `--disable-autodetect`, copie
  les huit `.so` tiers sous leur SONAME dans son préfixe, écrit
  `FFMPEG-LITE.txt` et **échoue** si un `NEEDED` sort du préfixe hors
  glibc/libm/libpthread/libdl/librt/libgcc_s/libstdc++. Une première version
  laissait l'auto-détection de configure lier des bibliothèques système
  (`libzmq`, `libxvidcore`, `libxml2`, `libX*`…) : le contrôle de fermeture et
  `--disable-autodetect` rendent ce retour impossible. Le décodeur **FFV1**,
  oublié de la première liste, a été ajouté après l'échec des deux tests de
  fond animé de GPUI (`fixture-short-loop.mkv` est en FFV1) ; la ligne de
  configure est désormais estampillée, donc toute modification de la liste
  force une reconfiguration propre.
- `build-gpui-video.sh --lite` (ou `SION_VIDEO_FFMPEG=lite`) accepte un préfixe
  `FFMPEG_DIR` marqué `FFMPEG-LITE.txt` (sinon le cache par défaut
  `~/.cache/sion-gpui/ffmpeg-lite/out-9.0.2-linux64`), copie les sept SONAMEs
  **et** les tiers dans `sion-gpui-libs/`, pose `RUNPATH=$ORIGIN` et écrit
  `FFMPEG-BUILD.txt`.
- `package-gpui.sh` accepte `--ffmpeg lite|btbn` (défaut `lite` dès que le
  préfixe existe) et refuse un paquet dont la fermeture `NEEDED` d'une
  bibliothèque livrée n'est pas satisfaite par le dossier ou par les
  bibliothèques de base.
- `check-gpui-package.py` vérifie les sept SONAMEs, la fermeture `NEEDED` de
  **chaque** bibliothèque livrée, les chemins `ldd` de chaque `libav*`/`libsw*`
  et de chaque tier (jamais `/usr/lib`), la présence des huit tiers quand
  `FFMPEG-BUILD.txt` dit `lite`, puis décode une fixture H.264 (`check_v1`,
  `info_v1`, `play_v1`).
- **Fixtures sans programme ffmpeg.** Six fichiers commités
  (`build-scripts/fixtures/media`, ~700 Ko) remplacent les générations
  `ffmpeg -f lavfi` de `check-gpui-video-import.py`, `check-gpui-memes.py`,
  `check-gpui-pins.py`, `check-gpui-composer.py` et
  `check-gpui-inline-video.py` ; `check-gpui-video-import.py` lit durée et
  flux par `sion_video_info_v1` au lieu de `ffprobe`.
  `prepare-gpui-sounds.py` décode les MP3 par `sion_audio_decode_v1` (plus de
  programme ffmpeg). `measure-gpui-video.py` prend `--fixture` et ne génère
  plus son reel.
- **Garde.** `sion-gpui/src/no_external_ffmpeg.rs` (`#[cfg(test)]`) relit les
  sources et échoue sur `Command::new("ffmpeg"|"ffprobe")`,
  `hidden_command("…")`, `tools::resolve("…")` ou `which("…")`. `run-gpui.sh
  --test` construit un `PATH` de liens sans `ffmpeg`/`ffprobe`/`ffplay` (tous
  les autres outils conservés) avant de lancer la suite ; `SION_TEST_WITH_FFMPEG=1`
  rétablit le `PATH` pour un diagnostic.
- **Check Avancé stabilisé.** Le parcours de purge réessaie l'ouverture de la
  confirmation et le clic de confirmation lui-même (le clic peut tomber pendant
  une trame de redessin Lavapipe), puis attend la disparition réelle du fichier
  au lieu de supposer que `busy` retombe après coup ; la saisie yt-dlp est
  recommencée jusqu'à ce que le champ publié corresponde. Les assertions
  finales sont inchangées (rien n'est purgé avant confirmation, tout est purgé
  après, les données préservées restent intactes).
- **CI Linux.** Job `gpui-linux-video` : cache du source/build lite
  (`~/.cache/sion-gpui/ffmpeg-lite`, clé sur le script), build lite, paquet
  `--ffmpeg lite`, puis `check-gpui-package.py --no-gui` sous un `PATH` de
  liens sans ffmpeg/ffprobe, et publication de l'archive. YAML validé par
  `yaml.safe_load` ; non poussé.
- **Reste hors code Linux** : validation sur Windows réel (checklist du lot 9)
  et portabilité glibc du binaire GPUI (voir ci-dessous).

**Mesures et preuves du lot 11** — voir le paragraphe de bilan ci-dessous.

**Preuves d'exécution (17 novembre 2026).**

- **Paquet lite** : `package-gpui.sh --ffmpeg lite` → archive
  `dist/gpui/sion-gpui-linux-x86_64.tar.gz`, **105 648 631 o (100,8 MiB)**,
  SHA-256 `e612a3d0a5393460129f968d9eec56f0a5cf0eb4c4b0f1f38d5d1335ccf3e4a5` ;
  installée **254 698 431 o (242,9 MiB)** ; binaire strippé 182 364 928 o ;
  module 973 840 o ; `libav*` 12 820 688 o + tiers 25 868 840 o.
- `check-gpui-package.py --no-gui` : sept SONAMEs, fermeture `NEEDED` de
  chaque bibliothèque livrée, tiers `libaom.so.3`, `libdav1d.so.7`,
  `libopenh264.so.8`, `libopus.so.0`, `libsharpyuv.so.0`, `libSvtAv1Enc.so.4`,
  `libvpx.so.12`, `libwebp.so.7`, chemins `ldd` tous sous
  `…/sion-gpui-libs`, `check_v1=0`, décodage 6 000 ms 320×180, 1 image BGRA
  230 400 o. Sortie 0.
- **bwrap** avec 48 fichiers `libav*`/`libsw*` réels de `/usr/lib` et les deux
  programmes masqués par `--ro-bind /dev/null`, `PATH=/usr/bin:/bin`,
  `LD_LIBRARY_PATH` vide : `ffmpeg` → « Permission non accordée »,
  `check-gpui-package.py --no-gui` sort **0** avec tous les chemins `ldd` sous
  le dossier extrait. Preuve d'encodage par `ctypes` sur le module **release**
  extrait : `check_v1=0`, versions 63.1.102, encodeurs `av1`/`h264`/`mpeg4` et
  `aac`/`opus`, décodage 160×90, **AV1 40 669 o** et **H.264 24 188 o** (1 s,
  160×90), **Opus 64 848 o** relu 96 000 échantillons, **mème GIF 1 002 o**
  avec vignette **WebP**, caméra listée `HD Pro Webcam C920` (`/dev/video0`).
- **Tests** : `run-gpui.sh --test -- --test-threads=1` sous le `PATH` sans
  ffmpeg → **283 passed, 0 failed, 4 ignored** ; le nouveau test
  `no_gpui_site_spawns_ffmpeg_or_ffprobe` passe. `sion-video` lié au lite →
  **36 passed, 0 failed, 1 ignored**. Traductions **1167 clés** FR/EN.
  `--check` et `--build-only` verts. Contrôles graphiques (Xvfb + Lavapipe) :
  inline-video, chat-media (5 scénarios), video-import (dont le remux local et
  la plage 5→20 s), mèmes `--require-native` (4 cas), caméra, Réglages FR/EN et
  contrôles verts (contrôles relancé une fois sur son double-clic de volume,
  défaut du harnais déjà connu) ; `check-gpui-advanced.py` **3 passes vertes
  consécutives** ; aucun `[panic]` dans les journaux.
- **CI** : job `gpui-linux-video` ajouté à `.github/workflows/ci.yml`
  (`yaml.safe_load` OK, non poussé), Windows inchangé.

### Lot 12 — FFmpeg statique unique (25 novembre 2026) — **fait : Linux, cross Windows, fumée Wine**

Le lot B du plan `docs/superpowers/plans/2026-11-25-gpui-windows-ffmpeg-integre.md`
remplace les sept bibliothèques partagées (BtbN sous Windows, « lite » partagé
sous Linux) par **un FFmpeg 9.0.2 lite statique**, tiers compris, lié dans
`libsion_video.so` / `sion_video.dll`. `sion-gpui-libs/` ne contient plus que
le module, sa licence et la trace du build.

Fichiers : `build-scripts/build-ffmpeg-static.sh` (nouveau), `build-ffmpeg-lite.sh`
(redirection), `build-gpui-video.sh`, `build-gpui-video-win.sh`, `package-gpui.sh`,
`package-gpui.ps1` (`-VideoModule`), `check-ffmpeg-lite.py`, `check-gpui-package.py`,
`run-gpui.sh`, `.github/workflows/ci.yml`, `crates/sion-video/{Cargo.toml,build.rs}` ;
`build-scripts/build-gpui-video.ps1` supprimé.

**Sources épinglées, SHA-256 vérifié avant extraction** (les valeurs « relevé »
sont calculées sur l'archive HTTPS officielle, les autres sont publiées par
l'éditeur) :

| Source | Version | SHA-256 | Origine du SHA-256 |
|---|---|---|---|
| FFmpeg | 9.0.2 | `8c3850283eb25fa026482078a04051e0be17347b09ef81a0849bec15a96e002e` | ffmpeg.org |
| dav1d | 1.5.5 | `ca96b1d0ba3f01f55de7231d775892b64994ba061aaeeaaa4f662a390b3abf9e` | publié (`.sha256` VideoLAN) |
| libvpx | 1.17.0 | `1020f184046187baa2985dbde38e0691f49c44088bca7a1842b0236c6081dc0a` | relevé le 25/11/2026 |
| opus | 1.6.1 | `6ffcb593207be92584df15b32466ed64bbec99109f007c82205f0194572411a1` | publié (`SHA256SUMS.txt` Xiph) |
| libwebp (+sharpyuv) | 1.6.0 | `e4ab7009bf0629fd11982d4c2aa83964cf244cffba7347ecd39019a9e38c4564` | relevé le 25/11/2026 |
| SVT-AV1 | 4.3.0 | `9223ce06e6172ad41357ed23b3b00f036e03794b86b0e20ea9ccb3f648b8955d` | relevé le 25/11/2026 |
| aom | 3.15.3 | `12c01dc731ed7b5a999e28120b45bf58a002ba3435a4ba2cfbc1e084a27c9c04` | relevé le 25/11/2026 |
| OpenH264 | 2.7.0 | `5178775c8b440073e70920e97d195efff721c0e56d0a78cc82c919e95d54924d` | relevé le 25/11/2026 |

**Build.** `build-ffmpeg-static.sh linux64` construit les sept tiers en
statique (`-fPIC`) dans `~/.cache/sion-gpui/ffmpeg-static/linux64/prefix`, puis
FFmpeg avec `--enable-static --disable-shared --pkg-config-flags=--static
--disable-autodetect --disable-gpl --disable-nonfree --enable-version3` et les
listes de composants de `build-ffmpeg-lite.sh` reprises à l'identique (dont
`pad` et l'indev `v4l2`). `build-ffmpeg-static.sh win64` fait de même avec
`--target-os=mingw32 --arch=x86_64 --cross-prefix=x86_64-w64-mingw32-` et
l'indev `dshow`. Tailles mesurées : archives `.a` **49,2 MiB**
(51 579 884 o) en linux64 dont **16,7 MiB** pour les sept `libav*`/`libsw*` ;
**55,2 MiB** (57 901 428 o) en win64 dont **15,5 MiB** pour les sept FFmpeg.

**Lien dans le module.** `ffmpeg-sys-next` 9.0.1, feature `static` + `FFMPEG_DIR`,
n'émet que les sept `-lav*`/`-lsw*` (branche « Use prebuilt library » de son
`build.rs`) : ni tiers ni bibliothèques système. `crates/sion-video/build.rs`
lit donc `lib/sion-ffmpeg-static.libs` (les `EXTRALIBS` exactes de
`ffbuild/config.mak`, classées `static`/`dylib`/`arg`) et passe toutes les
archives dans un `-Wl,--start-group … --end-group` en fin de ligne de commande :
l'ordre de rustc place les `cargo:rustc-link-lib` du build script avant l'rlib
de `ffmpeg-sys-next`, et un `-lSvtAv1Enc` scanné trop tôt laissait
`svt_av1_enc_deinit` indéfini (panne visible seulement au `dlopen`).

Trois pièges corrigés, tous vérifiés par l'exécution :
- **LTO GCC de SVT-AV1** (`SVT_AV1_LTO` par défaut) : `ld.lld`, le linker de
  rustc, ne lit pas le bitcode GIMPLE et laisse les symboles `svt_*` indéfinis.
  Le build passe `-DSVT_AV1_LTO=OFF` et le script **refuse** toute archive dont
  un objet porte des sections `.gnu.lto_*`.
- **libopus et libwebp** ne compilent pas PIC en statique par défaut :
  `CFLAGS="-O2 -fPIC"` (sinon `R_X86_64_PC32` sur `stderr`).
- **Windows** : `configure` désactive pkg-config en cross s'il ne trouve pas
  `x86_64-w64-mingw32-pkg-config` (`pkg_config=false` → « aom >= 2.0.0 not
  found »), d'où `--pkg-config=pkg-config` + `PKG_CONFIG_LIBDIR` isolé ; rustc
  lie une cdylib avec `-nodefaultlibs`, donc `build.rs` ajoute explicitement
  `-l:libstdc++.a`, `-l:libwinpthread.a`, `-lmingwex -lmsvcrt -lmingw32
  -lkernel32` après les archives (un `-lpthread` dynamique importait
  `libwinpthread-1.dll`).

**Preuves Linux** (`libsion_video.so`, 35 740 224 o = **34,1 MiB** après
`strip --strip-unneeded`, contre 39 349 136 o non strippé) :

```
$ nm -D --defined-only libsion_video.so
T sion_audio_decode_v1   T sion_video_camera_v1    T sion_video_meme_v1
T sion_audio_encode_v1   T sion_video_cameras_v1   T sion_video_play_v1
T sion_audio_play_v1     T sion_video_check_v1     T sion_video_play_vfr_v1
T sion_video_encode_v1   T sion_video_encoders_v1  T sion_video_remux_v1
T sion_video_info_v1     T sion_video_versions_v1
(14 symboles, aucun av_*/sw*)

$ readelf -d libsion_video.so | grep -E 'NEEDED|RUNPATH'
RUNPATH  [$ORIGIN]
NEEDED   [libm.so.6] [libstdc++.so.6] [libgcc_s.so.1] [libc.so.6] [ld-linux-x86-64.so.2]
```

**Preuve win64** (`sion_video.dll`, 37 462 534 o = **35,7 MiB**, cross
`x86_64-pc-windows-gnu`) : `objdump -p` ne liste que des DLL système
(`api-ms-win-core-synch-l1-2-0`, `api-ms-win-crt-*`, `bcrypt`, `KERNEL32`,
`ntdll`, `ole32`, `OLEAUT32`, `SHLWAPI`) — aucune `av*/sw*`, aucune
`libstdc++-6.dll`, `libgcc_s_seh-1.dll` ni `libwinpthread-1.dll` ; les 14
exports `sion_video_*`/`sion_audio_*` sont présents.

**Fumée Wine 11, PATH sans ffmpeg** (même sortie que l'annexe du lot 9) :

```
[smoke] check: code=0 err=""
[smoke] versions: code=0 json={"avcodec":"63.1.102","avdevice":"63.1.102","avformat":"63.1.102"}
[smoke] info fixture-video-h264.mp4: code=0 duration_ms=6000 width=320 height=180 audio=0
[smoke] play fixture-video-h264.mp4: code=0 frames=1 first=(width=640 height=360 stride=2560 length=921600)
[smoke] encoders: libsvtav1, libaom-av1, libopenh264, mpeg4 ; aac, libopus (tous usable)
[smoke] cameras-json: [{"id":"@device_cm_{860BB310-…}\video0","label":"HD Pro Webcam C920"}]
[smoke] encode "libsvtav1" -> out\smoke-av1.mp4: code=0 bytes=38336
[smoke] encode "libopenh264" -> out\smoke-h264.mp4: code=0 bytes=29223
[smoke] info/play des deux sorties : code=0, 750 ms, 320x180
[smoke] OK
```

Le même test de fumée, lié au même module, passe aussi sous Linux (PATH sans
ffmpeg) : `check`, `versions` 63.1.102, `info` 6 000 ms, `play` 1 image,
encodeurs `libsvtav1/libaom-av1/libopenh264/mpeg4 ; aac/libopus`, AV1 et H.264
encodés puis relus.

**Suite GPUI avec le module statique** (`SION_VIDEO_FFMPEG=static
build-scripts/run-gpui.sh --test -- --test-threads=1`, le script retire
ffmpeg/ffprobe/ffplay du `PATH`, module chargé depuis
`target/debug/sion-gpui-libs`) : **713 passed, 0 failed, 8 ignored**, dont les
31 tests qui passent par l'ABI du module (`video_loader::{status,encode,remux,
meme,camera,audio}_tests`), `no_gpui_site_spawns_ffmpeg_or_ffprobe`, et le
garde-avertissements vert (« OK aucun avertissement dans sion-gpui, sion-matrix
ou sion-video »).

**Conséquence sur l'empaquetage.** `sion-gpui-libs/` ne porte plus que
`libsion_video.so` / `sion_video.dll`, `FFMPEG-LICENSE.txt` (LGPL v3 + mention
« FFmpeg 9.0.2 lié statiquement dans ce module ; sources et script de build :
build-scripts/build-ffmpeg-static.sh »), `FFMPEG-STATIC.txt` (l'ancien
`FFMPEG-BUILD.txt` du mode lite, périmé, est purgé par `build-gpui-video.sh`).
`package-gpui.sh` et `package-gpui.ps1` **échouent** si une
`libav*`/`libsw*`/`av*-*.dll` ou un programme `ffmpeg`/`ffprobe`/`ffplay`
apparaît ; `check-gpui-package.py` exige en plus que les `NEEDED` du module
soient dans le socle système et que `nm -D` n'exporte que `sion_*`.
`build-gpui-video-win.sh` produit la DLL depuis Linux et la machine Windows ne
compile plus que `sion-gpui.exe` (`package-gpui.ps1 -VideoModule`). La CI a un
job Linux qui construit les deux préfixes, l'archive Linux et la DLL (fumée
Wine), et un job Windows qui consomme la DLL (fumée native, imports contrôlés).

**Paquet Linux validé (25/11/2026).** `SION_BUILD_JOBS=4 nice -n 15
build-scripts/package-gpui.sh` produit `dist/gpui/sion-gpui-linux-x86_64.tar.gz`
(106 329 772 o = 101,4 MiB, sha256
`a9489c42f164043ed5653315295efb26d8184edbe0065c05e6efe8ce894a449a`), installé
262 538 285 o = 250,4 MiB (binaire 194 115 928 o, module 35 740 224 o =
34,1 MiB). L'archive ne contient qu'un `libsion_video.so`, aucun
`libav*`/`libsw*`, aucun programme `ffmpeg`/`ffprobe` ; ses `NEEDED` sont
`libgcc_s.so.1`, `libm.so.6`, `libc.so.6`, `ld-linux-x86-64.so.2`,
`libstdc++.so.6` et ses 14 exports sont `sion_*`. glibc maximale requise
(binaire et module, `objdump -T`/`readelf --version-info`) : `GLIBC_2.44`.
`check-gpui-package.py --no-gui` (PATH sans ffmpeg/ffprobe) décode la fixture
H.264 (6 000 ms, 320×180, 1 image) et `check-ffmpeg-lite.py` accepte le
préfixe statique (23 filtres, graphe caméra). Deux corrections de script ont
été nécessaires : `package-gpui.sh` ne refuse plus que les noms FFmpeg (le
garde `lib*.so.*` rejetait les DLL ASR `libggml*.so.0`) et
`build-gpui-video.sh` purge les `.so` FFmpeg/tiers et `FFMPEG-BUILD.txt`
laissés par un ancien build lite.

**Écart assumé.** Le préfixe statique pèse 49–55 MiB d'archives, mais seuls les
objets réellement référencés entrent dans le module : 34,1 MiB (Linux) et
35,7 MiB (Windows) livrés, sous le critère de 40 Mo.

### Bilan final du chantier « un seul FFmpeg » (17 novembre 2026)

**Usages du programme : tous remplacés.** Le tableau du § 3 est clos ; aucune
ligne ne reste « à faire ».

| # | Usage | Remplaçant | État |
|---|---|---|---|
| 1 | Lecteur vidéo | `sion_video_play_v1` | fait (lot 2) |
| 2 | Lecteur audio | `sion_audio_play_v1` | fait (lot 2) |
| 3 | Vignette au survol | `sion_video_play_v1` (1ʳᵉ image) | fait (lot 2) |
| 4–7 | Quatre `ffprobe` (lecteur, import, brouillon, conversion) | `sion_video_info_v1` | fait (lot 1) |
| 8 | Son d'interface | `sion_audio_decode_v1` | fait (lot 3) |
| 9 | Import de cue | `sion_audio_decode_v1` | fait (lot 3) |
| 10 | Publication TTS | `sion_audio_encode_v1` | fait (lot 3) |
| 11 | Extrait audio d'import | `sion_audio_encode_v1` | fait (lot 3) |
| 12 | Préparation de mème | `sion_video_meme_v1` | fait (lot 6) |
| 13–15 | `yt-dlp` (audio, mème, vidéo de chat) | deux téléchargements + `sion_video_remux_v1` | fait (lot 4) |
| 16 | Conversion d'import | `sion_video_encoders_v1` + `sion_video_encode_v1` | fait (lot 5) |
| 17 | Énumération caméras | `sion_video_cameras_v1` (sysfs Linux, dshow Windows) | fait (lot 7) |
| 18 | Capture caméra | `sion_video_camera_v1` | fait (lot 7) |
| 19 | Repli mème | supprimé : le module est obligatoire | fait (lot 2) |
| 20 | Outil `ffmpeg -version` | carte « Module vidéo intégré » | fait (lot 8) |
| 21 | Réglages `ffmpeg_path` | supprimés (profil ancien toléré) | fait (lot 8) |
| 22 | Tests et fixtures | fixtures commitées + générateurs natifs | fait (lot 11) |

**Tailles finales (Linux x86-64).**

| Élément | Avant le chantier | Après (lite) |
|---|---|---|
| Programme FFmpeg livré | binaire statique 136 Mo | **aucun** |
| Bibliothèques FFmpeg | 0 (liées au système) | **12,2 MiB** (7 `.so`, 12 820 688 o) |
| Tiers (dav1d, vpx, aom, SVT-AV1, OpenH264, opus, webp, sharpyuv) | 0 | **24,7 MiB** (8 `.so`) |
| `sion-gpui-libs/` complet | — | **36,9 MiB** (38 689 528 o) |
| Archive GPUI | 82,5 MiB (9 novembre) | **100,8 MiB** (105 648 631 o, SHA-256 `e612a3d0…e4a5`) |
| Installé sur disque | — | **242,9 MiB** (254 698 431 o) |
| Archive GPUI BtbN (10a, pour comparaison) | — | 152,1 MiB |

L'archive lite fait **100,8 MiB**, soit **51,3 MiB de moins (−33,7 %) que le
paquet BtbN du lot 10a** (152,1 MiB) et **18,3 MiB de plus que l'archive du
9 novembre** (82,5 MiB), qui ne contenait aucune bibliothèque FFmpeg et
dépendait du FFmpeg système. L'objectif « nettement sous 82,5 MiB » n'est donc
pas atteint : le plancher est le binaire GPUI lui-même (182 364 928 o
strippé, ~85 MiB compressés) ; les 36,9 MiB de FFmpeg n'ajoutent qu'environ
18 MiB à l'archive compressée. Réduire encore demanderait de retirer des
dépendances du binaire (webrtc, modèles), pas de toucher au FFmpeg.

**Ce qui reste à valider hors de cette machine.**

- **Windows réel** : la checklist du lot 9 (§ 8) n'a pas été exécutée sur une
  machine Windows — binaire GPUI complet, webcam physique, mème, `dumpbin`,
  `where.exe ffmpeg` vide. Le module et le test de fumée sont prouvés sous
  Wine uniquement.
- **Portabilité glibc du binaire GPUI** : le binaire construit sur Manjaro
  (glibc 2.44) exige `GLIBC_2.43`/`GLIBC_2.44` (nouvelles versions de symboles
  `libm` : `atan2f`, `log10f`, `acosf`, `cosh`, `sinh`…) et
  `libxkbcommon-x11.so.0`, que Debian 13 ne fournit pas dans ses versions.
  Origine : édition de liens contre la glibc de la machine de build, plus une
  dépendance GPUI/X11 non empaquetée. Piste (non implémentée) : construire le
  binaire dans un conteneur à glibc ancienne (Debian 12 ou `manylinux_2_28`,
  avec `cargo-zigbuild` pour cibler `2.28`) et livrer ou déclarer
  `libxkbcommon-x11`. Les bibliothèques du **lite** construites ici héritent du
  même plancher (`GLIBC_2.43` pour `libavcodec`, `libSvtAv1Enc`, `libaom`) : le
  job CI `gpui-linux-video` les reconstruit sur Ubuntu 24.04 (glibc 2.39), ce
  qui abaisse déjà le plancher ; un conteneur plus ancien reste la vraie
  solution pour une release large.

## 9. Risques et parades

| Risque | Impact | Parade |
|---|---|---|
| Plantage pilote lors d'un encodage matériel en processus | Mort de l'application | Logiciel d'abord ; matériel en lot 5b, worker ré-exécuté si nécessaire |
| `yt-dlp` sans `--download-sections` | Téléchargements plus gros, UX dégradée | Plafond de hauteur, message explicite, worker compatible ffmpeg en option |
| Taille du lot BtbN (159 Mo Linux / 147,4 Mo Windows) | Archive plus grosse que le binaire actuel | Lot 10b : build allégé pinné, critère ≤ 40 Mo |
| Absence de `libx264` en LGPL | Qualité mème légèrement inférieure | Replis OpenH264/MPEG-4 déjà présents ; mesurer au lot 6 |
| `libavdevice` instable ou dshow capricieux | Caméra HS sous Windows | Plan de repli `nokhwa`/Media Foundation, isolé derrière la même ABI |
| ABI FFmpeg système divergente | Module qui ne charge plus après une mise à jour de distro | Livrer les bibliothèques (10a/10b), vérifier `check_v1` |
| Tests dépendants du programme | CI rouge après suppression | Lot 11 : fixtures library ou commitées |
| Oubli d'un site d'appel | Repli silencieux ou erreur runtime | Test « PATH sans ffmpeg » + grep bloquant en CI |
| Mémoire : 7 bibliothèques mappées + décodeurs | Empreinte supérieure | Une seule copie par processus, contextes détruits par lecture ; mesurer |
| Licence OpenH264 / brevets H.264 | Juridique | Conserver la mention existante, valider avec le build LGPL livré |

## 10. Critères d'acceptation globaux

1. **Aucun programme externe** : `ffmpeg` et `ffprobe` ne sont plus exécutés
   par GPUI ; un `PATH` vide (hors `yt-dlp`) ne dégrade que les imports URL.
2. **Parité fonctionnelle** : lecture (MP4/MKV/WebM/OGG/AV1/HEVC/VP9), fonds,
   vignettes, sons, cues, TTS, mèmes, imports URL, conversion, caméras.
3. **Qualité** : durées à ±100 ms, dimensions exactes, mèmes ≤ 3 Mio et
   ≤ 480 px, conversions sous la limite, audio audible et synchrone.
4. **Autonomie** : archive Linux et installeur Windows fonctionnels sur une
   machine **sans FFmpeg système**.
5. **Isolation** : `sion_video_check_v1` OK dans le vrai binaire LiveKit ;
   aucun symbole `av_*` résolu depuis `libwebrtc`.
6. **Tests** : `run-gpui.sh --test` vert sans ffmpeg ; `check-gpui-package.py`
   passe ; CI Windows ajoutée.
7. **Documentation** : ce plan, `docs/video-gpui.md` et
   `docs/migration-gpui.md` à jour ; plus aucune mention d'un ffmpeg requis
   dans `PATH` pour GPUI.

## 11. Hors périmètre

- Tauri : `fetch-ffmpeg.sh`, `build-appimage.sh`, `build-windows.ps1`,
  `release.yml` et `resolve_ffmpeg` restent inchangés. `meme_prepare`,
  `camera_capture` et `meme_overlay` restent compilés pour Tauri.
- Android : `camera_capture/android.rs` n'est pas concerné.
- macOS : la capture `avfoundation` reste possible via la même ABI mais n'est
  pas testée dans ce plan.

## Annexe A — Commandes exactes relevées

Relevé du 16 novembre 2026, branche `feat/gpui-interface`.

```
media.rs:93    ffmpeg -hide_banner -loglevel error -nostdin -threads 1 -i F -t 20 -vn \
                      -f s16le -ar 48000 -ac 2 pipe:1
media.rs:403   ffmpeg -threads 1 -filter_threads 1 [-stream_loop -1] [-noaccurate_seek] \
                      -hide_banner -loglevel error -nostdin -ss T -i F
               vidéo : -an -vf fps=fps=N:start_time=0,scale=W:H[,gblur=sigma=12] \
                       -pix_fmt bgra -f rawvideo pipe:1
               audio : -vn -f s16le -ar 48000 -ac 2 pipe:1
media.rs:722   ffmpeg -nostdin -v error -threads 1 -filter_threads 1 -protocol_whitelist file \
                      -noaccurate_seek -ss T -i F -an -frames:v 1 \
                      -vf fps=30:start_time=0,scale=W:H -pix_fmt bgra -f rawvideo pipe:1
media.rs:953   ffprobe -v error -show_streams -show_format -of json F
imports.rs:34  ffprobe -v error -show_format -show_streams -of json F
imports.rs:182 yt-dlp --format bestaudio/best|bestvideo[height<=720]+bestaudio/best[height<=720]/best \
                      --postprocessor-args ffmpeg:-threads 1 -filter_threads 1 -filter_complex_threads 1 \
                      --no-playlist --force-overwrites --max-filesize 256M --no-progress --no-warnings \
                      --socket-timeout 15 --concurrent-fragments 1 --downloader-args ffmpeg:-threads 1 \
                      --download-sections *S-E --force-keyframes-at-cuts --merge-output-format mkv \
                      -o source.mkv -- URL
imports.rs:207 ffmpeg -v error -nostdin -y -threads 1 -ss S -i F -t D -vn -c:a libopus -b:a 64k \
                      -ar 48000 -threads 1 OUT.ogg
meme_prepare   ffmpeg -hide_banner -loglevel error -nostdin -y -threads 1 -filter_threads 1 \
                      -filter_complex_threads 1 -ss S -i F -t D <passe> -threads 1 OUT
chat_video:226 ffprobe -v error -show_format -show_streams -of json F
chat_video:266 ffmpeg -hide_banner -encoders
chat_video:278 ffmpeg -hide_banner -loglevel error -threads 4 <essai encodeur> -frames:v 1 -f null -
chat_video:336 ffmpeg -hide_banner -loglevel error -threads 4 -filter_threads 1 <encodeur> \
                      -map 0:v:0 -map 0:a:0? -c:a aac -b:a 96k|32k -movflags +faststart \
                      -threads 4 -progress pipe:1 -nostats OUT.mp4
chat_video:415 yt-dlp --ignore-config --no-playlist --playlist-items 1 --no-warnings --no-simulate \
                      --quiet --progress --newline --progress-delta 0.5 --socket-timeout 20 --retries 3 \
                      --max-filesize 2G --merge-output-format mkv -S res,vcodec:av1,acodec:opus \
                      -f bv*[height<=H]+ba/b[height<=H] --ffmpeg-location F \
                      --progress-template download:SION_PROGRESS:{...} \
                      --print after_move:SION_FILE:%(filepath)j -o source.%(ext)s \
                      [--download-sections *S-E --force-keyframes-at-cuts] \
                      --downloader-args ffmpeg_i:-threads 4 --downloader-args ffmpeg_o:-threads 4 -filter_threads 1 \
                      --postprocessor-args ffmpeg_i:-threads 4 --postprocessor-args ffmpeg_o:-threads 4 -filter_threads 1 \
                      -- URL
inference.rs:118 ffmpeg -v error -nostdin -y -i F -t 20 -vn -c:a libopus -b:a 64k OUT.ogg
settings_backend:205 ffmpeg -v error -nostdin -threads 1 -i F -t 5 -vn -ac 1 -ar 48000 -f s16le pipe:1
camera_capture:59  ffmpeg -hide_banner -list_devices true -f dshow -i dummy      (Windows)
camera_capture:61  ffmpeg -hide_banner -list_devices true -f avfoundation -i "" (macOS)
camera_capture:101 ffmpeg -hide_banner -loglevel error -nostdin -f v4l2 \
                      [-input_format F -video_size WxH -framerate N] -i /dev/videoN
camera_capture:112 ffmpeg -f dshow -i video=Nom                                (Windows)
camera_capture:114 ffmpeg -f avfoundation -framerate 30 -i ID:none            (macOS)
camera_capture:116 -an -vf scale=1280:720:force_original_aspect_ratio=decrease,pad=1280:720:(ow-iw)/2:(oh-ih)/2,fps=30 \
                      -pix_fmt yuv420p -f rawvideo pipe:1
meme_overlay:170   ffmpeg -hide_banner -nostdin -threads 1 -filter_threads 1 -nostats \
                      -loglevel level+info -i F -t 10 -vf scale=L:H:flags=bicubic,setsar=1,showinfo=checksum=0 \
                      -an -f rawvideo -pix_fmt rgba -fps_mode passthrough -
meme_overlay:393   ffmpeg -hide_banner -nostdin -threads 1 -loglevel error -i F -t 10 -vn -ac 1 \
                      -ar 48000 -f s16le -
tools.rs:233   ffmpeg -version ; yt-dlp --version
```

## Annexe B — Faits vérifiés sur la machine d'audit

- `libsion_video.so` : 555 384 octets, `RUNPATH=$ORIGIN`, `NEEDED` =
  `libavutil.so.61`, `libavformat.so.63`, `libavfilter.so.12`,
  `libswscale.so.10`, `libswresample.so.7`, `libavcodec.so.63`.
- FFmpeg système : 9.0.2-2 (Arch), `libavcodec.so.63.1.102` (20,9 Mo),
  `libavdevice.so.63.1.102` (140 Ko), `libdav1d.so.7.0.0` (1,8 Mo).
- BtbN `n9.0-latest-linux64-lgpl-shared` : 61 Mo xz, 202 Mo extrait ;
  `libavcodec.so.63.1.102` = 89 Mo ; `-devices` liste `video4linux2,v4l2` ;
  encodeurs `libaom-av1`, `libsvtav1`, `libopenh264`, `mpeg4`, `libwebp`,
  `aac`, `libopus` ; pas de `libx264` ; licence LGPL v3.
- BtbN `n9.0-latest-win64-lgpl-shared` : 73 Mo zip ; `avcodec-63.dll` = 88 Mo ;
  `avdevice-63.dll` contient `dshow` et `Alternative name "%s"` ; `lib/`
  fournit `avcodec.lib`, `avdevice.lib`, etc.
- `ffmpeg-next` 9.0.0 : feature `device` = `ffmpeg-sys-next/avdevice` +
  `format` ; `device::input::video()` et `device::Info` existent ;
  `avdevice_list_input_sources` est dans les bindings générés (l'en-tête
  `libavdevice/avdevice.h` est inclus quand la feature est active).
  `ffmpeg-sys-next` 9.0.1 cherche `FFMPEG_DIR` avant `vcpkg` et `pkg-config`.
- `ffmpeg-next` 9.0.0 n'expose **aucun** module `hwcontext` : VAAPI/NVENC/QSV
  nécessitent du FFI brut.
- Windows GPUI : aucun script, aucun job CI, `video_loader::available()` renvoie
  `None` hors `target_os = "linux", target_env = "gnu"`.
- GPUI Linux : archive du 9 novembre = 83 Mo, sans bibliothèque FFmpeg ;
  `SION_BUNDLE_FFMPEG=1` est le seul moyen d'y mettre le binaire statique.

## Annexe C — Mesures du lot 0 (16 novembre 2026)

Mesures faites **hors dépôt**, dans `~/.hermes/cache/scratch/ffmpeg-lot0/`
(Manjaro, Linux x86_64, glibc ≥ 2.28). Aucun fichier de code n'a été modifié :
le seul diff est documentaire (cette annexe et les corrections signalées aux
§ 1, 2.3, 4.4, 4.5, 4.7, 6.1, 6.2, 6.3, 8 et 9). Les journaux bruts sont dans
`work/probe.log`, `work/devprobe.log`, `yt/*.log`.

### C.1 Correspondance crate ↔ FFmpeg et lots téléchargés

| Élément | Mesure |
|---|---|
| `ffmpeg-next` / `ffmpeg-sys-next` | 9.0.0 / **9.0.1** (`sion-gpui/Cargo.lock`) |
| ABI liée | FFmpeg **9.x** : avcodec 63, avformat 63, avfilter 12, avutil 61, avdevice 63, swscale 10, swresample 7 |
| Lot Linux | `ffmpeg-n9.0-latest-linux64-lgpl-shared-9.0.tar.xz`, 62 929 468 o (60,0 MiB) |
| Build | `ffmpeg version n9.0.2-57-gd838f9f9ae-20261116`, gcc 16.2.0, publié le 2026-11-16 15:50 UTC |
| SHA-256 Linux | `a1cfccbb66e0af565a092481f62820bd442c39d29c06d7235c535c8e1535404a` — **égal** au `checksums.sha256` publié |
| Lot Windows | `ffmpeg-n9.0-latest-win64-lgpl-shared-9.0.zip`, 76 501 880 o (73,0 MiB) |
| SHA-256 Windows | `80b2e241f49a06b73e085fe0100382b28d37a39eea17c7f0c94d4a64eff0c059` — **égal** au fichier publié |
| Licence | `avcodec_license()` = « LGPL version 3 or later » ; `--enable-version3 --disable-gpl --disable-nonfree`, `--disable-libx264 --disable-libx265` |
| glibc requise | `GLIBC_2.28` maximum (libavcodec et libavdevice) |

La correspondance est donc confirmée : `ffmpeg-next` 9.0.0 se lie contre FFmpeg
9.x, et le lot BtbN `n9.0` est le bon. Le README du crate documente d'ailleurs
la règle : « major and minor versions of this crate track major and minor
versions of FFmpeg ». Le FFmpeg système d'Arch (9.0.2, `.so.63`) est de la même
majeure, d'où le mélange silencieux possible décrit en C.3.

### C.2 Build de `sion-video` avec `libavdevice`

```
FFMPEG_DIR=~/.hermes/cache/scratch/ffmpeg-lot0/btbn/ffmpeg-n9.0-latest-linux64-lgpl-shared-9.0 \
CARGO_TARGET_DIR=~/.hermes/cache/scratch/ffmpeg-lot0/target \
nice -n 15 cargo build --release --manifest-path crates/sion-video/Cargo.toml \
  -j4 --features ffmpeg-next/device
```

- **Aucun diff dans `crates/sion-video/Cargo.toml`** : la syntaxe
  `--features ffmpeg-next/device` suffit à activer la feature du crate
  dépendant. `build-scripts/build-gpui-video.sh` appelle `cargo build --locked`
  **sans** feature : le lot 10 devra soit ajouter ce drapeau, soit déclarer une
  feature `device` dans le manifeste (à trancher, mais le drapeau suffit).
- Build : 15 s. `libsion_video.so` = **562 720 octets** (contre 555 384 sans
  `device`, soit +7 336 octets), `RUNPATH=$ORIGIN`.
- `sion_video_check_v1` → **0**, `err=''`.
- `sion_video_info_v1` sur une fixture H.264 64×48 de 1 s → `duration=1000 ms`,
  `64x48`, `audio=0`.
- `sion_video_play_v1` → **0**, une image BGRA 64×48 (stride 256, 12 288 o)
  décodée par le module lié à BtbN. Le rappel de test retourne 0, ce qui
  arrête la lecture après la première image (contrat ABI) ; ce n'est pas une
  erreur.
- **À corriger au lot 7** : `decode::initialize()` vérifie avformat, avcodec,
  avutil, avfilter, swscale et swresample, mais **pas avdevice** ; le § 7
  demande de l'inclure quand la feature est active. Le build actuel passe car
  les six majeures suffisent, mais un module `device` chargé avec un
  `libavdevice` incompatible ne serait pas détecté.

### C.3 Bibliothèques, rpath et dav1d

Sept `NEEDED` FFmpeg dans `libsion_video.so` : `libavcodec.so.63`,
`libavdevice.so.63`, `libavfilter.so.12`, `libavformat.so.63`,
`libavutil.so.61`, `libswresample.so.7`, `libswscale.so.10`, plus
`libgcc_s.so.1`, `libc.so.6`, `ld-linux-x86-64.so.2`.

| Bibliothèque | Octets | MiB |
|---|---:|---:|
| `libavcodec.so.63.1.102` | 92 882 960 | 88,6 |
| `libavfilter.so.12.1.102` | 33 349 472 | 31,8 |
| `libavformat.so.63.1.102` | 23 378 560 | 22,3 |
| `libavutil.so.61.1.102` | 8 617 640 | 8,2 |
| `libavdevice.so.63.1.102` | 5 684 520 | 5,4 |
| `libswscale.so.10.1.102` | 2 250 712 | 2,2 |
| `libswresample.so.7.1.102` | 502 728 | 0,5 |
| **Total** | **166 666 592** | **158,9** |

- **dav1d est statique** : aucun `NEEDED` `libdav1d` dans `libavcodec`, et
  `strings` montre `libdav1d %s` / `libavcodec/libdav1d.c`. Côté Windows,
  aucun `dav1d.dll` n'est livré. **Rien à empaqueter en plus.**
- `libavcodec` ne déclare que `libswresample`, `libavutil`, `libm`,
  `libpthread`, `libdl`, `libgcc_s`, `libc`, `ld-linux`, `libmvec` — pas de
  `libva`, `libvpl` ni `OpenCL` au link (chargés par `dlopen` à la demande).
- Les bibliothèques BtbN n'ont **ni RUNPATH ni RPATH** (seulement un SONAME).
- **Essai `ldd` sans `LD_LIBRARY_PATH`**, les sept bibliothèques copiées à côté
  du module : les sept se résolvent depuis le répertoire du module, et le
  module se charge réellement (`check`, `info`, `play` → 0) sans qu'aucun
  `libav*` ne soit pris dans `/usr/lib`. Cela fonctionne parce que
  `libsion_video` déclare les sept en `NEEDED` ; la résolution transitive n'est
  pas garantie par `$ORIGIN`.
- **Piège vérifié** : avec `libavfilter`/`libavutil` absents du répertoire (mais
  présents dans `/usr/lib`), `ldd` les résout **dans `/usr/lib`** sans erreur.
  Un paquet incomplet peut donc mélanger BtbN et FFmpeg système de même
  SONAME. `check-gpui-package.py` doit exiger les sept fichiers **et** vérifier
  le chemin résolu de chaque `NEEDED`.

### C.4 Périphériques et codecs (exécution réelle)

Sonde C liée à BtbN (`work/probe.c`) + sonde Rust `ffmpeg-next` (`work/devprobe`,
`ffmpeg-sys-next` 9.0.1 comme le dépôt) :

```
-- input devices (nofile=1) --
fbdev, kmsgrab, lavfi, openal, oss, pulse, video4linux2,v4l2, x11grab
-- v4l2 list_input_sources --
avdevice_list_input_sources(v4l2) -> 2
  /dev/video1 | HD Pro Webcam C920
  /dev/video0 | HD Pro Webcam C920
-- device::input::video() (ffmpeg-next) --
fbdev, kmsgrab, lavfi, video4linux2,v4l2, x11grab
count=2 ; DEV /dev/video1 | HD Pro Webcam C920 ; DEV /dev/video0 | HD Pro Webcam C920
```

`lavfi` (indev) est présent : utile au lot 11 pour générer des fixtures sans
binaire externe. `avdevice_list_input_sources` et `device::Info` fonctionnent
avec `ffmpeg-sys-next` 9.0.1.

Encodeurs (présence puis ouverture réelle avec un format valide) :

| Encodeur | Présent | `avcodec_open2` | Format imposé |
|---|---|---|---|
| `libsvtav1` | oui | 0 | yuv420p |
| `libaom-av1` | oui | 0 | yuv420p |
| `libopenh264` | oui | 0 (avertit si profil/débit non réglés) | yuv420p |
| `mpeg4` | oui | 0 | yuv420p |
| `libwebp` | oui | 0 | yuv420p |
| `libwebp_anim` | oui | non testé | — |
| `gif` | oui | 0 **avec rgb8** | **bgra refusé** ; accepte rgb8, bgr8, rgb4_byte, bgr4_byte, gray, pal8 |
| `aac` | oui | 0 | fltp |
| `libopus` | oui | 0 **avec flt** | **fltp refusé** ; accepte s16, flt |
| `mjpeg`, `ffv1` | oui | — | — |
| `libx264`, `libx265` | **non** | — | LGPL |
| `av1_vaapi`, `av1_nvenc`, `av1_qsv`, `av1_amf`, `av1_vulkan` | oui (listés) | non testés | matériel, sans `hwcontext` dans ffmpeg-next 9 |
| `h264_vaapi`, `h264_nvenc`, `h264_qsv`, `h264_amf`, `h264_vulkan`, `h264_v4l2m2m` | oui (listés) | non testés | matériel |

Décodeurs : `av1`, `libdav1d`, `h264`, `hevc`, `vp9`, `libvpx-vp9`, `opus`,
`aac`, `mjpeg`, `ffv1` — **tous présents**. Le décodeur **par défaut** d'AV1
est `libdav1d` (et non le décodeur natif `av1`) : la lecture AV1 du client
passera donc bien par dav1d statique.

Muxeurs : `mp4`, `matroska`, `ogg`, `webp`, `gif`, `mpegts` — **tous présents**.

Conséquences directes :
- le lot 6 doit convertir vers `rgb8`/`bgr8` avant l'encodeur `gif` (le
  `paletteuse` sort un format non accepté s'il est laissé en BGRA) ;
- le lot 3 doit convertir vers `s16`/`flt` avant `libopus` ;
- les encodeurs matériels sont **listés** mais inutilisables sans le FFI
  `hwcontext` : le lot 5 reste logiciel (SVT-AV1/AOM), lot 5b inchangé.

### C.5 `yt-dlp` sans ffmpeg — mesures brutes

Protocole : `PATH` réduit à un dossier contenant seulement `deno`, `node`,
`bun`, `python3` (aucun `ffmpeg`, aucun `ffprobe`), `yt-dlp` 2026.08.19 lancé
par `/usr/bin/yt-dlp`. URL d'essai :
`https://www.youtube.com/watch?v=jNQXAC9IVRw` (19 s, formats 144p à 240p).

`-F` : **24 formats — 12 « video only », 12 « audio only », 0 combiné**.
Extraction par le client `visionos` par défaut.

**(a) Format combiné.**

```
$ yt-dlp --simulate -f "best[acodec!=none][vcodec!=none]" --print "%(format_id)s|%(ext)s|%(vcodec)s|%(acodec)s" URL
ERROR: [youtube] jNQXAC9IVRw: Requested format is not available. Use --list-formats for a list of available formats
(exit 1)
```

Le raccourci « un seul fichier » ne s'applique pas à YouTube avec ce client :
même `b[height<=H]` n'existe pas. Il reste valable pour les hébergeurs
progressifs, à détecter au cas par cas.

**(b) Deux flux séparés.**

```
$ yt-dlp -f "bv[height<=144][ext=mp4]+ba[ext=m4a]" -o "merge.%(ext)s" URL
[info] jNQXAC9IVRw: Downloading 1 format(s): 603+140
WARNING: You have requested merging of multiple formats but ffmpeg is not installed. The formats won't be merged
...
(exit 0)
```

Fichiers obtenus : `merge.f603.mp4` (187 443 o) et `merge.f140.m4a`
(309 288 o). **Aucun `merge.mp4`.** Le code de sortie est **0**.

Avec `--print "after_move:SION_FILE:%(filepath)j"`, yt-dlp imprime quand même
`SION_FILE:"…/source.mp4"` — un chemin qui n'existe pas — et sort **0**. Comme
GPUI passe `--no-warnings`, l'avertissement de fusion est invisible dans les
journaux : sans vérification d'existence, l'import échouerait plus loin sur une
sonde de fichier absente, avec un message trompeur.

**(c) `--download-sections`.**

```
$ yt-dlp --download-sections "*00:00:02-00:00:05" --force-keyframes-at-cuts -f 160 -o "section.%(ext)s" URL
[info] jNQXAC9IVRw: Downloading 1 time ranges: 2.0-5.0
ERROR: You have requested downloading the video partially, but ffmpeg is not installed. Aborting
(exit 1, aucun fichier)
```

L'option est refusée **avant** tout téléchargement. La perte est donc propre :
message court, rien à nettoyer.

**(d) Options actuelles à retirer.** `imports.rs:176-188` utilise
`--format`, `--postprocessor-args ffmpeg:…`, `--downloader-args ffmpeg:…`,
`--download-sections`, `--force-keyframes-at-cuts`, `--merge-output-format mkv`,
`--no-progress`, `--no-warnings`, `--max-filesize 256M`.
`chat_video.rs:405-430` ajoute `--ignore-config`, `--playlist-items 1`,
`--no-simulate`, `--quiet`, `--progress`, `--newline`, `--progress-delta 0.5`,
`--socket-timeout 20`, `--retries 3`, `--max-filesize 2G`,
`-S res,vcodec:av1,acodec:opus`, `-f bv*[height<=H]+ba/b[height<=H]`,
`--ffmpeg-location`, `--progress-template`, `--print after_move:…`,
`--downloader-args ffmpeg_i/ffmpeg_o`, `--postprocessor-args ffmpeg_i/ffmpeg_o`.
À conserver : `--no-playlist`, `--playlist-items 1`, `--ignore-config`,
`--socket-timeout`, `--retries`, `--max-filesize`, `-S`, `--progress-template`.
À ajouter : `--hls-prefer-native` (sans ffmpeg, yt-dlp a déjà téléchargé le HLS
en natif — vu `[hlsnative]`), et une vérification de fichier côté Rust.

### C.6 Tailles, archive et décision 10a/10b

| Mesure | Octets | MiB |
|---|---:|---:|
| 7 bibliothèques Linux | 166 666 592 | 158,9 |
| Archive BtbN Linux (`.tar.xz`) | 62 929 468 | 60,0 |
| 7 bibliothèques Linux en `.tar.gz` (niveau 6) | 70 656 648 | **67,4** |
| 7 DLL Windows | 154 556 416 | 147,4 |
| Archive BtbN Windows (`.zip`) | 76 501 880 | 73,0 |
| Archive GPUI Linux actuelle (9 nov.) | 86 502 157 | 82,5 |

L'ajout des sept bibliothèques à l'archive GPUI la porterait à **~150 MiB**
(82,5 + 67,4), soit +81 % ; le binaire statique actuel n'ajoutait que ~22 MiB
compressés. L'arbre BtbN extrait fait 202 Mo, mais seules les sept
bibliothèques doivent être livrées (`bin/`, `include/`, `doc/`, `man/` restent
dehors).

**Décision :** 10a (BtbN tel quel) est confirmé pour la phase de validation
dev/bêta ; **10b (build allégé pinné, ≤ 40 Mo décompressé) reste un critère de
release** pour Linux. Windows est neutre : les DLL sont déjà dans l'installeur
Tauri (147,4 MiB) ; on retire `ffmpeg.exe` et on ajoute `sion_video.dll`
(~0,6 Mo).

### C.7 Décisions des lots 1 à 11 après mesures

| Lot | Décision |
|---|---|
| 1 (`ffprobe`) | **Fait le 16/11** : quatre appels remplacés par `sion_video_info_v1`, aucune entrée `v2` nécessaire ; borne métadonnées portée à 16384 px ; preuves au lot 1. |
| 2 (lecteur natif) | **Fait le 16/11** : `Player` natif obligatoire, aucun repli processus, `SION_GPUI_VIDEO_BACKEND` supprimé ; preuves au lot 2. `check_v1` couvre six bibliothèques ; ajouter avdevice au lot 7. |
| 3 (audio) | **Fait le 16/11** : `sion_audio_decode_v1` et `sion_audio_encode_v1` remplacent les quatre sites ; PCM identique octet pour octet à `ffmpeg` sur les cas du client ; `libopus` passe par `swresample` en `s16`, 5.1 conservé. Preuves au lot 3. |
| 4 (remux/yt-dlp) | **Fait le 17/11** : pas de format combiné sur YouTube → deux téléchargements ; `sion_video_remux_v1` assemble et découpe ; aucune option ffmpeg vers yt-dlp ; fichiers réels détectés sur disque ; MP4 exact (edit list), MKV démarre à l'image clé (documenté). Preuves au lot 4. |
| 5 (conversion) | **Fait le 17/11** : `libsvtav1`, `libaom-av1`, `mpeg4`, `aac` s'ouvrent ; **`libopenh264` est absent** du FFmpeg système lié ici (présent dans le BtbN), donc le repli mesuré est MPEG-4. Reel 1080p 60 s : 212 MiB → 16,5 MiB en 18,6 s (AV1) ou 11,6 s (MPEG-4), lisible par le module, sans `ffmpeg`. Matériel listé mais sans `hwcontext` → 5b inchangé, rien fait. Preuves au lot 5. |
| 6 (mèmes) | **Fait le 17/11** : `sion_video_meme_v1` remplace `meme_prepare` côté GPUI (GIF `palettegen`/`paletteuse` avec alpha binaire et cadence source, passes OpenH264/MPEG-4, vignette WebP, JSON `PreparedMeme`, temporaires 0600) ; `libx264` absent, `gif` exige `pal8`/`rgb8`/`bgr8` (pas `bgra`), d'où la chaîne `paletteuse → format=pal8`. Bannière SVT-AV1 coupée par `SVT_LOG=1`. Preuves au lot 6. |
| 7 (caméras) | **Fait le 17/11** : `sion_video_cameras_v1` (sysfs Linux, dshow Windows) et `sion_video_camera_v1` (v4l2/dshow → I420 1280×720 à 30 im/s) ; `libavdevice` ajouté aux `NEEDED` et à `check_v1` ; C920 mesurée à 92 images/3,141 s, 0,320 s CPU contre 0,34 s pour l'ancien processus `ffmpeg`. Le filtre sysfs Linux est conservé (une C920 = `video0` seulement). Preuves au lot 7. |
| 8 (outil) | Confirmé, inchangé. |
| 9 (Windows) | Confirmé : `avdevice-63.dll` contient dshow et importe `dsound`, `AVICAP32`, `ole32`, `OLEAUT32`, `WINMM` ; pas de `dav1d.dll` ; les `.lib` d'import sont présents. |
| 10 (distribution) | **Fait le 17/11** : module + sept `.so` BtbN dans `sion-gpui-libs/`, `RUNPATH=$ORIGIN`, `package-gpui.sh` refuse un paquet incomplet ou un programme ffmpeg, `check-gpui-package.py` vérifie SONAMEs/`NEEDED`/chemins `ldd` et décode. Archive **152,1 MiB** (365,0 MiB installés), vérifiée sous bwrap (libs système masquées) et en conteneur Debian sans ffmpeg. **10b construit et mesuré** : 12,1 MiB + 24,5 MiB tiers = **36,7 MiB** (≤ 40 Mo), suite `sion-video` 36/36 ; **intégré au paquet au lot 11**. |
| 11 (tests) | **Fait le 17/11** : FFmpeg lite intégré (`--disable-autodetect`, 8 tiers copiés et vérifiés), paquet **100,8 MiB** / installé **242,9 MiB**, preuve bwrap + encodage AV1/H.264/Opus/GIF/WebP + caméra, fixtures commitées (700 Ko) sans programme ffmpeg, garde `no_gpui_site_spawns_ffmpeg_or_ffprobe`, suite GPUI **283 passed** sous PATH sans ffmpeg, Avancé **3 passes vertes**, job CI Linux. Reste : Windows réel et portabilité glibc. |
