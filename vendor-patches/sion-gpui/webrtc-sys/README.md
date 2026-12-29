# Sion `webrtc-sys` patches — base 0.4.0

Copie du crate publié **`webrtc-sys` 0.4.0** (LiveKit 0.13.0), vendorisée
uniquement pour GPUI via `[patch.crates-io]` dans `sion-gpui/Cargo.toml`.
`src-tauri` garde sa copie 0.3.49 : Tauri est figé et n'est plus une contrainte
de compilation de ce lot.

Chaque patch indique sa raison et la condition de retrait. Le code Sion est
marqué `Sion`/`// Sion:` dans les sources.

## Conservés

- **Feature `sion-audio`** — `Cargo.toml`, `build.rs`, `src/lib.rs`,
  `include/livekit/sion_audio.h`, `src/sion_audio.{cpp,rs}`,
  `src/peer_connection_factory.cpp`.
  APM logiciel du micro (AEC/AGC réglables), mixeur natif du sonboard, sonde
  de diagnostic et banc d'essai hors ligne. Le processeur RNNoise est le crate
  partagé `src-tauri/native-audio`, résolu par le chemin
  `../../../src-tauri/native-audio`. La feature reste optionnelle : sans elle
  la fabrique installe le builder APM amont inchangé.
  **Retirer quand** LiveKit expose un APM applicatif équivalent (aucun PR
  amont ouvert à ce jour).

- **Réinitialisation de l'ADM après `Terminate()`** —
  `include/livekit/adm_proxy.h`, `src/adm_proxy.cpp`
  (`ReinitPlatformAdmIfTerminated`, appelé par `Init()` et
  `AcquirePlatformAdm()`). Sans cela, une fabrique de pairs recréée après
  expiration de la première connexion vocale laisse l'ADM de plateforme
  terminé : « -1 recording devices », silence jusqu'au redémarrage.
  **Retirer quand** l'amont réinitialise lui-même un ADM terminé
  (`Initialized()` faux) dans `AcquirePlatformAdm()`.

- **Reconstruction de l'ADM coupé par le serveur audio** (0005) —
  `include/livekit/adm_proxy.h`, `src/adm_proxy.cpp`,
  `include/livekit/audio_device_controller.h`,
  `src/audio_device_controller.{cpp,rs}`.
  Le 19/12, PipeWire saturé (64 clients) a coupé la connexion PulseAudio de
  l'ADM chez un membre : « playout stream failed, err=11 », puis err=15 à
  chaque démarrage, appel muet jusqu'à le quitter. Un démarrage de lecture ou
  de capture qui échoue reconstruit l'ADM une fois (`RebuildPlatformAdm` :
  Terminate puis Init, état rebranché par `ApplyPlatformAdmState`), et
  `restart_platform_adm()` expose la reconstruction (libwebrtc 0002,
  livekit 0003 : `PlatformAudio::restart()`), appelée par la garde du micro
  de sion-gpui. Le test ignoré `moteur_audio_sans_fuite_de_connexion` vérifie
  qu'elle remplace la connexion sans en ajouter.
  **Retirer quand** l'amont reconnecte lui-même un ADM dont le serveur audio
  a coupé la connexion.

- **`CUDA_HOME` dans `rerun-if-env-changed`** — `build.rs`.
  Définir `CUDA_HOME` après un premier build ne relançait pas le script : les
  objets C++ restaient compilés sans NVENC (CI Windows du 2026-09-13).
  **Retirer quand** l'amont déclare cette variable (une ligne à supprimer).

- **Correctif SPS H.264 VAAPI + sonde hors processus** —
  `src/vaapi/vaapi_h264_encoder_wrapper.cpp`.
  `bitstream_put_ui` : un mot commençant sur une frontière de 32 bits évaluait
  `buffer[pos] << 32`, indéfini ; clang ≥ `-O1` supprimait le dernier octet du
  préfixe Annex-B et Mesa/radeonsi abortait au premier `vaRenderPicture`.
  `packed_header_is_valid` refuse un en-tête sans préfixe avant de le passer au
  pilote. `sion_vaapi_h264_probe(W,H)` encode trois images synthétiques pour
  la sonde enfant `sion-gpui --probe-vaapi-encode=WxH`.
  **Retirer quand** l'amont applique le correctif `bit_left == 32` (vérifié
  absent de 0.3.55). Le rétroportage VAAPI `release_frame_param_bufs` n'est
  **pas** reporté : il est présent dans 0.3.55.

- **`AudioSourceInterface::SetVolume`** — `include/livekit/audio_track.h`,
  `src/audio_track.cpp`, `src/audio_track.rs` (`set_volume`).
  Gain de lecture local par piste (curseur du son de partage reçu). Le pont
  sûr correspondant est dans `vendor/libwebrtc`.
  **Retirer quand** l'amont expose `set_volume` sur `AudioTrack`.

- **`UniqueVideoFormats`** — `include/livekit/unique_video_formats.h`,
  `src/video_encoder_factory.cpp`, `src/video_decoder_factory.cpp`.
  Déduplique les codecs identiques déclarés par les fabriques logicielle,
  matérielle et préencodée (1 045 avertissements `Factory produced duplicate
  codecs` sur une capture Windows). Les profils/niveaux H264 et les modes de
  paquetisation restent distincts. Candidat à une PR amont.
  **Retirer quand** l'amont déduplique `GetSupportedFormats()`.

- **Garde AV1 de la fabrique de décodeurs** — `src/video_decoder_factory.cpp`.
  N'annonce AV1 que si `RTC_DAV1D_IN_INTERNAL_DECODER_FACTORY` est défini ;
  sinon le SFU négociait AV1 et le partage restait noir.
  **Retirer quand** l'amont conditionne cette déclaration.

- **Politique ICE « route par défaut »** —
  `include/livekit/sion_network.h`, `src/sion_network.{cpp,rs}`,
  `src/peer_connection_factory.cpp`, `build.rs`, `src/lib.rs`.
  Sous Linux sans NetworkMonitor, libwebrtc classe toutes les interfaces en
  `ADAPTER_TYPE_UNKNOWN` et peut préférer un pont Docker (`br-*`) à
  l'interface par défaut ; la suppression du réseau faisait alors tomber la
  session. `SionNetworkManager` écarte les interfaces virtuelles quand le
  drapeau est actif et remonte l'interface qui porte la route par défaut.
  Drapeau désactivé par défaut : Tauri garde le comportement amont. GPUI
  l'active dans `sion-gpui/src/main.rs`.
  **Retirer quand** libwebrtc fournit un `NetworkMonitor` Linux ou une
  préférence par route par défaut.

- **Journalisation du captureur d'écran** — `src/desktop_capturer.cpp`.
  Trace `allow_pipewire`/`allow_x11` avant `CreateScreenCapturer` : sous
  Wayland, distingue le backend PipeWire du repli X11 (partage vide).
  **Retirer quand** le diagnostic n'est plus nécessaire.

- **Durcissement NVDEC (Linux)** — `src/nvidia/nvidia_decoder_factory.{h,cpp}`,
  `src/nvidia/h264_decoder_impl.cpp`, `src/nvidia/h265_decoder_impl.cpp`,
  `src/nvidia/cuda_context.cpp`.
  Une `NVDECException` qui s'échappe d'un rappel WebRTC termine le processus
  (`SIGABRT` à la première image d'un partage reçu, pilote NVIDIA 580). Sonde
  réelle d'ouverture de session, `g_nvdec_failed` process-global, créations et
  décodage sous try/catch, repli logiciel. `cuda_context.cpp` renvoie `false`
  (et non un `CUresult` non nul) quand l'initialisation échoue.
  **Retirer quand** l'amont encapsule NvDecoder/NVDEC de la même façon.

- **Portage NVIDIA Windows** (reporté le 2026-12-01, quand GPUI a eu son
  paquet Windows) : bloc CUDA de `build.rs` (branche `windows`),
  `LoadLibraryA`/`GetProcAddress` dans `nvidia_{encoder,decoder}_factory.cpp`,
  `src/nvidia/nvcuvid_windows.cpp`, `cuda.lib`, `WIN32_LEAN_AND_MEAN`. Copie
  conforme de la version Tauri. Le `cuda.lib` de l'archive cudart charge
  `nvcuda.dll` à la demande : l'exe ne l'importe pas et démarre sans pilote
  NVIDIA (vérifié sur `sion-client.exe` 2.0.2). Sans ce bloc, `sion-gpui.exe`
  sortait sans NVENC/NVDEC et le contrôle de la release échouait.

- **CUDA sans bruit** (`0003-cuda-sans-bruit.patch`, 2026-12-03) — `build.rs`.
  `sion-gpui/.cargo/config.toml` pose `CUDA_HOME=/opt/cuda` par défaut : sur
  une machine sans CUDA (AMD, Intel), chaque build affichait deux
  avertissements « cuda.h not found ». Le premier ne sort plus que si le
  dossier `CUDA_HOME` existe sans `cuda.h` (installation cassée), le second
  (Linux) que si un pilote NVIDIA est chargé (`/proc/driver/nvidia`). La
  release n'en dépend pas : elle compte elle-même les marqueurs NVENC/NVDEC
  du binaire. **Retirer quand** l'amont tait ces messages hors machine NVIDIA.

- **VAAPI sans pilote au démarrage d'appel**
  (`0004-vaapi-sans-pilote-au-demarrage.patch`, 2026-12-17) —
  `src/vaapi/vaapi_encoder_factory.cpp`. `IsSupported()`, appelé à chaque
  création de la fabrique de pairs (début d'appel) et à chaque liste des
  encodeurs, ouvrait un affichage VA : `vaInitialize` charge le pilote VA du
  GPU, sous Mesa `libgallium` + `libLLVM` (≈ 130 Mo résidents, jamais
  déchargés). Sous Linux il vérifie désormais seulement libva, libva-drm et
  un nœud de rendu accessible ; l'encodeur ouvre son affichage à sa création.
  Sion ne demande l'encodeur matériel qu'après sa propre sonde hors processus
  (`vaapi_probe.rs`), et la caméra publie en VP8 (pas de VAAPI).
  **Retirer quand** l'amont reporte l'ouverture de l'affichage à la création
  de l'encodeur.

## Non reportés (GPUI ne les compile pas)

- **Android** : rien de spécifique n'était nécessaire sur cette base. Le JAR
  `libwebrtc` vient du même artefact que le `.a` (géré par
  `webrtc-sys-build`).

## Retirés car l'amont 0.3.55 les fournit

- **Identifiants de périphérique par index** : l'amont renvoie désormais
  `index:<n>` quand le GUID est vide, et sait le résoudre dans
  `set_playout_device_by_guid` / `set_recording_device_by_guid`. Aucune
  occurrence de l'ancien préfixe `sion-adm-index:` dans le code ; seules des
  valeurs persistées côté configuration pourraient le porter.
- **Rétroportage de la fuite VAAPI** (`frame_param_bufs`,
  `release_frame_param_bufs`, `MAX_FRAME_PARAM_BUFS`) : présent dans 0.3.55.


---

# Notes de l'ancienne copie Tauri/Android

Android et Tauri utilisaient leur propre copie (webrtc-sys 0.3.49, libwebrtc 0.3.52).
Ils partagent maintenant celle de GPUI ; ces notes en gardent l'historique.

## Sion capture-processing extension

Based on the published `webrtc-sys` **0.3.49** crate, used by LiveKit 0.9.3
(rebased from 0.3.43 on 02/10: LiveKit #1212 made `AdmProxy` worker-thread
affine — candidate fix for the capture-thread crash on voice reconnection).
The original sources and notices are retained. Sion modifications:

- `Cargo.toml`: optional `sion-audio` feature and local processor dependency.
- `build.rs`: `cargo:rerun-if-env-changed=CUDA_HOME` — sans cette ligne, définir
  CUDA_HOME après coup ne relance pas le script : cargo réutilise les objets C++
  compilés sans NVENC et l'app ressort silencieusement sans codecs NVIDIA
  (vécu en CI Windows le 2026-09-13 : la variable arrivait, le cache était
  périmé). À conserver tant que le chemin NVIDIA est compilé conditionnellement.
- `build.rs` : bloc NVIDIA **porté dans la branche `windows`** (il n'existait
  que côté Linux) + macros du prébuilt (`webrtc_defines()`, sinon
  `PlatformThreadId` non défini) + `WIN32_LEAN_AND_MEAN`/`NOMINMAX` (conflits
  winsock) + `cuda.lib` au lieu des shims ELF.
- `src/nvidia/nvidia_{encoder,decoder}_factory.cpp` : portage Windows du
  chargement — `dlfcn.h` n'existe pas, `LoadLibraryA`/`GetProcAddress`/
  `FreeLibrary` sous `_WIN32`, DLL du pilote (`nvEncodeAPI64.dll`,
  `nvcuvid.dll`, dans System32) au lieu des noms POSIX. Même schéma que
  `cuda_context.cpp`, déjà cross-plateforme.
- `src/nvidia/nvcuvid_windows.cpp` (nouveau, Windows) : les 13 fonctions
  NVDEC appelées par les décodeurs (`cuvidCreateDecoder`, `cuvidMapVideoFrame64`,
  `cuvidParseVideoData`…) fournies comme redirections dynamiques vers
  `nvcuvid.dll`. Même raison que les shims ELF côté Linux : NVIDIA ne
  publie pas de bibliothèque d'import pour cette API du pilote. Sans pilote,
  chaque appel rend `CUDA_ERROR_NOT_INITIALIZED` — pas de crash, repli
  décodage logiciel.
- `build.rs`, `src/lib.rs`: compile/export the extension only with that feature.
- `src/peer_connection_factory.cpp`: install the capture APM builder behind
  `SION_NATIVE_AUDIO`; upstream behavior is preserved without the feature.
- `include/livekit/sion_audio.h`, `src/sion_audio.{rs,cpp}`: capture callback,
  software processing configuration, native soundboard render mixer, effective
  APM diagnostic and offline harness.
- `src/audio_device_controller.cpp`: expose an opaque index-based device ID
  when the Linux ADM enumerates named endpoints with empty GUIDs, and resolve
  that ID back to the same ADM index when selecting a device.
- ~~`src/adm_proxy.cpp` (Android) : transport audio remis à l'ADM créé à la
  demande~~ — repris par LiveKit dans 0.3.44 (#1212), patch retiré.
- `src/adm_proxy.cpp`, `include/livekit/adm_proxy.h` (toutes plateformes,
  sur le fil de travail de WebRTC depuis #1212) :
  `ReinitPlatformAdmIfTerminated()`, appelé par `Init()` et
  `AcquirePlatformAdm()`. Toujours nécessaire en 0.3.49 : `Init()` y reste
  sans effet et la création paresseuse s'arrête si l'ADM existe déjà. Un `Terminate()` du proxy (fabrique de pairs
  recréée quand une première connexion au serveur vocal expire) laissait
  l'ADM de la plateforme terminé : « -1 recording devices, -1 playout
  devices », « Unable to set playout device », silence jusqu'au redémarrage
  de l'appli (26/09, 01/10).
- `audio_track.{h,cpp,rs}`: expose the existing WebRTC
  `AudioSourceInterface::SetVolume` operation for per-share local playback
  gain. The small safe Rust forwarding method lives in `vendor/libwebrtc`.

The proxy forwards WebRTC's APM interface unchanged except for `ApplyConfig`:
AEC and digital AGC follow the application settings and built-in noise
suppression stays disabled. This also applies when the voice engine reapplies
source options after publishing or reconnecting. The actual capture and render
paths remain owned by the same WebRTC APM, preserving its echo-reference timing.

The capture post-processor calls `sion-native-audio` directly through CXX.
Its per-channel RNNoise state is owned by the capture thread. No PCM goes
through Tauri, Web Audio, an application queue or a second microphone capture.
A weak registry lets settings reach existing APM instances without retaining
ended rooms. Application settings are atomically published; APM configuration
updates are serialized outside the capture callback.

RNNoise expects 480 samples of float PCM in the signed 16-bit range. Lower-rate
APM buffers use WebRTC's sinc resamplers, constructed during initialization.
When RNNoise is off, resampling and denoising are bypassed. When enabled, the dry
branch is delayed by one 10 ms frame to align with RNNoise's output.

The render pre-processor consumes decoded 48 kHz mono soundboard clips from a
bounded native queue and mixes them before WebRTC analyzes the reverse stream.
Consequently the clip follows the selected PlatformAudio output and is included
in the AEC reference. Concurrent clips overlap and saturate safely. Encoded
media remains downloaded and decoded by the web UI; a clip crosses Tauri once
as PCM, rather than sending realtime frames over IPC.

On an SDK update, review the entire `AudioProcessing` interface against the
pinned WebRTC headers, keep every forwarding method, and run both the Rust DSP
tests and the C++/Rust offline integration tests. Do not assume that changing
`PlatformAudio::configure_audio_processing` configures the desktop software APM.

The extension changes application processing only. It does not replace the
SDK's prebuilt libwebrtc, its media transport, desktop capture or device routing.

### Diagnostic capture d'écran (Linux/Wayland)

`src/desktop_capturer.cpp` journalise sur stderr les options effectives du
capturer (`allow_pipewire`, `allow_x11`) avant `CreateScreenCapturer`. Sous
WRY, la liste des sources ne contient qu'une entrée anonyme et la capture
renvoie des erreurs temporaires en boucle : ces logs permettent de confirmer
si le backend PipeWire (portail XDG) a bien été retenu ou si le binaire est
retombé sur X11, qui ne voit rien sous Wayland natif.

### Durcissement NVDEC (13/09/2026) — échec logiciel au lieu d'un abort

**Symptôme** : chez un testeur NVIDIA (pilote propriétaire 580), le client
mourait sur `SIGABRT` (`IOT instruction (core dumped)`) à la **première image
du partage reçu**. La pile pointait `webrtc::internal::AudioSendStream` d'un
côté, et surtout : `NvCodec/.../NvDecoder.cpp` lève `NVDECException` sur tout
échec d'appel cuvid, alors que :
- `NvidiaH264DecoderImpl::Configure()` construisait son `NvDecoder` **sans
  try/catch** ;
- `IsNvdecRuntimeAvailable()` ne testait qu'un `dlopen("libnvcuvid.so.1")` —
  il prouve la présence de la bibliothèque, pas que le pilote sait ouvrir une
  session de décodage H264 sur ce GPU ;
- WebRTC n'attrape pas : une exception qui s'échappe termine le processus.

**Correctif** (fichiers ci-dessous) :
- `nvidia_decoder_factory.{h,cpp}` : drapeau process-wide `g_nvdec_failed`
  (`NoteNvdecFailure`). Une fois positionné, `IsSupported()` renvoie faux — les
  flux suivants décodent en logiciel au lieu de re-tenter le matériel.
  - **sonde réelle** dans le constructeur : ouverture puis destruction d'une
    session `NvDecoder` H264 (4096×4096). Un `dlopen` réussi ne suffit plus.
  - `Create()` : créations H264/H265 sous try/catch.
- `h264_decoder_impl.cpp` / `h265_decoder_impl.cpp` : `Configure`, la boucle
  `Decode` et la récupération des images (`GetFrame` →
  `cuvidMapVideoFrame64`) sont sous try/catch ; l'échec marque NVDEC
  inutilisable et renvoie `WEBRTC_VIDEO_CODEC_ERROR` au lieu de propager.

`LK_DISABLE_NVDEC=1` reste le contournement manuel (coupe la fabrique).

**Avertissement distinct** : les fabriques matérielles et logicielles peuvent
déclarer les mêmes profils H264 (`Factory produced duplicate codecs`). WebRTC
dédoublonne ces profils ; les déclarations identiques sont maintenant retirées
à la source (voir ci-dessous).

#### 12/10 — paramètres de débit vidéo cohérents dans le BUNDLE

Les journaux Windows de la bêta 10 montrent une collision VP8 réellement
refusée avec `INVALID_PARAMETER` : le payload 109 porte
`x-google-start-bitrate=1000` dans une section vidéo et aucun paramètre dans
une autre. `livekit` 0.9.3 complète les fmtp existants et détecte leur absence
par payload dans tout le SDP, alors que la présence se vérifie par section.

`libwebrtc/src/native/video_sdp.rs` complète le paramètre manquant uniquement
pour un codec, un payload et un groupe BUNDLE identiques, lorsque les autres
paramètres concordent et qu'une valeur positive unique existe. Les profils
différents, hints contradictoires, transports indépendants et sections
rejetées restent inchangés. `SessionDescription::parse` applique ce correctif
avant la création native : l'offre validée localement et l'offre envoyée
contiennent ainsi les mêmes paramètres. Six tests purs couvrent la régression,
les autres codecs, l'idempotence et les limites du correctif.

#### 12/10 — déclarations de codecs uniques

La capture Windows du 12/10 compte 1 045 avertissements de codecs déclarés
plusieurs fois. `GetSupportedFormats()` concaténait les listes logicielles,
matérielles et préencodées. Les listes d'encodage et de décodage passent
maintenant par `UniqueVideoFormats` : la première déclaration est conservée
pour un nom de codec et des paramètres SDP identiques. Les niveaux/profils
H264, les modes de paquetisation et les paramètres matériels distincts ne
sont pas fusionnés. Le choix du backend et `GetImplementations()` conservent
leurs listes complètes.

Le test C++ `test/unique_video_formats_test.cc`, exécuté avec les en-têtes,
définitions et libc++ du prébuilt WebRTC, couvre les doublons VP8/VP9/AV1/H264,
la priorité de la première déclaration et les formats qui doivent rester
distincts. Un test de négociation native crée deux transceivers vidéo,
reproduit le hint VP8 manquant et vérifie `set_local_description` après
normalisation.

Validation du 12/10 : `cargo test --lib video_sdp` (sept tests),
`cargo check --tests` et le test natif caméra/partage exécuté séparément
réussissent sous Linux. Sur flammemob, le test C++ passe avec MSVC et le
prébuilt Windows ; les six tests SDP et la négociation native à deux pistes
passent aussi. Pour cette dernière, le normaliseur corrigé est appliqué avant
le parseur du LiveKit déjà compilé dans le cache Windows. Ces tests sont
isolés dans `%TEMP%\sion-warning-check-20261012` ; la validation d'un appel
avec un client Windows reconstruit reste à effectuer.

La même capture contient 9 674 avertissements `VideoReceiveStreamInterface
not connected to a VideoSink` entre 12:31:49 et 12:38:12. Ils commencent lors
de la publication de la webcam locale, avec des SSRC non signalés et une
collision BUNDLE. Les pompes du partage et de la webcam distante continuent
pourtant à recevoir des images : cela ne prouve pas un arrêt de la pompe
d'affichage. Vérifier cette séquence sur Windows après le correctif SDP avant
de modifier le cycle des récepteurs. L'AEC Windows configurée après
initialisation et les candidats ICE de composant 2 restent à examiner.

#### 14/11 — en-tête SPS H264 : shift 32 indéfini et sonde VAAPI

Le partage d'écran GPUI abortait dans `radeonsi_drv_video.so` au premier
`vaRenderPicture` (`*** buffer overflow detected ***`). La cause est dans
`bitstream_put_ui` : quand un mot de 32 bits commence sur une frontière de mot
(`bit_left == 32`), l'expression `buffer[pos] << bit_left` est un décalage de
32, indéfini en C++. Clang à partir de `-O1` la replie sur zéro : le dernier
octet (0x01) du préfixe Annex-B du SPS disparaît. Le parseur d'en-têtes
empaquetés de Mesa ne trouve alors aucun NAL, calcule une taille nulle et
`vlVaAddRawHeader` fait `MALLOC(0)` puis `memcpy(..., 4)` : fortify abortit
dans le pilote. GCC et clang `-O0` produisent le bon octet, ce qui explique
que le même code fonctionne selon les flags de compilation.

Correctifs :

- `bitstream_put_ui` traite explicitement le mot complet (`bit_left == 32`)
  sans décalage indéfini. Le flux SPS/PPS/slice redevient identique à la
  sortie `-O0`/GCC.
- `packed_header_is_valid` refuse un en-tête empaqueté sans préfixe Annex-B ou
  de moins de 5 octets, au lieu de laisser Mesa déborder.
- `sion_vaapi_h264_probe(width, height)` (extern "C", hors namespace
  `livekit_ffi`) encode trois images I420 synthétiques par le même chemin
  `Initialize`/`Encode`. Il est appelé uniquement par le processus enfant
  `sion-gpui --probe-vaapi-encode=WxH`, jamais dans le processus d'appel.

Reproduction isolée (wrapper vendored compilé hors libwebrtc, libva système) :
clang `-O2` abortait à la première image en 2560x720, 2560x1440 et 1920x1080 ;
clang `-O0` et g++ `-O2` réussissaient ; 5120x1440 est refusé proprement par le
pilote (`vaCreateContext`, statut 19). Après le correctif, clang `-O2` réussit
les trois tailles, la séquence de changement de taille et 6 Mb/s.

### Politique ICE « route par défaut » (23/11/2026)

**Symptôme** : chez un pair, libwebrtc choisissait un chemin ICE sur le pont
Docker `br-d8d2e00c3179` (172.26.0.x). Après la suppression du réseau Docker,
les envois échouaient en `errno 101` (`ENETUNREACH`), le serveur LiveKit
retirait la session (`ConnectionTimeout`) et le client refaisait une reconnexion
complète.

La cause est propre à Linux bureau : faute de NetworkMonitor, libwebrtc classe
toutes les interfaces en `ADAPTER_TYPE_UNKNOWN` (`enp2s0f1`, `wlp*`, `docker0`,
`br-*`). La préférence n'est alors plus tirée du type mais du tri de
`NetworkManagerBase::MergeNetworkList` (type, précédence d'adresse, puis clé
`nom+préfixe`), et un nom de pont peut passer devant `enp*`. Un
`network_ignore_mask` par type d'adaptateur est donc inopérant ici.

**Correctif** :

- `include/livekit/sion_network.h`, `src/sion_network.cpp` (nouveaux) :
  `livekit_ffi::SionNetworkManager`, sous-classe de `BasicNetworkManager`.
  - `GetNetworks()` appelle la base. Drapeau process-global
    `std::atomic<bool>` (défaut `false`) inactif : la liste est rendue
    **inchangée**, le client Tauri garde le comportement d'origine.
  - Drapeau actif : les préfixes d'interface `docker`, `br-`, `veth`, `virbr`,
    `vboxnet`, `vmnet`, `lxcbr`, `lxdbr`, `podman`, `cni`, `flannel`, `cali`,
    `vnet`, `kube` sont écartés ; sous Windows, les descriptions contenant
    `vEthernet`, `Hyper-V`, `VirtualBox` ou `VMware` aussi. Les VPN
    (`tun*`, `wg*`, `tailscale*`) restent candidats : quand la route par
    défaut passe par eux, ils *sont* l'interface par défaut.
  - L'interface par défaut est celle qui porte l'adresse rendue par
    `GetDefaultLocalAddress(AF_INET/AF_INET6)`. Sa préférence monte à 127
    (`kHighestNetworkPreference`, 8 bits hauts de la préférence locale d'un
    candidat) et elle est rendue en tête ; les autres réseaux physiques
    gardent une préférence plus basse et restent le secours ICE.
    `MergeNetworkList` réécrit ces préférences à chaque mise à jour : elles
    sont donc réappliquées à chaque appel. Le `const_cast` est assumé — les
    objets appartiennent au manager, on est sur le thread réseau.
  - Si le filtrage ne laisse aucun réseau, la liste de base non filtrée est
    rendue : la connectivité n'est jamais coupée.
  - Une seule ligne `[Sion][réseau] interface par défaut: … ; secours: … ;
    ignorées (virtuelles): …` est journalisée en `LS_WARNING` (les INFO ne
    traversent pas le filtre par défaut de libwebrtc), et seulement quand la
    décision change. `sion-gpui/src/webrtc_log.rs` reclasse ce préfixe en info.
- `src/peer_connection_factory.cpp` : la fabrique installe ce manager dans
  `PeerConnectionFactoryDependencies::network_manager`, avec les mêmes
  arguments que le `BasicNetworkManager` par défaut de `ConnectionContext`
  (`env`, socketserver du thread réseau, pas de NetworkMonitorFactory).
- `src/sion_network.rs` : pont cxx `sion_network`
  (`set_prefer_default_route(bool)`, `is_virtual_interface(&str, &str)`),
  enregistré dans `src/lib.rs` et `build.rs` sans condition de feature. Deux
  tests Rust couvrent les préfixes virtuels et les interfaces physiques/VPN.
- `sion-gpui/src/main.rs` : `set_prefer_default_route(true)` une fois au
  démarrage, après l'installation du puits de journal et avant toute salle
  LiveKit. Le client Tauri ne l'appelle jamais.

**Validation** : `cargo test -p webrtc-sys --lib sion_network` (deux tests),
`cargo build --bin sion-gpui`, `cargo check` du crate `src-tauri`.
