# Sion `libwebrtc` patches — base 0.4.2

Copie du crate publié **`libwebrtc` 0.4.2** (LiveKit 0.12.0), vendorisée pour
GPUI via `[patch.crates-io]` dans `sion-gpui/Cargo.toml`. `src-tauri` garde sa
copie 0.3.52.

## `RtcAudioTrack::set_volume`

Fichiers : `src/audio_track.rs`, `src/native/audio_track.rs`, `src/lib.rs`,
`src/native/mod.rs`.

Expose le gain de lecture local déjà porté par `AudioSourceInterface::SetVolume`
du `webrtc-sys` vendorisé. Utilisé par le curseur de volume du son de partage
reçu ; plage applicative 0 à 1 (WebRTC accepte 0 à 10). Un `volume` non fini
ou hors plage est refusé sans toucher au gain courant.

**Retirer quand** `libwebrtc` expose `RtcAudioTrack::set_volume`.

## Contexte GLib privé du captureur d'écran

Fichier : `src/native/desktop_capturer.rs` (`start`).

Sous Wayland, l'amont crée `glib::MainLoop::new(None, false)`, c'est-à-dire sur
le contexte **global**. Avec une UI GTK/Tauri, ce contexte appartient à GTK ;
avec GPUI, il n'est itéré par personne et les réponses D-Bus du portail
ScreenCast ne sont jamais dispatchées : le sélecteur s'ouvre, la sélection
aboutit, aucune frame n'arrive.

Le patch crée un `MainContext` privé, le pousse en thread-default le temps de
`Start` (le proxy GDBus du portail y est attaché), puis l'itère sur son propre
thread. `SION_CAPTURE_NO_GLIB_LOOP=1` reproduit l'ancien comportement pour
diagnostiquer où la séquence s'arrête.

Limite prouvée le 14/11 : ce contexte privé ne couvre que la première moitié
de la séquence (les appels suivants partent d'un rappel de signal, sans
thread-default, et retombent sur le contexte global). Le contournement
applicatif `sion-gpui/src/portal_glib.rs` — itérer le contexte par défaut —
reste donc indispensable.

**Retirer quand** l'amont attache tous les appels du portail à un contexte
privé, ou quand GPUI n'a plus besoin de `portal_glib.rs`.

## Normalisation SDP Opus (`stereo` / `sprop-stereo` dans le BUNDLE)

Fichiers : `src/native/opus_sdp.rs` (nouveau),
`src/native/peer_connection.rs` (`set_remote_description`), `src/native/mod.rs`.

Le SFU annonce parfois `sprop-stereo=1` ou `stereo=1` sur une seule m-line
Opus du BUNDLE, avec le même payload (111) que les autres. libwebrtc rejette
alors la description (`A BUNDLE group contains a codec collision`,
`INVALID_PARAMETER`) à la connexion et à chaque renégociation.

Le normaliseur aligne uniquement `stereo`/`sprop-stereo` entre sections audio
du même groupe BUNDLE et du même payload Opus/48000/2 : un `1` explicite est
conservé, `0` et absence sont harmonisés, un fmtp absent est créé si
nécessaire. Les autres paramètres, codecs et transports sont inchangés ; une
description déjà cohérente est rendue telle quelle. Le SDP corrigé est
re-parsé avant l'appel natif ; en cas d'échec, la description d'origine est
conservée.

Huit tests dans `opus_sdp.rs` ; le test d'intégration `tests/opus_bundle.rs`
(côté `src-tauri`) passe par le `set_remote_description` de production.

**Retirer quand** le SFU cesse d'émettre des fmtp Opus hétérogènes ou quand
libwebrtc/LiveKit normalise côté serveur.

## Normalisation SDP vidéo (`x-google-start-bitrate`)

Fichiers : `src/native/video_sdp.rs` (nouveau),
`src/native/session_description.rs` (`parse`), `src/native/mod.rs`.

Même classe de collision, côté vidéo : un payload porte
`x-google-start-bitrate=1000` dans une section et rien dans une autre, et
LiveKit complète les fmtp existants en détectant l'absence par payload dans
tout le SDP. Le normaliseur complète le paramètre manquant uniquement pour un
codec, un payload et un groupe BUNDLE identiques, quand les autres paramètres
concordent et qu'une valeur positive unique existe. Profils différents, hints
contradictoires, transports indépendants et sections rejetées restent
inchangés. Six tests purs.

**Retirer quand** LiveKit normalise le SDP vidéo avant validation.

## `parse_stats` sans `unwrap()` + réparation de la virgule décimale

Fichiers : `src/native/mod.rs` (`parse_stats`,
`virgules_decimales_en_points`), `src/lib.rs` (export pour les tests Sion),
`src/native/peer_connection.rs`, `src/native/rtp_receiver.rs`,
`src/native/rtp_sender.rs`.

L'amont 0.4.2 fait toujours `serde_json::from_str(&stats).unwrap()` **dans un
rappel C++** : un JSON refusé (« key must be a string », 23/09) ou écrit avec
la virgule décimale de la locale (`fr_FR`, `"priority":9,114…`, 02/10)
abattait le processus en plein appel. `parse_stats` rend une `RtcError`
journalisée avec un extrait du JSON, et répare les virgules décimales des
valeurs numériques d'un objet avant de réessayer.

**Retirer quand** l'amont cesse d'`unwrap()` et sérialise ses nombres en
locale C.

## Vérification après une montée du SDK

- Comparer chaque fichier ci-dessus avec la nouvelle version publiée ; un
  patch couvert par l'amont doit être supprimé, pas fusionné.
- Lancer `rustc --edition 2021 --test vendor/libwebrtc/src/native/opus_sdp.rs`
  et les tests `voice_engine::opus_sdp_tests` / `tests/opus_bundle` côté
  `src-tauri` si Tauri est encore testé.
- Vérifier que `glib` reste en 0.21 : le patch `desktop_capturer.rs` utilise
  `MainContext::with_thread_default`, dont la signature a changé en 0.22.
