# Patch local `livekit` 0.13.0 (Sion GPUI)

Copie du crate publié **`livekit` 0.13.0** (crates.io, contenu identique à
l'archive `.crate`), vendorisée uniquement pour GPUI via `[patch.crates-io]`
dans `sion-gpui/Cargo.toml`. `src-tauri` reste sur la version du registre.

## Pourquoi

Mesuré sur l'instance réelle, trois partages d'écran H.264 VAAPI successifs
(0.9.5) :

| Ressource | Avant | Après 3 partages |
|---|---|---|
| threads `VideoEncoderQueue` | 1 | 4 |
| threads `AudioEncoderQueue` | 2 | 5 |
| contextes Mesa | n | +3 |
| clients DRM | n | +3 |
| VRAM | n | +342 Mo |
| GTT | n | +221 Mo |

Rien n'était libéré après l'arrêt des partages.

Cause : dans `src/room/participant/local_participant.rs`, `unpublish_track`
appelle `rtc_engine.remove_track(sender)` puis `track.set_transceiver(None)`,
mais n'arrête jamais le transceiver. Chaque publication crée un nouveau
transceiver : le `VideoSendStream` et son encodeur VAAPI de chaque partage
restent vivants.

`LocalVideoTrack::transceiver()` est `pub(crate)`, donc Sion ne peut pas
appeler `RtpTransceiver::stop()` depuis l'extérieur du crate ; d'où ce vendor.

## Patch

`src/room/participant/local_participant.rs::finish_unpublish` (depuis 0.13,
appelé par `unpublish_track` et par la republication après reconnexion) : mémorise le
transceiver avant `set_transceiver(None)`, puis appelle `stop()` après
`remove_track()`. Une erreur de `stop()` (peer connection déjà fermée) est
seulement journalisée : l'unpublish doit aboutir quand même. Le
`publisher_negotiation_needed()` existant est conservé ; la renégociation
retire la section média et détruit le canal/encodeur.

`RtpTransceiver::stop()` → `StopStandard()` du `libwebrtc` vendorisé.

## Avertissements amont (`0002-masquer-avertissements-amont.patch`)

`#![allow(warnings)]` en tête de `src/lib.rs`. Cargo coupe les avertissements
des crates du registre (`--cap-lints allow`), mais pas ceux d'une dépendance
par chemin : la copie locale affichait à chaque build les 23 avertissements du
code amont (champs et variantes dépréciés du protocole, code mort). Ce
patch rend à ce crate le traitement d'un crate du registre ; il masque aussi
ceux d'un futur patch Sion, à relire avec `cargo build` sans lui.

## À vérifier lors d'une mise à jour du SDK

- Si `unpublish_track` amont arrête désormais le transceiver (ou rend
  `transceiver()` public), **supprimer ce vendor et l'entrée
  `livekit = { path = "vendor/livekit" }`** de `[patch.crates-io]`.
- PR amont suivies : **#1692** « stop the transceiver when a track is
  unpublished » (ouverte, non fusionnée) et **#1381** « release RTP
  transceiver and FFI handle resources when unpublishing a track » (ouverte).
- Vérifier que `libwebrtc` demandé par la nouvelle version de `livekit`
  résout toujours vers `sion-gpui/vendor/libwebrtc` (0.5.0) et que
  `sion-gpui/vendor/webrtc-sys` reste à la version exigée par ce
  `libwebrtc` (0.4.0).

- **`PlatformAudio::restart()`** (0003) — `src/platform_audio/mod.rs`, `src/rtc_engine/lk_runtime.rs`.
  Reconstruit l'ADM de la plateforme quand le serveur audio a coupé sa
  connexion (voir webrtc-sys 0005). **Retirer avec** webrtc-sys 0005.
