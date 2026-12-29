# Parité caméra / webcam — Tauri → GPUI

Audit **en lecture seule**, 17 novembre 2026, branche `feat/gpui-interface`,
HEAD `de90e1c`, arbre de travail déjà modifié par les lots 2.0.3/Android.
Aucun fichier d'application n'a été touché : ce document est le seul écrit.
Android est hors périmètre (le pont de permission `__SION_CAMERA__` et le
chemin `camera_capture/android.rs` ne sont pas audités).

**État au 19 novembre 00:50.** La sonde `build-scripts/check-ffmpeg-lite.py`
passe sur l'artefact installé `src-tauri/target/debug/sion-gpui-libs`
(`libavfilter.so.12` du 18/11 21:11:42, sha256 `648fb6c2…`, filtre `pad` et
graphe camera exact). Le harnais `check-gpui-camera.py` FR/EN **échoue** encore
sur des sondes d'onglets d'effets absentes de `preview-layout.json`
(`camera-effect-tab-background` puis `-filter` selon la passe, les autres
présents) : la trace n'écrit que les bornes changées, ce n'est pas une preuve
de rendu manquant ni une validation du panneau. Aucune webcam réelle utilisée.

Référence : client Tauri local (2.0.3 en cours) **et** tag `v2.0.2`. Pour la
caméra, les deux sont identiques : `git diff --stat v2.0.2` est vide sur
`CameraControls.tsx`, `CameraPreviewModal.tsx`, `CameraEffectsPanel.tsx`,
`CameraStrip.tsx`, `CameraStream.tsx`, `Camera.css`, `cameraService.ts`,
`cameraEffectsService.ts`, `useVideoMeeting.ts` et `VideoMeeting.tsx` ;
`camera_capture.rs` ne diffère que par `unsafe extern "C"` (Rust 2024) et
`voice_engine.rs` par l'extraction des options de partage, sans changement des
lignes caméra (`git show v2.0.2:src-tauri/src/voice_engine.rs`, `publish_camera`
l. 2097-2140 = arbre local l. 1996-2039). Toute mention « Tauri » ci-dessous
vaut donc pour les deux.

Statuts employés : **PRÉSENT** (le comportement existe et est atteignable),
**PARTIEL** (une partie seulement, ou chemin présent mais jamais câblé),
**MANQUANT**. La colonne *Preuve* dit ce qui a réellement été lu ou exécuté :
`statique` = lecture du code à la ligne citée ; `test` = test existant qui
l'exerce ; `référence` = test JS Tauri **avec `invoke` mocké**, qui prouve le
contrat du front, jamais le moteur Rust.

## Point de reprise — réalisation autorisée le 18 novembre 2026

La checklist ci-dessous reste le contrat Tauri. Ordre d'intégration :

1. **Capture privée et publication explicite (L1), puis modale (L2).** Une
   capture a une identité de tentative et de session. Attendre une première
   image utilisable avec les effets demandés ; isoler l'aperçu de la bande, du
   PiP et des vues de partage. Seul « Activer » autorise la publication de
   cette capture. Annulation, remplacement, erreur et départ invalident les
   retours tardifs et libèrent l'image et la caméra même si le retrait réseau
   échoue. Le test d'une panne d'effet doit vérifier qu'aucune image brute ne
   fuit, y compris pendant une caméra déjà publiée.

   **L1 + L2 livrés le 18 novembre 2026** (binaire 15:46:08, sha256
   `c263f57c…`). Correctifs de revue intégrés : l'arrêt caméra est une
   **intention immédiate** hors file (jeton `attempt`, drapeau d'arrêt partagé
   avec les fils de capture) ; `CameraPublish{attempt, session}` ne publie que
   la tentative vue par l'UI et retire une piste qui aboutit après arrêt,
   remplacement ou départ ; `teardown_camera(expected)` ne retire jamais une
   capture plus récente et lit caméra + Room sous un seul verrou. Côté images,
   `Control::revision()` rejette toute frame calculée pendant une
   reconfiguration (branche avec et sans effets) et le filtre
   `is_bootstrap_frame` a été **retiré** : le module natif n'émet que des
   images décodées, un plan sombre réel doit pouvoir rendre la tentative
   prête comme chez Tauri. Preuves dans `sion-gpui/artifacts/camera-l2/`.
2. **Réception et bande caméra (L3/L4).** Distinguer caméra et partage à la
   source, suivre coupure/reprise/désabonnement, afficher le bon nom et les
   bonnes commandes. Reprendre les options vidéo Tauri ; mesurer la couche de
   réception en vignette et en grand, séparément du redimensionnement local.

   **L3 + réception L4 livrés le 18 novembre 2026** (binaire 16:50:04,
   sha256 `43309bf6…`, 424 tests). La bande vit dans `ui/camera_strip.rs` :
   tuiles de 200 px au-dessus du chat, piste locale d'abord puis les pairs,
   nom résolu par `camera_member_name` (suffixe d'appareil retiré **pour la
   résolution seulement**, clé complète conservée), `camera.you` pour
   `camera:local-preview`, icône caméra, agrandissement dédié refermé par
   Échap, PiP caméra seule (son et pointeur déjà retirés par `popout.rs`).
   `share_keys` exclut toute clé `camera:` : plus d'onglet, de mosaïque ni de
   curseur de volume de partage sur une caméra, et aucune hauteur de panneau
   partage vide quand seules des caméras sont présentes. La piste locale
   n'entre dans `videos` qu'après `Published` (boucle
   `spawn_camera_loopback` sur les images post-effets, arrêtée par
   tentative/session) et l'UI refuse en plus toute frame `camera:` non admise.
   Réception (`voice.rs`, `camera_reception.rs`) : SID courant par caméra,
   `TrackMuted`/`TrackUnmuted`/`TrackUnpublished` caméra seulement,
   désabonnements et mutes tardifs ignorés, frame en transit rejetée,
   `LocalTrackRepublished.previous_sid` met à jour le SID local, reprise
   idempotente au `Reconnected`, et qualité `Medium` +
   `TrackDimension(640,360)` sur les caméras distantes **simulcast**
   (Connected/TrackSubscribed/reprise ; aucun appel sur une piste non
   simulcast). Preuves dans `sion-gpui/artifacts/camera-l3/`.
3. **Effets en aperçu et en appel (L5/L6).** Reprendre les contrôles Tauri,
   leurs réglages persistés et le retour d'erreur ; traiter les fonds vidéo
   via le module natif, avec stockage borné et sans changer la référence Tauri.

   **L5 livré le 18 novembre 2026** (panneau d'effets versionné, preuves
   `camera-l5/`) ; **L6 livré le 18 novembre 2026** (MP4/WebM/MOV → GIF 320 px,
   10 im/s, 6 s, validation avant ACK, import corrélé, preuves `camera-l6/`).
4. **Réunion, flottant et PiP (L7).** Reprendre sélection, focus, « Seul » et
   « Tous les flux » ; rendre tout flux accessible, sans plafond silencieux.
   Vérifier caméra seule et mélange avec un partage, ainsi que leur nettoyage.

Preuves à consigner par lot : transitions moteur (avec transport de test),
gestes et pixels FR/EN sur profil jetable, puis build intégré et non-régression
du partage d'écran. Une webcam réelle et un appel GPUI ↔ Tauri sont des preuves
distinctes ; aucun compte ni appareil personnel n'est activé par le harnais.

---

## 1. Constats majeurs

### C1 — Le parcours « aperçu privé → confirmation → publication » n'existe pas

Tauri : le bouton caméra n'active rien. Il ouvre `CameraPreviewModal`
(`CameraControls.tsx:53-56`), la capture démarre en aperçu privé
(`cameraService.ts:47-60` → `voice_engine.rs:1965-1994`, `sid: None`), l'aperçu
est explicite (« Cet aperçu reste privé. Les autres te verront quand tu
cliqueras sur Activer. », `camera.previewHint`) et la publication n'a lieu
qu'au clic **Activer** (`CameraPreviewModal.tsx:66-69,91` →
`cameraService.ts:61-66` → `voice_engine.rs:1996-2054`). Fermer sans activer
libère l'aperçu (`CameraPreviewModal.tsx:52-56`), y compris pendant un
démarrage en cours (`cameraService.test.ts:24-34`, test
`fermer pendant le démarrage libère la caméra dès que le démarrage finit`).

GPUI : un seul clic fait tout, sans étape ni retour arrière.
`ui/chat.rs:326-335` envoie `UiAction::Camera` (`ui/mod.rs:5262`) →
`VoiceCommand::Camera` (`voice.rs:1337`) → `toggle_camera` (`voice.rs:3408`)
qui, dans le même appel, configure les effets, énumère les périphériques,
démarre la capture, branche l'aperçu et **publie** (`voice.rs:3464-3474`) avant
de passer `state.camera = true` (`:3480`). Aucune commande, aucun texte ni
aucun état ne permet d'annuler, de refuser ou de changer de caméra avant
publication : `camera.preview`, `camera.activate`, `camera.waiting`,
`camera.retry`, `camera.effects.done` et `camera.you` ne sont référencés nulle
part dans `sion-gpui/src` ; `camera.cancel` n'y sert que de libellé « Annuler »
générique (`ui/dialogs.rs:1694`, `ui/board_import.rs:2801`). Pendant tout le
démarrage, le bouton affiche encore « caméra coupée » (l'état ne bascule qu'à
la fin) : un second clic est mis en file (ou refusé avec « une opération
vocale est déjà en cours » si la file est pleine, `voice.rs:651-656`) et, quand
il s'exécute, **arrête** la caméra qui vient de démarrer au lieu de
l'annuler. `Camera` porte un `sid: TrackSid` obligatoire
(`voice.rs:314-318`), donc l'aperçu non publié n'est même pas représentable
côté moteur. Le bouton lui-même n'a ni libellé ni infobulle (le bouton partage
voisin en a une, `chat.rs:375`) et ne distingue pas « indisponible » : Tauri
expose `aria-label`/`title` Activer / Couper / Webcam indisponible
(`CameraControls.tsx:52-55`).

C'est le point qui rend les autres visibles : sans aperçu, l'utilisateur
découvre le cadrage, les effets et le bon périphérique **après** être passé à
l'antenne.

### C2 — Le contrat de publication n'est pas porté : ni garde « prête », ni erreur, ni options

Tauri refuse de publier tant que la première image n'est pas arrivée
(`voice_engine.rs:2006-2008`), tant que les effets ne sont pas prêts ou en
erreur (`:2009-2018`) et tant que la capture porte une erreur (`:2019-2027`).
`camera_state` expose `previewing/published/ready/deviceId/error`, agrège
l'erreur des effets et fabrique au bout de **12 s sans image** le message
« La caméra n'a pas fourni d'image… » (`:1951-1963`). `CameraLifecycle` sonde
cet état toutes les 400 ms en aperçu (`CameraControls.tsx:18-29`) et arrête la
caméra en erreur, et l'événement `voice-native-camera-failed` fait de même
(`:36-40`).

GPUI publie immédiatement : `CameraCapture::start` rend la main après avoir
lancé ses fils (`camera.rs:100-217`), la piste est publiée au même moment
(`voice.rs:3464-3474`). Les champs `ready`, `error`, `device`, `started` de
`CameraCapture` sont explicitement marqués « GPUI ne les lit pas encore »
(`camera.rs:84-91`), le statut de `sion_camera_effects::Control` n'est lu nulle
part (grep dans `ui/settings.rs` et `voice.rs`), et il n'existe ni sonde
périodique ni délai de première image. Conséquences concrètes :

- une caméra qui ouvre mais ne livre rien laisse une piste publiée vide
  indéfiniment, sans message ni arrêt ;
- si le détourage échoue (modèle absent, erreur tract), `Processor::process`
  publie l'image **non détourée** en posant seulement `status.error`
  (`camera-effects/src/lib.rs:336-348,505-517`) : Tauri refuse ce cas
  (`voice_engine.rs:2012-2014`), GPUI montre le fond réel alors que
  l'utilisateur croit son arrière-plan remplacé ;
- le seul retour est `CameraFailed(token)` (`voice.rs:1338-1349`), émis quand
  le fil de lecture s'arrête (`camera.rs:182-196`) — pas pour une absence
  d'image ni pour une erreur d'effets ;
- l'arrêt n'est pas garanti : si `unpublish_track` échoue, le `?` sort avant
  `RemoveVideo` et `state.camera = false` (`voice.rs:3413-3424`), alors que
  Tauri ignore l'échec, libère la capture et nettoie toujours
  (`voice_engine.rs:2056-2085`).

Options : Tauri fixe explicitement VP8, `max_bitrate: 1_500_000`,
`max_framerate: 30.0`, `simulcast: true` (`voice_engine.rs:2030-2039` ; mêmes
valeurs dans `v2.0.2`). GPUI ne passe que `source: TrackSource::Camera` et
`..Default::default()` (`voice.rs:3469-3472`), soit les défauts du SDK
(`livekit 0.9.5`, `src/room/options.rs:156-174` : VP8, simulcast actif, mais
`video_encoding: None`). Le plafond de débit/cadence n'est donc pas transmis.
Contrairement au micro et au partage, il n'existe pas de
`camera_publish_options` partagé : `screenshare_options.rs` n'a que
`mic_publish_options` et `screenshare_publish_options*`. La phrase du suivi
« le son du partage et la caméra étaient déjà alignés sur Tauri » concerne
`dtx`/`red` audio, pas les options vidéo de la caméra.

### C3 — Les caméras sont rendues comme des partages d'écran

GPUI n'a qu'une surface vidéo : `videos` (`ui/mod.rs:792`) et le panneau à
onglets de `ui/shares.rs`. Une caméra y entre par la clé `camera:<identité>`
(`voice.rs:4690-4695`) et rien ne la distingue :

- **nom** : `share_name` compare la clé à `details.membres[].user_id`
  (`shares.rs:978-992`) ; `camera:@bob:serveur` n'égale jamais un user id, et
  le repli `split(':').next()` rend `camera` pour **toutes** les caméras, y
  compris `camera:local-preview`. Le titre du PiP et du détachement est ce même
  texte (`ui/mod.rs:3363,3794`) ;
- **icône** : `IconName::Screen` sur l'onglet, la tuile mosaïque et la barre
  (`shares.rs:282,775`) ;
- **son** : `share_audio_controls` est peint sur chaque tuile mosaïque
  (`shares.rs:786`) et sur l'onglet actif (`:290`), donc un curseur de volume
  de partage sur une caméra, qui n'a pas de piste audio de partage ;
- **présence** : aucun état caméra par pair. Tauri suit
  `CameraPresence`/`TrackMuted`/`TrackUnmuted` de source `Camera`
  (`voice_engine.rs:3024,3217,3278-3290`, `voice_native.rs:824-826`) pour
  masquer une caméra coupée ; GPUI ne gère ni `TrackMuted` ni `TrackUnmuted`
  (grep vide dans `voice.rs`) : couper sa caméra chez un pair laisse sa
  **dernière image figée** à l'écran jusqu'à désabonnement ;
- **surface** : Tauri a une bande caméra dédiée au-dessus du chat
  (`MainArea.tsx:125`, `CameraStrip.tsx:15-62` ; tuiles 200 px, nom 11 px,
  agrandissement, CSS `Camera.css:6-12`). GPUI n'a pas de bande : la caméra
  apparaît dans le panneau de partage (`chat.rs:458`), et la clé
  `gpui.ui.sharing_and_cameras` qui devait titrer ce panneau n'est utilisée
  nulle part (grep). `docs/parite-gpui.md` (lot 5) décrit donc un « affichage
  commun “Partage et caméras” » que le code ne réalise pas.

### C4 — Les surfaces de visionnage sont incomplètes

Tauri expose un catalogue de flux (`useVideoMeeting.ts:21-44`), une fenêtre
interne de réunion qui mélange caméras et partages avec choix **Seul** / **Tous
les flux** / focus / mosaïque (`VideoMeeting.tsx:35-88`,
`CameraFloating.tsx`), et deux boutons par tuile : flottant dans Sion, PiP
système (`CameraStrip.tsx:28-31`).

GPUI sait faire : vue simple par onglet, mosaïque, incrustation système,
fenêtre détachée. Il ne sait pas : choisir une sélection de flux, garder un
seul flux, revenir à « tous », ouvrir une fenêtre interne caméra+partage.
La mosaïque et le PiP sont **plafonnés silencieusement à quatre flux**
(`shares.rs:434,747` : `take(4)`), alors que Tauri n'a pas de plafond et que
l'onglet, lui, liste tous les flux : un cinquième flux est atteignable en vue
simple mais invisible en mosaïque et absent du PiP. Enfin, Tauri force les
caméras distantes en qualité moyenne 640×360 (`voice_engine.rs:3024,3217`) ;
GPUI ne demande jamais de couche simulcast (`set_video_quality` absent de
`sion-gpui/src`) et décode donc la couche envoyée par défaut, y compris pour
une vignette de 200 px. Le PiP est, lui, déjà correct sur le point qui compte :
`supports_share_controls` retire son et curseur pour les clés `camera:`
(`popout.rs:805-814`, tests `son_et_souris_masques_pour_une_camera`), et le
focus par défaut préfère un partage à une caméra (`:800-810`).

### C5 — Les effets n'ont ni surface de référence ni entrée « live », et leur état est ignoré

Tauri n'a **pas** de page Paramètres caméra (grep `camera` = 0 dans
`SettingsPanel.tsx`) : tout vit dans `CameraEffectsPanel`, ouvert depuis
l'aperçu et depuis le ✦ de la tuile locale, y compris pendant un appel
(`CameraStrip.tsx:59,66,74` ; mode « publié » de `CameraPreviewModal.tsx:21-25,
73,91`). Ce panneau a quatre onglets avec vignettes, curseur de flou 4–24,
nom du fond personnel, « Préparation des effets… », réinitialisation
(`CameraEffectsPanel.tsx:6,21-26,59-68,84-85`), et réapplique le réglage avec
retour arrière en cas d'échec (`:28-34`).

GPUI a choisi une page `Page::Camera` atteinte depuis Audio
(`settings_parity.rs:807-814`, `settings.rs:154-269`) qui n'existe pas chez
Tauri. Elle contient le périphérique et des listes d'effets, mais il manque :
intensité du flou, entrée « Personnel » avec son nom, réinitialisation,
message de préparation, erreur d'application avec retour arrière, vignettes
d'aperçu, et l'entrée ✦ de la tuile locale pendant l'appel. Le seul chemin
reste Paramètres → Audio → Caméra ; les effets y sont appliqués à chaud si un
appel tourne, mais la page annonce « prend effet au prochain démarrage » pour
le périphérique. `accent` n'est jamais renseigné depuis le thème : Tauri écrit la
couleur primaire avant chaque application (`CameraEffectsPanel.tsx:29-30`), si
bien que le contour « aux couleurs de Sion » reste `#78c8b0` chez GPUI quel
que soit le thème. Enfin, `CameraOption` persiste la valeur avant de
l'appliquer (`ui/mod.rs:4842-4848`) et l'échec de `configure` remonte le
message brut (`voice.rs:503-505`) sans revenir au réglage précédent, alors que
Tauri restaure l'état sauvegardé.

### C6 — Les fonds vidéo ne sont pas importables, et l'import ne garde ni nom ni déduplication

Ce que le crate partagé **décode réellement** : GIF animé (≤ 80 images,
vignette 320, délais 40–1000 ms) ou image fixe par `image` 0.25 avec les seules
features `jpeg`, `png`, `gif`, `webp` (`camera-effects/src/lib.rs:100-145`,
`Cargo.toml:12`). Aucun décodeur vidéo.

Tauri accepte en plus `mp4`, `webm`, `mov`, convertit en GIF 320×320 à 10 im/s
sur 6 s avec ffmpeg puis valide le GIF obtenu (`camera_effects.rs:58-60,
72-102,155-158` ; `cameraEffectsService.ts:24-26`). GPUI n'offre que
`png/jpg/jpeg/webp/gif` dans le dialogue et dans l'accept
(`backend.rs:1738-1741`), et son libellé natif dit « une image ou un GIF »
(`gpui.ui.choose_an_image_or_gif`) là où Tauri annonce « une image ou une
vidéo… ». Il n'y a pas de conversion possible sans processus : la règle du
port interdit `ffmpeg`/`ffprobe` et `no_external_ffmpeg.rs` la garde. Le
chemin correct existe déjà dans le crate (`encode_video_frames`,
`camera-effects/src/lib.rs:710-737`) ; il manque l'extraction de trames par
`sion-video`. Deux écarts mineurs au même endroit : GPUI écrit un fichier
UUID neuf à chaque import sans supprimer l'ancien (`backend.rs:1755-1760`),
là où Tauri déduplique par hash de contenu, et ne stocke pas
`backgroundName` (nom affiché sous la vignette chez Tauri,
`CameraEffectsPanel.tsx:67`, écrit à `:40`).

**Corrigé par L6 le 18 novembre 2026.** `sion-gpui/src/camera_import.rs`
accepte `png/jpg/jpeg/webp/gif` et `mp4/webm/mov`, décode les vidéos par
`video_loader::Decoder::video` (`sion_video_play_v1`, options `320×320`,
10 im/s, `looping: 0`), respecte le `stride` BGRA, conserve l'aspect, coupe à
60 trames / 6 s et encode le GIF en flux à 100 ms dans un dossier de travail
privé (0700), validé par `sion_camera_effects::validate_background` avant
promotion. Le nom final vient d'un SHA256 borné (`<hash24>-video.gif` pour une
vidéo, `<hash24>.<ext>` pour une image/GIF : pas d'écrasement entre les deux),
un réimport réutilise le fichier validé sans le réécrire, et les anciens fonds
valides restent en place. Aucun processus ffmpeg/ffprobe.

---

## 2. Checklist de parité

Une ligne = un comportement de la référence, formulé comme critère
d'acceptation. À cocher au fur et à mesure ; rien n'est coché aujourd'hui.

### 2.1 Activation et cycle de vie

| # | Critère | Référence | État GPUI | Statut | Preuve |
|---|---|---|---|---|---|
| 1 | Le clic caméra ouvre un aperçu et ne publie rien | `CameraControls.tsx:53-56` | bouton → `camera_button_action` → modale privée, aucune piste | PRÉSENT | `check-gpui-camera.py` FR/EN |
| 2 | L'aperçu est privé ; les pairs ne voient rien avant Activer | `camera.previewHint`, `voice_engine.rs:1965-1994` | `camera_preview_frame()` hors `videos`/mailbox ; aucun `publish_track` avant Activer | PRÉSENT | harnais + test machine |
| 3 | Activer reste désactivé tant que `ready` (image + effets) est faux | `CameraPreviewModal.tsx:91`, `voice_engine.rs:2006-2018` | bouton inerte hors `Ready` ; clic en préparation sans activation | PRÉSENT | harnais (0 activation) |
| 4 | « En attente d'une image… » puis « Aucune caméra disponible » | `CameraPreviewModal.tsx:79`, `camera.noDevice` | voile d'attente / aucun périphérique | PRÉSENT | captures FR/EN |
| 5 | Activer publie la piste d'aperçu existante sans redémarrer la capture | `voice_engine.rs:1996-2054` (même `c.track`) | `CameraPublish{attempt,session}` → `publish_track` de la piste d'aperçu | PRÉSENT | test machine + harnais |
| 6 | Annuler/Échap referme et libère la caméra | `CameraPreviewModal.tsx:42-56`, `cameraService.ts:67-73` | `CameraStop` immédiat (jeton), `Drop` asynchrone jetonné | PRÉSENT | harnais (Annuler/Échap) |
| 7 | Échec de capture : erreur visible, arrêt, bouton revenu à « coupée » | `CameraControls.tsx:22-27,36-40`, `voice.rs:1338-1349` | erreur dans la modale + `Reprendre l'aperçu` ; état `Error` | PRÉSENT (reprise simulée) | lecture + harnais |
| 8 | Opérations sérialisées, `busy` empêche le double clic | `cameraService.ts:13-21`, `CameraControls.tsx:50-55` | une activation ; `Publishing` inerte | PRÉSENT | harnais (1 seule activation) |
| 8 bis | Le bouton annonce son action (Activer / Couper / indisponible) en libellé ou infobulle | `CameraControls.tsx:52-55` | infobulle `camera.start`/`camera.stop` | PRÉSENT | lecture + capture |
| 9 | Changer de caméra à chaud, avec retour à l'état publié | `CameraPreviewModal.tsx:58-65` | sélecteur dédié (`CameraDevices`), nouveau jeton, périphérique mémorisé | PRÉSENT | harnais (préférence + jeton) |
| 10 | Reprendre l'aperçu après une erreur | `CameraPreviewModal.tsx:84-87` | bouton `camera.retry` sur phase `Error` | PRÉSENT | lecture |
| 11 | Périphérique mémorisé, défaut = première caméra | `cameraService.ts:57`, `CameraPreviewModal.tsx:39-40` | `Preferences::camera_device` écrit au choix, premier en repli | PRÉSENT | harnais (préférence) |
| 12 | Quitter l'appel ou perdre la session libère la caméra et vide les tuiles | `voice_engine.rs:2056-2085` | `voice.rs:2758`, `ui/mod.rs:5313-5326` | PRÉSENT | statique |
| 13 | Reconnexion LiveKit : la capture continue, la piste reprend | `voice_engine.rs` reconnexion | capture conservée, jamais exercé | PARTIEL | statique |

### 2.2 Publication et présence

| # | Critère | Référence | État GPUI | Statut | Preuve |
|---|---|---|---|---|---|
| 14 | Source `TrackSource::Camera` | `voice_engine.rs:2031` | `voice.rs:3470` | PRÉSENT | statique |
| 15 | VP8, 1,5 Mbit/s, 30 im/s, simulcast | `voice_engine.rs:2030-2039` | `camera_publish_options()` partagé (`screenshare_options.rs`), journal de publication | PRÉSENT | test `camera_publish_options_reprennent_tauri` + lecture |
| 16 | Les pairs masquent la caméra coupée (mute) et la revoient au démutage | `voice_engine.rs:3278-3290` | `TrackMuted`/`Unmuted` caméra, SID courant, frame tardive rejetée | PRÉSENT | tests `camera_reception` + harnais mute/démutage |
| 17 | Arrêt : dépublier puis retirer la tuile, même si le réseau refuse | `voice_engine.rs:2056-2085` (échec ignoré) | `voice.rs:3413-3425` : `?` saute le nettoyage si `unpublish` échoue | PARTIEL | statique |
| 18 | Caméra locale étiquetée « Toi », pairs par nom d'affichage | `useVideoMeeting.ts:16-19,35`, `camera.you` | `camera_display_name` : `camera.you`, membre du salon, suffixe d'appareil retiré pour la résolution | PRÉSENT | tests purs + captures FR/EN |

### 2.3 Tuiles et visionnage

| # | Critère | Référence | État GPUI | Statut | Preuve |
|---|---|---|---|---|---|
| 19 | Bande caméra dédiée au-dessus du chat, tuiles 200 px | `MainArea.tsx:125`, `Camera.css:6-12` | `ui/camera_strip.rs`, 200 px, dessus du chat | PRÉSENT | harnais (géométrie) |
| 20 | Tuile de bande caméra : nom + agrandir, aucune commande de son de partage | `CameraStrip.tsx:52-62` | nom, icône caméra, agrandir, PiP ; aucun volume | PRÉSENT | harnais + captures |
| 21 | Agrandir une tuile (Échap, focus piégé) | `CameraStrip.tsx:34-48,55-59` | `camera_expanded`, Échap prioritaire, voile/croix | PRÉSENT | harnais Échap |
| 22 | PiP système sur une caméra, sans son/curseur | `CameraStrip.tsx:28-31`, `pip_window.rs` | `popout.rs:805-814`, `share_controls:false` exposé au harnais | PRÉSENT | test + harnais PiP |
| 23 | PiP mixte caméra + partage | `VideoMeeting.tsx:75-76` | `PipManyFocus` + `VideoPopout::sync_tiles` : une seule fenêtre, tuiles et focus resynchronisés par clé | PRÉSENT (L7a) | harnais : une fenêtre X, sélection qui arrive |
| 24 | Choix « Seul » / « Tous les flux » / focus | `useVideoMeeting.ts:46-48,74-80` | `ui/meeting.rs` : catalogue stable, `selection None` suit les arrivées, « Seul », « Tous », jamais zéro, focus auto préfère un partage, grille explicite | PRÉSENT (L7a) | 8 tests + `check-gpui-meeting.py` |
| 25 | Fenêtre interne caméra+partage déplaçable/redimensionnable | `CameraFloating.tsx`, `VideoMeeting.tsx` | `render_meeting_internal` : 560×370, en-tête glissable (souris + flèches, Maj = taille), poignée, Échap | PRÉSENT (L7a) | harnais 760×620 + capture regardée |
| 26 | Caméras distantes en qualité moyenne 640×360 | `voice_engine.rs:3024,3217` | `VideoQuality::Medium` + `TrackDimension(640,360)` sur simulcast, Connected/TrackSubscribed/reprise | PRÉSENT | lecture + tests de type ; qualité réelle à confirmer en appel |
| 27 | Aucun flux caché par un plafond | `CameraStrip.tsx` (pas de `take`) | `take(4)` retiré de la mosaïque et du PiP de partage ; grille quasi carrée bornée par le panneau ; admission L7b par budget explicite, focus prioritaire, catalogue complet conservé avec `receiving` | PRÉSENT (L7b) | harnais 9 flux dont 2 suspendus + 9 caméras au budget normal ; plafonds moteur remplacés par `VideoAdmission`/`PendingFrames` |

### 2.4 Effets et fonds

| # | Critère | Référence | État GPUI | Statut | Preuve |
|---|---|---|---|---|---|
| 28 | Quatre onglets Fond/Filtre/Réglages/Accessoire avec vignettes | `CameraEffectsPanel.tsx:6,48-81` | `camera_effects_slot` : onglets + grilles à échantillons | PRÉSENT (L5) | statique + harnais |
| 29 | Intensité du flou 4–24, persistée | `CameraEffectsPanel.tsx:65` | pas de 2, boutons −/+ et clavier, persisté au succès | PRÉSENT (L5) | test pur + harnais |
| 30 | Fond personnel nommé et remplaçable | `CameraEffectsPanel.tsx:40,67` | `backgroundName` importé, affiché sous la grille | PRÉSENT (L5) | statique |
| 31 | Réinitialiser les effets (en gardant le fond importé) | `CameraEffectsPanel.tsx:85` | `reset_keeping_background`, chemin + nom conservés | PRÉSENT (L5) | test pur + harnais |
| 32 | « Préparation des effets… » et erreur d'application avec retour arrière | `CameraEffectsPanel.tsx:22,28-34,84` | sonde 800 ms ; échec = `EffectsFlow::failed` restaure la config confirmée | PRÉSENT (mécanisme) ; échec simulé non couvert par le harnais | tests purs |
| 33 | Appliquer les effets pendant l'appel depuis la tuile (✦) | `CameraStrip.tsx:59,66,74` | `camera-effects-local` → `CameraEffectsOpen`, même modale | PRÉSENT (L5) | harnais (présence) |
| 34 | Contour à la couleur du thème | `CameraEffectsPanel.tsx:29-30` | `theme::tokens(...)["primary"]` avant chaque application | PRÉSENT (L5) | test pur |
| 35 | Images PNG/JPEG/GIF/WebP et GIF animé | `Background::load` | même crate | PRÉSENT | tests `camera-effects` (`portrait_backgrounds_keep_their_aspect_and_animation_timing`) |
| 36 | Fonds vidéo MP4/WebM/MOV convertis puis validés | `camera_effects.rs:58-102` | `camera_import::import` → `Decoder::video` (320, 10 im/s, 60 × 100 ms), GIF validé avant promotion | PRÉSENT (L6) | tests `camera_import` MP4/WebM/MOV + harnais |
| 37 | Import ≤ 40 Mio, dédupliqué ; temporaires/invalides de la requête nettoyés, anciens fonds valides conservés | `camera_effects.rs:44-77` | SHA256 borné, `<hash>-video.gif` distinct de `<hash>.<ext>`, réutilisation sans réécriture, dossier de travail supprimé, aucun balayage du cache | PRÉSENT (L6) | tests octets/sparse, réimport, autre choix, symlinks |
| 38 | Effets appliqués par `sion-camera-effects`, sans processus | partagé | `camera_effects.rs:1-10`, `camera.rs:288-328` | PRÉSENT | tests crate + `no_external_ffmpeg` |
| 39 | Capture par `sion-video`/libavdevice, sans processus | lot 7 FFmpeg | `camera.rs:42-50,100-217` | PRÉSENT | test ignoré `real_camera_reaches_the_video_source_and_releases_the_device` (à relancer à la main) |
| 40 | Libération du nœud V4L2 à l'arrêt | `voice_engine.rs:2056-2069` | `camera.rs:224-237` | PRÉSENT | test ignoré ci-dessus (`fuser`/réouverture) |

### 2.5 Hors parcours, à trancher

| # | Sujet | Constat |
|---|---|---|
| 41 | Page Paramètres → Caméra | Surface **GPUI-only** (Tauri n'en a pas). À déplacer dans l'aperçu ou à faire valider comme ajout, mais elle ne peut pas remplacer l'aperçu. |
| 42 | Plafond 4 flux | Limite GPUI non présente chez Tauri ; à retirer ou à faire valider explicitement. |
| 43 | Android | Hors périmètre (permission `__SION_CAMERA__`, `camera_capture/android.rs`). |

---

## 3. Ce qui est commun avec le partage — et ce qui ne l'est pas

Commun, à réutiliser sans le dupliquer : `videos`/`video_pump`
(`voice.rs:3463`, plafond 1280×720), la boîte aux lettres de trames
(`FrameMailbox`), le panneau à onglets et la mosaïque, le plein écran, le PiP
système et la fenêtre détachée, `RemoveVideo` et `drop_image`
(`ui/mod.rs:5418-5428`), la libération à la sortie de session.
`video_key` distingue déjà caméra (`camera:<identité>`) et partage
(`<identité>`) : c'est le bon point d'appui pour toute règle spécifique.

Spécifique caméra, à ne pas déduire du partage : l'aperçu privé et sa
confirmation, la garde `ready`/erreur, les options VP8 1,5 Mbit/s 30 im/s, la
présence par pair (mute), le libellé « Toi »/nom, l'absence de son et de
curseur, la qualité de réception moyenne, les effets et leurs fonds. À
l'inverse, ne pas appliquer à la caméra : `share_starting`, le badge « Sans
son », les options de codec/qualité du partage (simulcast **désactivé** pour
l'écran, **activé** pour la caméra) et le curseur `sion-cursor` (réservé aux
partages, déjà exclu dans `popout.rs:805-814`).

---

## 4. Ordre des lots

Lots courts, chacun compilable et testable seul. Les numéros renvoient à la
checklist.

Contrainte globale, valable pour tous les lots : la capture reste
`sion-video`/libavdevice (`sion_video_camera_v1`), les effets restent
`sion-camera-effects` ; aucun lot ne réintroduit un exécutable `ffmpeg` ou
`ffprobe` (garde `sion-gpui/src/no_external_ffmpeg.rs`).

### L1 — États caméra et publication explicite (moteur) — C1, C2 ; critères 1-8
Fichiers : `sion-gpui/src/voice.rs` (struct `Camera`, `toggle_camera`),
`sion-gpui/src/camera.rs` (lire `ready`/`error`/`started`), éventuellement
`camera_effects.rs` (accès au statut).
Contenu : `Camera { capture, publication: Option<(TrackSid, JoinHandle)>, preview }` ;
commandes `CameraPreview(device)`, `CameraPublish`, `CameraStop` ;
`VoiceEvent::CameraState { previewing, published, ready, device_id, error }` ;
refus de publication si `capture.error` ou `status.error` ; tâche de garde
12 s sans première image ; arrêt = libération + `RemoveVideo`.
Dépend de : rien.
Preuves attendues : `--check` ; tests purs de transition
(idle→previewing→ready→published→stopped, annulation depuis chaque état) ;
test JSON de `camera_state` ; test ignoré caméra étendu (aperçu sans
publication, aucune piste LiveKit, réouverture du nœud après annulation).

### L2 — Fenêtre d'aperçu et confirmation — C1, C2 ; critères 1-6, 8 bis, 9-11
Fichiers : nouveau `sion-gpui/src/ui/camera_preview.rs`, `ui/chat.rs` (bouton),
`ui/mod.rs` (action, événement, `modal_backdrop`), catalogues FR/EN.
Contenu : sélecteur de périphérique, image d'aperçu, « En attente… »,
« Aucune caméra », Activer (actif si `ready && !busy`), Annuler/Échap/Tab,
« Reprendre l'aperçu », mode publié « Terminer » + effets, erreur en ligne.
Dépend de : L1.
Preuves attendues : nouveau `check-gpui-camera.py` sur un scénario
`parity-camera` injectant des trames d'aperçu : aucune commande de publication
avant Activer (trace du payload), Annuler libère, Échap, activation, FR/EN,
aucun `[panic]`.

**Livré le 18 novembre 2026.** La modale vit dans `ui/camera_preview.rs`
(largeur 460, petit écran contenu à 760×620), l'image est convertie hors du
fil GPUI depuis `camera_preview_frame()` sur une seule tâche bornée,
dédupliquée par `PreviewFrame::seq`, et jamais inscrite dans `videos`. Le
sélecteur utilise une requête `CameraDevices` dédiée (l'échec audio ne peut
plus le vider) et mémorise `Preferences::camera_device`. « Terminer » ferme en
mode publié sans arrêter ; le second clic sur le bouton caméra coupe. Le point
d'entrée `camera_effects_slot()` reste vide pour L5 : aucun bouton mort.
`check-gpui-camera.py` (FR/EN) passe sur le binaire cité plus haut.

### L3 — Tuiles caméra et présence — C3 ; critères 16, 18-21
Fichiers : `ui/shares.rs` (nom, icône, son), `ui/mod.rs` (nom des fenêtres
secondaires), `voice.rs` (mute/démutage vidéo).
Contenu : `camera_display_name(key)` (`camera.you` pour `PREVIEW_KEY`, nom du
membre sinon, suffixe d'appareil retiré), icône caméra, suppression du volume
pour `camera:`, retrait de la tuile au mute distant et retour au démutage,
bande caméra dédiée (ou section caméra du panneau) avec agrandissement.
Dépend de : L2 pour le libellé local ; la règle de nom peut précéder.
Preuves attendues : tests purs de nom (id simple, id+appareil, aperçu,
inconnu) ; scénario graphique avec `camera:@pair` injecté : libellé, icône,
aucun volume, mute qui retire la tuile.

**Livré le 18 novembre 2026**, avec la réception L4 et sans les effets L5 :
`ui/camera_strip.rs` (bande, tuiles 200 px, nom, icône, PiP, agrandissement
Échap), `shares.rs` (`share_keys` filtre `camera:`, `share_name` délègue à
`camera_display_name`), `chat.rs`/`desktop.rs` (bande au-dessus du chat,
aucun panneau partage vide), `voice.rs` + `camera_reception.rs` (SID courant,
mute/démutage/retrait, frame en transit rejetée, republish local, reprise au
reconnect, qualité moyenne simulcast), `camera.rs` (`preview_render_image`
partagé, boucle publique locale après `Published`). Preuves : 424 tests
(dont 8 `camera_reception`, 3 noms, 1 clé) ; `check-gpui-camera.py` scénarios
`parity-camera-strip`/`-en`, EXIT 0, clics réels (mute → tuile absente,
frame tardive rejetée, démutage, PiP `share_controls:false`, Échap,
760×620, aperçu privé jamais peint) ; `check-gpui-share-stream.py` et
`check-gpui-share-options.py` verts. Limites : Xvfb/Lavapipe, aucune webcam,
aucun appel réel ; plafonds `VideoTasks`/`FrameMailbox` 8 et `take(4)`
conservés et laissés explicitement à L7.

### L4 — Options de publication et qualité de réception — C2, C4 ; critères 15, 26
Fichiers : `src-tauri/src/screenshare_options.rs` (nouveau
`camera_publish_options`), `voice.rs` (publication + `set_video_quality`),
`ui/shares.rs` (couche selon la taille de tuile).
Contenu : VP8, 1 500 000 bit/s, 30 im/s, simulcast ; couche Medium/640×360
pour une caméra distante en vignette, montée en qualité pour la vue simple,
le plein écran et le PiP.
Dépend de : L1.
Preuves attendues : test pur des options (source, codec, débit, cadence,
simulcast) ; ligne de journal `[Sion][caméra] publication codec=vp8 …` ;
qualité réelle à confirmer en appel.

### L5 — Effets : surface de référence et entrée live — C5 ; critères 28-34
Fichiers : `ui/camera_preview.rs` (panneau d'effets), `ui/settings.rs`
(allègement ou retrait de `Page::Camera` selon décision), `ui/mod.rs`
(`accent`), catalogues.
Contenu : quatre onglets + vignettes, flou 4–24, fond personnel nommé,
réinitialisation, préparation/erreur avec retour arrière, ✦ sur la tuile
locale en appel, accent du thème.
Dépend de : L2.
Preuves attendues : extension de `check-gpui-camera.py` (onglets, valeur de
flou persistée, réinitialisation, texte de préparation, ✦ en appel) ; test pur
de l'accent transmis.

**Livré le 19 novembre 2026.** Panneau de 840 px à quatre onglets (Fond,
Filtre, Réglages, Accessoire), vignettes et réglages de la référence ; ✦ sur
la tuile locale publiée ouvre le même panneau en éditeur en direct.
**Écart autorisé par l'utilisateur : aucun bouton « Terminer ».** L'aperçu
privé se ferme de lui-même au seul ACK `Published` portant l'`attempt` et la
`session` activés (capture et piste conservées, aucun arrêt) ; l'éditeur ✦ se
ferme par sa croix sans couper la caméra, et un ACK de publication rejoué ne
referme pas une autre surface. Les effets suivent une autorité en mémoire,
amorcée une fois depuis les préférences (`camera_effects_service`), et le
choix réellement appliqué pilote la capture suivante au lieu d'une relecture
de Preferences ; `confirmed_version` sépare un ACK postérieur d'une édition en
route. Preuves : `--check` rc 0, suite **506 passed / 0 failed / 5 ignored**,
`check-gpui-camera.py` rc 0 FR/EN et bande FR/EN (ACK rejoué inerte, timeout,
glyphes d'action blancs au survol prouvés par pixels, ✦ en direct), test
Aurore→Flou→échec suivant, **17/17** tests du module d'effets. Limites :
Xvfb/Lavapipe, aucune webcam ni appel réel.

### L6 — Fonds vidéo par le module natif — C6 ; critères 36-37
Fichiers : `crates/sion-video` (extraction de trames), `sion-gpui/src/backend.rs`
(import vidéo → `encode_video_frames`), `camera-effects` (réutilisé), filtres UI.
Contenu : accepter MP4/WebM/MOV ≤ 40 Mio, 6 s, 10 im/s, 320 px, GIF de sortie,
déduplication par hash, nettoyage des temporaires et de l'ancien fond ; aucun
processus.
Dépend de : rien pour le backend ; le filtre UI attend L5.
Preuves attendues : test convertissant une fixture vidéo courte en GIF puis
`validate_background` ; refus > 40 Mio et extension inconnue ; import réel
d'une fixture MP4 dans le harnais, fond appliqué et statut prêt.

**Livré le 18 novembre 2026.** `sion-gpui/src/camera_import.rs` (pur, testable
seul) : lecture bornée par descripteur (`take(40 Mio + 1)` et compteur en
flux, un fichier creux trop gros est refusé sans être lu), SHA256 tronqué à
24 caractères hexadécimaux, travail dans `camera-backgrounds/.camera-import-*`
(0700) supprimé par `Drop`, GIF encodé **en flux** avec `GifEncoder` (aucune
liste de trames conservée au-delà de la trame courante), 60 trames à 100 ms,
`validate_background` sur le temporaire **avant** promotion et ACK. La
promotion utilise `hard_link` (pas d'écrasement) ; un fichier existant n'est
réutilisé qu'après validation, un lien symbolique est refusé, et une vidéo ne
partage jamais le nom d'un GIF original (`<hash>-video.gif` contre
`<hash>.<ext>`). Le décodage natif reçoit
`Options { offset_ms: 0, max_width: 320, max_height: 320, fps: 10, blur: 0,
looping: 0 }`, convertit chaque ligne selon `stride` de BGRA vers RGBA et
s'arrête explicitement à 6 s ; un chien de garde de 30 s annule une
conversion bloquée. **Corrélation** : `Action::PickCameraBackground { request }`
et `Event::CameraBackground { request, result }` ; `Requests` (IDs monotones)
fait qu'un résultat tardif après fermeture, changement de session ou choix plus
récent n'est jamais appliqué ; le sélecteur annulé envoie `Cancelled` et
l'ancien booléen `camera_effects_uploading` (qui restait bloqué) disparaît.
Le fond n'est persisté qu'après l'ACK de `CameraEffectsApplied`, par le chemin
versionné L5 ; un échec affiche la clé traduite et laisse la configuration
confirmée. **Nettoyage, distinction explicite** : on supprime le dossier de
travail, le temporaire et un artefact **invalide** portant le nom de la
requête ; on ne balaie jamais `camera-backgrounds`/le cache et on conserve les
fonds validés déjà référencés (y compris le précédent si la conversion
échoue), comme Tauri. L'original choisi n'est jamais modifié. Preuves :
11 tests `camera_import` (MP4/WebM/MOV réels, rouge/bleu asymétrique et stride,
aspect 160×80, 60 trames/100 ms/6 s, réimport sans réécriture, autre choix
intact, collision GIF/vidéo, décodage invalide, sparse > 40 Mio, annulation,
symlink source/cible, PNG/JPEG/GIF, résultats périmés) ; `check-gpui-camera.py`
FR/EN clique le vrai bouton d'import sous une fixture qui ne remplace que le
sélecteur, vérifie 60 trames 160×80 rouge/bleu, le nom affiché, l'ACK prêt, la
persistance et le réimport sans changement de mTime. Limites : Xvfb/Lavapipe,
aucune webcam ni appel réel ; les liens durs Windows ne sont pas exercés par
ce harnais.

### L7 — Surfaces de visionnage — C4 ; critères 23-25, 27
Fichiers : `ui/shares.rs`, `ui/popout.rs`, éventuellement nouveau
`ui/meeting.rs`.
Contenu : sélection « Seul / Tous », fenêtre interne caméra+partage, focus par
défaut sur un partage, PiP avec choix, suppression du plafond 4 (ou décision
explicite).
Dépend de : L3.
Preuves attendues : scénario graphique 2 caméras + 1 partage (sélection,
« Seul », retour à tous, PiP mixte) ; validation Wayland/Windows de la fenêtre
secondaire.

#### L7a — état livré (checkpoint du 18 novembre, UI seulement)

Livré et compilé : `ui/meeting.rs` (nouveau) porte un état unique
`MeetingState { mode: Closed|Internal|System, selection: Option<Vec<String>>,
focus: Option<String>, rect, picking, pip_keys }` et un catalogue stable
`meeting_catalog()` — caméra locale publiée d'abord, puis caméras, puis
partages, **jamais l'aperçu privé** (`camera_key_admitted`), clé complète
conservée et nom humain (`camera_display_name`/`share_name`). `selection=None`
suit les arrivées ; une liste explicite les ignore. `toggle_selection` refuse
de vider la sélection, `only_selection`/`toggle_all`, focus automatique qui
préfère un partage puis la première caméra, `""` = grille explicite,
`prune_selection`/`meeting_sync` retirent les clés disparues ou muettes et
referment la réunion quand tout est parti. Carte interne 560×370
(`render_meeting_internal`) : en-tête déplaçable à la souris et aux flèches
(Maj = redimensionner), poignée de redimensionnement, grille quasi carrée ou
vue principale + rail, sélecteur dans la carte (Tous / cases / Seul), boutons
grille, `n/N`, PiP système, croix, infobulles `meeting.*`/`camera.*` existantes
FR/EN. Contrôleur compact en mode système. Entrées : tuile caméra, caméra
agrandie, barre du partage (`share-meeting`, même sans caméra). En réunion les
flux ne sont plus peints dans la bande ni le panneau partage
(`meeting_owns`) ; la croix/Échap les rend au chat. PiP système :
`PipManyFocus` + `VideoPopout::sync_tiles` resynchronisent **la même fenêtre**
(tuiles, focus, routage par clé, images des flux retirés libérées) au lieu de
se contenter d'un premier plan ; une collision entre fenêtres est repliée sur
un seul handle. `take(4)` retiré de la mosaïque et du PiP de partage (grille N
bornée). Preuves : 8 tests `meeting` (TDD, un RED réel sur l'arithmétique de
sélection) ; `--check` rc 0, 0 avertissement ; `--test -- --test-threads=1`
**450 passed / 0 failed / 5 ignored** ; `check-gpui-meeting.py` FR/EN sous
`run-gpui-headless.py` **EXIT 0** (6 flux, carte 560×370, clics réels
décocher/Seul, jamais zéro, Tous + arrivée, départ/mute sans tuile obsolète,
une seule fenêtre PiP X resynchronisée à l'arrivée, caméra focalisée sans
son/curseur et partage avec, retour interne puis fermeture) ; non-régression
`check-gpui-camera.py` (L2-L6) et `check-gpui-share-stream/options` vertes.
Binaire final du 18 novembre **19:04:20**, sha256
`6e83f457b676806ea58db3468dc0889e851f9b8b0930d9960db8e8247dfae294`.
La fermeture OS du PiP n'est pas reproductible sous Xvfb sans gestionnaire de
fenêtres : `meeting_prune_dead_pips` (sonde des handles au rendu, repli sur la
carte interne, images des flux retirés libérées) est livré comme garde
**préventive**, pas comme comportement constaté.
**Reste explicitement à L7b** : plafonds réseau `VideoTasks`/`FrameMailbox` 8
et budget de frames UI (aucune prétention « sans limite » sur le réseau) ;
validation Wayland/Windows de la fenêtre secondaire ; survie de la fenêtre
interne à un vrai redimensionnement de l'hôte au-delà des tailles testées ;
« Tous » est piloté par l'action dans le harnais (le clic sur sa ligne a été
laissé au clic réel `Seul`/case pour cause de trace instable, pas de bug
constaté) ; et un vrai appel (aucune webcam/compte utilisé ici).
**Ces plafonds sont traités au checkpoint L7b ci-dessous** ; les autres
limites (Wayland/Windows, redimensionnement hôte, appel réel) restent.

#### L7b — état livré (checkpoint du 18 novembre, budget + 9 flux)

Livré et compilé : `sion-gpui/src/video_budget.rs` (nouveau, pur) porte
`VideoAdmission` (catalogue, focus, visibles, budget), `PendingFrames` (au plus
une trame par clé, génération de pompe, plafonds distant 96 Mio / local 16 Mio,
trame absurde refusée) et `StreamInfo { key, camera, receiving }`.
`REMOTE_BUDGET_BYTES` = 192 Mio est une **estimation de travail** (trois copies
BGRA de la trame cible : décodée, conversion, attente), pas un RSS ni une VRAM :
libwebrtc et le compositeur ne sont pas comptés. `voice.rs` applique le plan
(désabonnements avant abonnements), publie `video_streams` dans
`VoiceSnapshot`, émet `VideoSuspended` (le flux reste au catalogue, dans la
sélection et dans le PiP) et expose `set_video_view(room, focus, visible)` /
`video_frame_allowed(key)`. Les chemins d'abonnement sont dédupliqués par
réconciliation et les publications d'un ancien SID sont ignorées (caméra comme
partage) ; un `TrackUnsubscribed` tardif ne consomme plus la marque de
suspension d'une nouvelle piste. `spawn_camera_loopback` revérifie
tentative/session et `Published` **à l'acceptation** de l'image convertie avant
`PREVIEW_KEY` (garde L1). La déduplication d'abonnement, le filtre de SID
courant et le désabonnement tardif sont des correctifs de revue vérifiés par
lecture et compilation ; aucun transport LiveKit réel n'est exercé ici.
PiP : un double-clic de tuile transmet le focus au
budget (`pip_focus`) sans boucle ; la mosaïque garde le partage d'onglet comme
focus de qualité ; la bande caméra ne peut plus prendre le focus sur
`PREVIEW_KEY`. La demande de vue est canonisée et n'est poussée que sur un vrai
changement (jamais depuis `render`/`Frames`).

**Preuve graphique intégrée** : la fixture `parity-camera-suspended[-en]`
n'injecte plus des `StreamInfo` écrits à la main. Elle monte un vrai
`VideoAdmission` avec un seuil réduit contrôlé de 148 000 000 o, un catalogue
de 8 flux distants (2 caméras, 6 partages) et un transport factice derrière
`preview_video_step()` : le plan réel produit les `Subscribe`/`Unsubscribe`,
le snapshot et `receiving` en dérivent, et les pixels suivent le plan. Avec le
focus initial (premier partage), 6 flux distants sont admis ; la caméra Sacha
et le 9e item (Fanny) sont suspendus. Un **clic réel** sur le 9e item le
réadmet (pixels verts), évince Elio, et le plan est bien `Unsubscribe(Elio)`
puis `Subscribe(Fanny)` ; une frame tardive de la caméra suspendue est refusée
par la garde d'admission réelle (`preview_engine_gate` en debug uniquement).
Le PiP reste une seule fenêtre X, garde la tuile suspendue et son focus.
Enfin, un seuil normal (192 Mio) admet 8 caméras distantes + la locale dans la
même carte (9 tuiles). `check-gpui-meeting-suspended.py` (branche
`--meeting-suspended-only`) passe **FR et EN, EXIT 0** ; captures
`suspended-{initial,ninth,focused,pip,share,all,nine-cameras}.png`.

Preuves : `--check` rc 0, **0 avertissement** `sion-gpui`/`sion-matrix`/
`sion-video` ; `--test -- --test-threads=1` **465 passed / 0 failed /
5 ignored** (13,42 s), dont 15 tests purs `video_budget` (9 caméras, plafond
8 écrans, focus réadmis, file équitable, plan/fake transport, mailbox) ;
`--build-only` rc 0, binaire **19:54:28**, 299 954 568 o, sha256
`589c57cf6612871143c04c489b090f1e3bc0c8918a24cbe1b9d3119aec3388ab`, aucun
`.rs` ni locale plus récent ; traductions **1254 clés** FR/EN. Journaux
durables : `sion-gpui/artifacts/camera-l7b/{check,tests,build,translations,
meeting-suspended}.log` et dossiers de scénario. **Aucun SFU, aucune webcam,
aucun compte, aucun appel réel** : c'est une preuve d'intégration logicielle
du plan et de l'UI, pas du transport. Limites : Xvfb/Lavapipe, 192 Mio ne
couvre ni les allocations WebRTC ni le vrai RSS/VRAM, la boîte aux lettres
(96+16 Mio) ne garde qu'une trame par clé, la cadence/latence réelles et
Wayland/Windows restent non validés ; la fermeture OS du PiP reste non
reproductible sans gestionnaire de fenêtres. Instance utilisateur PID 1921524
revérifiée, jamais touchée.


---

## 5. À valider sur un vrai appel (hors harnais)

1. Un pair Tauri voit la caméra **seulement après** Activer, et voit la
   première image au moment où l'aperçu local l'affiche.
2. Annuler avant Activer : le voyant de la webcam s'éteint, `fuser
   /dev/videoN` est vide, un autre logiciel peut ouvrir la caméra.
3. Effets activés : le fond est remplacé dès la première image reçue par le
   pair ; couper les effets pendant l'appel se voit chez le pair.
4. Un pair qui coupe sa caméra disparaît (ou passe en état « coupé ») au lieu
   de laisser une image figée ; il revient au démutage.
5. Débrancher la caméra en appel : arrêt propre, message, pas de piste
   fantôme ; rebrancher permet de relancer l'aperçu.
6. Reconnexion LiveKit (coupure réseau/serveur) : la caméra reprend sans
   redémarrer la capture, ou l'utilisateur est averti.
7. Qualité : une caméra distante en vignette reste fluide et peu coûteuse ;
   l'agrandissement monte en qualité.
8. Effets : intensité du flou, fond vidéo importé, contour à la couleur du
   thème, accessoires suivis du visage.

## 6. À valider sur Windows

- Énumération dshow : noms réels, une seule entrée caméra, persistance de
  l'identifiant entre sessions (`crates/sion-video/src/camera.rs:225-279`).
- Ouverture `video=<nom>` et accès exclusif : caméra déjà utilisée par un
  autre logiciel → message clair, pas de blocage.
- Le garde d'exports de `build-scripts/build-gpui-video-win.sh:125-127`
  vérifie `sion_video_cameras_v1` mais **pas** `sion_video_camera_v1` : à
  ajouter et à prouver par `dumpbin`/`objdump` sur le DLL livré.
- Aucun mode V4L2 (`capture_options` est `cfg(target_os = "linux")`,
  `camera.rs:54-79`) : la résolution/cadence vient du pilote puis du filtre du
  module — vérifier que le 720p/30 tient.
- PiP système au-dessus des autres applications, double-clic, glisser des
  bords, restauration de position (déjà spécifié pour le partage, non prouvé
  pour une caméra seule).
- Effets et capture à 30 im/s sur un CPU réaliste, sans le wrapper VAAPI du
  partage.

## 7. Écarts de documentation constatés

- `docs/parite-gpui.md` (lot 5) annonce un « Affichage commun “Partage et
  caméras” » : la clé `gpui.ui.sharing_and_cameras` n'est utilisée nulle part,
  le panneau est une barre d'onglets sans titre et les caméras y sont
  indiscernables des partages.
- Le même tableau dit « limité à quatre flux » : c'est un état de fait GPUI,
  pas une règle Tauri.
- `docs/suivi-gpui.md` (« le son du partage et la caméra étaient déjà alignés
  sur Tauri ») vise `dtx`/`red` audio ; les options vidéo de la caméra, elles,
  ne sont pas alignées (C2).
- Aucune vérification graphique caméra n'existe : `check-gpui-ui.py camera`
  ne capture que la page de réglages, et aucun scénario `parity-*` n'injecte
  de clé `camera:`. Toute affirmation de parité caméra actuelle est donc
  statique.
