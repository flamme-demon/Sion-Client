# Sion `webrtc-sys` patches — base 0.3.55

Copie du crate publié **`webrtc-sys` 0.3.55** (LiveKit 0.12.0), vendorisée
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
