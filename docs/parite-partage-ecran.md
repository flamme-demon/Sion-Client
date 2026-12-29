# Parité du partage d'écran — Tauri → GPUI

Objectif : **aucune option en moins** par rapport au client Tauri. Chaque ligne
est un critère d'acceptation, pas une suggestion. Références côté Tauri entre
parenthèses.

## 1. Chemin de publication (le socle, à faire en premier)

Tout le reste dépend de ces réglages : ils sont lus au moment de publier la
piste, pas dans l'interface.

- [x] **Son du partage** — `screenShareAudio` (défaut `true`) : capturer
      l'audio système et le publier avec le flux vidéo (piste
      `ScreenShareAudio`). Tauri : capture système + `publish_track`.
- [x] **Mode qualité** — `screenShareQualityMode` : `auto` (défaut) garde la
      définition native jusqu'à 1440p/30 et laisse WebRTC adapter le débit ;
      `custom` applique les plafonds ci-dessous. GPUI :
      `screenshare_config_for` (`sion-gpui/src/voice.rs`) reproduit le front
      Tauri (`useAppStore.ts` : auto → `1440p`/`30`), puis
      `fit_screenshare_dimensions` conserve la définition native sous ce
      plafond.
- [x] **Résolution** — `screenShareResolution` : `720p` / `1080p` (défaut) /
      `1440p`.
- [x] **Images par seconde** — `screenShareFramerate` : `5` / `15` (défaut) /
      `30` / `60`.
- [x] **Codec** — `screenShareCodec` : `auto` (défaut), `av1`, `h264`, `vp9`,
      `vp8`. GPUI : `screenshare_publish_options` (fichier partagé
      `src-tauri/src/screenshare_options.rs`) publie sans simulcast, h264/av1
      en matériel, vp8/vp9 en automatique. Sans échange de capacités média
      (`sion-media-caps` non porté), `auto` et un `av1` non confirmé donnent
      h264 matériel — le repli exact de Tauri face à un pair inconnu.
- [x] **Source** — `screenShareSourceId` : écran à capturer (`null` = principal).
      Windows : sélecteur natif (`sourceId` choisi par l'utilisateur) ; Linux :
      portail xdg. GPUI : la fenêtre d'options affiche le bloc « Écran à
      partager » **seulement sur Windows** (`share_monitor_picker`,
      `monitors` via `cx.displays()`), mémorise l'index choisi
      (`share_source_index`) et le chemin de capture le transmet
      (`choose_share_source`, testé : Windows = index demandé, Linux/macOS = 0).
      Sous Wayland le portail choisit lui-même, comme Tauri. Le chemin Windows
      compile (même code, pas de `cfg` de compilation) mais n'a pas été
      exercé : aucun hôte Windows ici.
- [ ] **Paliers de repli** — si le codec demandé n'est pas décodable par un
      participant présent, redescendre au suivant sans interrompre le partage.
      Bloqué par le même échange de capacités (`voice_media_caps` +
      `sion-media-caps`) : à porter avant de cocher.
- [x] **Démarrage non bloquant** — le sélecteur système (portail Wayland,
      jusqu'à 60 s) tourne hors du verrou de session ; mute / sourdine /
      quitter l'appel ne l'attendent pas. État « démarrage… » sur le bouton,
      second clic = annulation, échec du portail rapporté par un message
      localisé.
- [x] **Cadence fixe** — boucle de capture sur horloge à période fixe
      (`prochaine_echeance`), sans dérive ni rafale de rattrapage ; journal
      `[Sion][partage] cadence demandée=… obtenue=…` toutes les 10 s avec les
      images réellement poussées.

## 2. Réglages persistés et interface

- [x] Les six réglages ci-dessus présents dans `Preferences` (GPUI) avec les
      mêmes défauts (`share_system_audio: true`, `share_quality_mode: "auto"`,
      `share_resolution: 1080`, `share_framerate: 15`, `share_codec: "auto"`,
      `share_cursor_overlay: false`), exposés dans Paramètres → Canal, dans une
      carte « Partage d'écran » qui reprend l'ordre et les libellés du modal
      Tauri : qualité automatique, codec + aide, résolution et cadence
      seulement en mode personnalisé, son du partage, curseurs des
      spectateurs. `normalize()` ramène une valeur inconnue au défaut.
      Prouvé par `build-scripts/check-gpui-share-settings.py`, vert en FR et en
      EN sur le profil fictif : défauts relus dans `preferences.json`, bascule
      automatique → personnalisé → automatique, plafonds absents puis présents
      (assertion sur la trace des rectangles), codec H.264, son et overlay
      mémorisés, captures `share-settings-{auto,custom,auto-retour}.png`.
- [x] Curseurs des spectateurs — `screenShareCursorOverlay` (défaut `false`) :
      côté partageur, voir les curseurs et clics des viewers. Le module Tauri
      `src-tauri/src/cursor_overlay.rs` (+ hôtes Wayland layer-shell, X11,
      Win32) est inclus tel quel par `#[path]` dans GPUI ; la fenêtre
      transparente click-through s'ouvre sur la géométrie de la première
      trame du portail (`cursor_overlay_set_shared_geometry`) et reçoit les
      paquets `sion-cursor` / `sion-cursor-click` dont la cible est mon
      identifiant LiveKit. Prouvé sous Xvfb : la condition de création
      (`overlay_visible(enabled, sharing)`, test pur) et la compilation des
      deux côtés ; la fenêtre elle-même (transparence, click-through, capture
      par le compositeur) n'est pas reproductible sans session graphique
      réelle — à confirmer en partage réel.
- [x] Le réglage se change **en cours de partage**, sans le relancer :
      `UiAction::ToggleSetting("share-cursor-overlay")` → `SharePreferences`
      au moteur, qui crée ou détruit l'overlay immédiatement. Le son du
      partage se bascule aussi à chaud (`set_share_audio_live`) ; qualité,
      codec, résolution et cadence passent par « Appliquer » dans la fenêtre
      d'options (`voice::apply_share`) : republication de la piste vidéo sur la
      **même source** (`NativeVideoSource` clonée), sans nouveau sélecteur,
      avec les nouveaux plafonds transmis au fil de capture (`ShareLimits`).
      Seul un changement d'écran relance la capture. Tauri, lui, arrête puis
      redémarre le partage (`toggleScreenShare` ×2).

### Fenêtre d'options (modal `ScreenShareOptionsModal.tsx`)

- [x] **Ouverture** — le bouton partage de l'en-tête ouvre la fenêtre au lieu
      de démarrer directement (`UiAction::Share` → `ShareOptions(false)`) ;
      pendant un partage il l'arrête, et pendant un démarrage il l'annule
      (comportement conservé). Fenêtre rendue à la racine : scrim, clic dehors
      ferme, clic dedans ne la ferme pas, Échap ferme (`UiAction::Close`).
- [x] **Écriture immédiate comme Tauri** — chaque contrôle passe par
      `ToggleSetting` / `SettingValue` / `ShareMonitor` : la préférence est
      écrite et persistée au clic (`useSettingsStore` + `persist` côté Tauri),
      exactement comme le store Zustand. « Annuler » ferme donc sans revenir
      sur les valeurs choisies et sans démarrer le partage ; « Démarrer » lance
      avec ces valeurs ; « Appliquer » les applique à la capture en cours.
- [x] **Blocs dans l'ordre Tauri** — titre `screenShare.title` ; écran
      (Windows seulement) ; carte « Qualité automatique » + description, dont
      la bascule en personnalisé déplie les réglages avancés ; « Encodage
      vidéo » (select auto/av1/h264/vp9/vp8 + aide du codec, `codecHintAuto`
      avec le codec résolu) ; « Réglages avancés » repliable avec résolution et
      cadence (choisir une valeur passe en `custom`, aide `advancedHint`) ; son
      du partage ; « Voir les curseurs des viewers » + description ; aide du
      bas (`autoHint` / `hint`) ; Annuler / Démarrer (ou Appliquer en édition).
- [x] **Badge « Sans son »** — quand le son était demandé mais que
      `start_share_audio` a échoué, l'en-tête affiche pendant le partage la
      pastille `⚠ screenShare.noAudio` avec l'aide `screenShare.audioNotCaptured`
      au survol (`VoiceSnapshot.share_audio_missing`). Elle disparaît dès que
      la piste audio repart (« Appliquer » avec le son réactivé).
- [x] **Pendant le partage** — ⚙ dans l'en-tête et entrée
      `screenShare.title` du menu ⋯ ouvrent la même fenêtre en mode édition
      (« Appliquer »). Vérifié par `build-scripts/check-gpui-share-options.py`
      en FR et EN : ouverture sans démarrage, Annuler qui ne démarre rien et ne
      revient sur rien, bascule en personnalisé qui déplie les plafonds, codec
      H.264 + 720p/30, Démarrer (état `sharing`), badge « Sans son », ⚙ +
      Appliquer sans relance, entrée du menu ⋯, Échap ; captures
      `share-options-{auto,advanced,badge,editing}.png`. L'état du partage est
      simulé dans l'aperçu (pas de LiveKit) : la publication réelle et la
      republication restent à valider sur un vrai partage.

## 3. Côté spectateur

- [x] **Couper le son du partage** — bouton sur la tuile, gain 0 appliqué aux
      pistes `ScreenShareAudio`, mémorisé dans les préférences.
- [x] **Volume du partage** (curseur 0-100 %) indépendant de la voix :
      curseur posé par clic ou glissé dans l'onglet actif, la tuile mosaïque
      **et le plein écran** ; zéro coupe le son, remonter le rétablit, le gain
      réel est appliqué par le moteur (`share_volumes`, `apply_share_gain`).
- [x] **Plein écran** — plein écran système (`ScreenShareView.tsx`,
      `screenShare.fullscreen`), Échap pour sortir ; le curseur de volume y
      est désormais le même contrôle que sur la tuile.
- [x] **Vue flottante** dans l'application (`screenShare.floatView`),
      `layout.share_floating` + poignée de déplacement.
- [x] **PiP système** — petite fenêtre toujours au-dessus (`screenShare.nativePip`).
      - [x] Pastille en haut à droite : retour dans Sion (maison), son du
            partage, souris partagée, plein écran ; tooltips localisés.
      - [x] Souris coupée par défaut et à chaque changement de flux focalisé ;
            `hide` à la sortie de la tuile, après 5 s sans mouvement, au
            double-clic et à la fermeture.
      - [x] Double-clic : agrandir 768×432 / revenir à la taille mémorisée ;
            en mosaïque, focaliser la tuile visée.
      - [x] Géométrie mémorisée (position, taille normale, état agrandi) et
            restaurée à l'ouverture, avec aimantation aux coins de l'écran
            (seuil 48 px).
      - [ ] Déplacement par glisser sur l'image : la fenêtre garde la barre de
            titre du gestionnaire de fenêtres.
- [x] **Mosaïque** — plusieurs partages côte à côte (`screenShare.mosaic`), ou
      vue unique avec navigation, bouton dans l'en-tête du panneau.
- [x] **Masquer / montrer la vidéo** (`screenShare.hideVideo` / `showVideo`) :
      garder le son, couper l'image, et **replier le panneau** à une barre pour
      rendre la place au chat.
- [x] **Partage suivant / précédent** (`nextShare` / `prevShare`) en vue
      unique, ordre stable (clés triées).
- [x] **Paquet `hide`** à la sortie de la tuile (sinon flèche fantôme jusqu'à
      expiration), et traitement du `expire` à la réception.
- [x] **Curseur local du spectateur** : Tauri ne dessine **pas** d'écho local
      (`ScreenShareView.tsx` ne fait que publier `sion-cursor` et envoyer le
      paquet `hide`). L'écho vient du partageur : son overlay natif peint mon
      curseur sur son écran réel, qui est capturé dans le flux et me revient
      après l'aller-retour capture/encodage/réseau (~200 ms). GPUI reproduit
      ce chemin à l'identique avec l'overlay réutilisé ; le `hide` explicite
      (sortie de tuile, 5 s d'immobilité, alt-tab) retire la flèche.

## 4. États de présence

- [x] **AFK** : en AFK, c'est le **son** qui se coupe, pas la vidéo — le
      partage continue de s'afficher. GPUI émet `sion-afk` à la connexion, à
      chaque bascule de sourdine, quand un pair rejoint pendant la sourdine et
      par battement de 30 s (`publish_afk`) ; il applique les paquets reçus à
      `VoiceSnapshot.afk` (badge AFK de la liste des membres, indicateur de
      parole coupé) sans jamais désabonner ni masquer une piste vidéo.
      Vérifié par tests purs : la sourdine ne touche que
      `TrackSource` audio (`abonner_audio_apres_afk`), et un AFK ne
      désabonne aucune piste vidéo. Un vrai pair AFK n'est pas reproductible
      sous Xvfb.

## 5. Déjà fait côté GPUI

- [x] Tuile de partage avec nom affiché (pseudo, pas l'identifiant Matrix).
- [x] Pastille d'actions : plein écran / incrustation / détacher.
- [x] Plein écran système, Échap pour sortir.
- [x] Incrustation (`Popup`, toujours au-dessus) distincte de la fenêtre
      détachée.
- [x] Tuile masquée quand le partage est déjà dans une fenêtre.
- [x] Bouton plein écran dans les fenêtres volantes.
- [x] Bouton « Souris : partagée / masquée », mémorisé, désactivé par défaut en
      incrustation.
- [x] Curseurs des spectateurs : rien n'est peint chez les spectateurs.
      Seul l'overlay du partageur les dessine, et la capture les incruste
      dans la vidéo : un seul pointeur, celui du bureau partagé (écart
      voulu avec Tauri, qui ajoute une pastille locale en doublon). Les
      paquets `sion-cursor` reçus ne servent qu'à cet overlay.
- [x] Publication de la position locale (20 envois/s max), coordonnées
      normalisées.
- [x] Image en `ScaleDown` : jamais agrandie au-delà de la source.
- [x] Trame native pour plein écran / incrustation / fenêtre détachée.
- [x] Mode qualité, résolution et cadence appliqués à la publication :
      `auto` = plafond 1440p/30, `custom` = résolution/cadence choisies, débit
      issu de la table Tauri (`screenshare_config`). `share_bitrate` n'est plus
      lu à la publication.
- [x] Codec publié (h264/av1 matériel, vp8/vp9 automatique), sans simulcast.
- [x] Mute du son de partage (pistes `ScreenShareAudio`), bouton sur la tuile.
- [x] Masquer l'image d'un partage en gardant le son, panneau replié à 56 px.
- [x] Panneau replié aussi quand tout est en incrustation / fenêtre détachée.
- [x] Pastille en deux groupes (regarder : image, son, souris · afficher :
      plein écran, incrustation système, flottant Sion) avec séparateur.
- [x] Icônes dédiées : souris, souris barrée, écran-dans-l'écran (PiP),
      panneau sortant.
- [x] Mosaïque / vue unique avec partage précédent et suivant.
- [x] Paquet `hide` du curseur à la sortie de la tuile.
- [x] Carte « Partage d'écran » dans Paramètres → Canal : qualité auto/custom,
      codec + aide, résolution et cadence en mode personnalisé, son du partage,
      curseurs des spectateurs, mémoire et normalisation dans `Preferences`.
- [x] Overlay des curseurs des spectateurs chez le partageur : module Tauri
      réutilisé par `#[path]`, créé seulement si le réglage est actif et qu'un
      partage tourne, détruit à l'arrêt, géométrie issue de la trame du portail.
- [x] Curseur de volume du partage dans la tuile mosaïque, l'onglet actif et le
      plein écran ; zéro coupe, remonter rétablit ; le gain réel suit.
- [x] AFK : émission `sion-afk` (connexion, bascule, nouveau pair, battement
      30 s) et réception (badge, parole coupée, vidéo intacte).
- [x] Journal `[Sion][audio] traitement : annulation d'écho=… gain auto=…
      RNNoise=… mix=…` à chaque (re)configuration du traitement audio.
- [x] Images précédentes libérées dans chaque fenêtre détachée/incrustation,
      réutilisation du bon handle et fermeture des deux types à la sortie
      d'appel. [Incident et reproduction du 10 novembre](incident-partage-gpui-2026-11-10.md).
- [x] Reprise d'un partage figé (ajout GPUI, hors parité) : sans image depuis
      10 s sur un partage regardé, visible et non muet → désabonnement puis
      réabonnement 1 s après, reprises espacées de 10 à 120 s, journal
      `[Sion][partage] réception figée … / réabonnement … / rétablie …` avec les
      statistiques WebRTC, et cadence reçue toutes les 30 s.
      `sion-gpui/src/video_watchdog.rs`. Incident du 26/11/2026 (Narkow).

## Différence de fond avec Tauri

Tauri dépasse 900 Mo de mémoire vive et croît avec le temps. La parité doit se
faire **sans** réintroduire ces défauts : pas de fenêtre d'overlay permanente,
pas de DOM par curseur, pas de file de trames non bornée. GPUI garde une seule
trame par flux (la boîte aux lettres écrase) et peint les curseurs dans le
même rendu que la tuile.
