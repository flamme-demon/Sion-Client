# Sion `libwebrtc` patches — base 0.5.0

Copie du crate publié **`libwebrtc` 0.5.0** (LiveKit 0.13.0), vendorisée pour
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


---

# Notes de l'ancienne copie Tauri/Android

Android et Tauri utilisaient leur propre copie (webrtc-sys 0.3.49, libwebrtc 0.3.52).
Ils partagent maintenant celle de GPUI ; ces notes en gardent l'historique.

## Sion `libwebrtc` extension

Based on the published `libwebrtc` **0.3.52** crate used by LiveKit 0.9.3
(rebased from 0.3.46 on 02/10, patches unchanged).
The original sources and notices are retained.

Sion adds `RtcAudioTrack::set_volume`, a safe forwarding method to the local
playback gain exposed by the vendored `webrtc-sys` bridge. It is used for the
volume slider of received screen-share audio. The accepted application range
is 0 to 1; WebRTC itself supports 0 to 10.

On an SDK update, remove this patch if upstream exposes the same operation. If
it remains necessary, verify the native and outer `RtcAudioTrack` wrappers and
run the native voice tests.

### Capture d'écran Wayland : contexte GLib privé

`src/native/desktop_capturer.rs` (`start`) : sous Wayland, la feature
`glib-main-loop` créait un `MainLoop` sur le **contexte GLib global**. Avec une
UI GTK/Tauri (WRY), ce contexte appartient à GTK : les réponses D-Bus du
portail ScreenCast (OpenPipeWireRemote) ne sont jamais dispatchées. Le
sélecteur d'écran s'affiche et la sélection aboutit, mais aucune frame
PipeWire n'arrive (erreurs temporaires en boucle, partage vide).

Le patch crée un `MainContext` privé, le pousse en thread-default le temps de
`Start` (c'est ce contexte que GDBus capture pour le proxy du portail), puis
l'itère sur son propre thread. Indépendant de GTK.

**Limite prouvée le 14/11 (GPUI, sans GTK)** : ce contexte privé ne couvre que
la première moitié de la séquence. Les abonnements et appels suivants
(`Response` de `SelectSources`, `Start`, `OpenPipeWireRemote`) sont posés
depuis un rappel de signal, dispatché par une source idle : aucun
thread-default n'est actif, donc GDBus les attache au contexte **global par
défaut**. Tauri fonctionne parce que GTK itère ce contexte ; GPUI ne l'itérait
pas, d'où un arrêt après `Requesting sources from the screen cast session` et
zéro image. Correctif côté application :
`sion-gpui/src/portal_glib.rs` démarre une `GMainLoop` sur le contexte par
défaut au premier partage. `SION_CAPTURE_NO_GLIB_LOOP=1` coupe la boucle privée
pour reproduire l'ancien comportement et comparer où la séquence s'arrête.

### SDP distant : normalisation des paramètres stéréo Opus (collision BUNDLE)

`src/native/peer_connection.rs` (`set_remote_description`) : le SFU LiveKit
annonce parfois `sprop-stereo=1` **ou `stereo=1`** sur une seule des m-lines
opus, alors que les autres ne l'ont pas, tout en réutilisant le même
payload type (111 dans les logs du 10/10). libwebrtc valide le BUNDLE et rejette la
description avec `A BUNDLE group contains a codec collision ...` /
`INVALID_PARAMETER` — observé à la connexion et à chaque renégociation
(début/arrêt de partage).

`src/native/opus_sdp.rs` aligne `stereo` et `sprop-stereo` uniquement entre
sections audio du **même groupe BUNDLE**, avec le **même payload** Opus/48000/2.
Un `1` explicite est conservé pour préserver la négociation stéréo. Un `0`
explicite et une absence sont aussi rendus identiques quand ils coexistent.
Un fmtp absent est créé si nécessaire. Les autres paramètres, codecs et
transports restent inchangés ; une description déjà cohérente est conservée.
Les sections rejetées sont ignorées, sauf les sections `bundle-only` à port
zéro qui continuent de proposer du média. Les valeurs invalides ne sont pas
réparées par ce correctif.

La description corrigée est re-parsée via `SessionDescription::parse` avant
`set_remote_description`. Un échec conserve la description originale. Le
journal indique la normalisation sans exposer le SDP, les candidats ICE ou
les identifiants de session.

Références : [RFC 8843 §9.1.1](https://www.rfc-editor.org/rfc/rfc8843.html#section-9.1.1)
pour l'identité des configurations partageant un payload ;
[RFC 7587 §6](https://www.rfc-editor.org/rfc/rfc7587.html#section-6) pour les
paramètres et la capacité des décodeurs à recevoir mono et stéréo.

Les huit tests reproduisent la collision observée, vérifient les deux
paramètres, les fmtp absents, les groupes et payloads indépendants, les
autres codecs, l'idempotence et les fins de ligne. Le module est inclus dans
les tests de `voice_engine` pour couvrir aussi le fork, hors du workspace.
Depuis `src-tauri` :

```sh
cargo test --lib voice_engine::opus_sdp_tests
cargo test --test opus_bundle
```

Le test d'intégration `tests/opus_bundle.rs` crée une vraie offre WebRTC,
reproduit les trois variantes de paramètres hétérogènes, passe par le
`set_remote_description` de production, puis génère et applique la réponse.
Il vérifie les paramètres effectivement appliqués. Sans piste micro ni
serveur ICE, avec la politique relay-only, il ne rejoint aucun appel réel.

Vérification rapide de ce même module sans relier tout le client (depuis la
racine du dépôt) :

```sh
rustc --edition 2021 --test src-tauri/vendor/libwebrtc/src/native/opus_sdp.rs -o /tmp/sion-opus-sdp-tests
/tmp/sion-opus-sdp-tests
```

À retirer si le SFU cesse d'émettre des fmtp opus hétérogènes, ou si
libwebrtc/LiveKit normalise côté serveur.

### Statistiques : plus de panique sur un JSON refusé

`src/native/{rtp_receiver,rtp_sender,peer_connection}.rs` (`get_stats`) : le
code d'origine décodait le JSON des statistiques par
`serde_json::from_str(&stats).unwrap()`, **dans le rappel C++**. Le 23/09, un
`RemoteVideoTrack::get_stats()` a reçu un JSON que serde refuse (« key must be
a string ») : panique, abandon du processus, Sion fermé en plein appel.

Le patch passe par `native::parse_stats` (exposé dans `lib.rs` pour être testé
depuis Sion — ce crate, hors de l'espace de travail, ne lance pas ses propres
tests) : un JSON illisible devient une `RtcError` dont le message et le
journal portent l'erreur et une centaine d'octets autour de l'endroit fautif.
Test : `voice_engine::tests::des_statistiques_illisibles_ne_font_plus_planter`.

**Cause trouvée le 02/10** : libwebrtc écrit ses nombres décimaux avec
printf, dans la locale du processus. Sous fr_FR :
`"priority":9,114756780671369e+18` — virgule décimale, JSON invalide.
Remettre `LC_NUMERIC` en « C » ne tient pas (rdev refait
`setlocale(LC_ALL, "")` en démarrant). `parse_stats` répare donc le JSON
quand il ne se lit pas (`virgules_decimales_en_points` : dans un objet,
une virgule suivie d'un chiffre juste après une valeur numérique est
décimale ; tableaux et chaînes intacts), puis le relit. Test :
`voice_engine::tests::des_statistiques_a_virgule_decimale_se_lisent`.

À une mise à jour du SDK : retirer si l'amont ne fait plus `unwrap()`.

- **`restart_platform_adm()`** (0002) — `src/peer_connection_factory.rs`, `src/native/peer_connection_factory.rs`.
  Relaie la reconstruction de l'ADM ajoutée à webrtc-sys 0005.
  **Retirer avec** webrtc-sys 0005.
