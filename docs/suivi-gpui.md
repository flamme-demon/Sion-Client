# Suivi du portage GPUI

Mis à jour le 24 novembre 2026. Branche : `feat/gpui-interface`.

**Fuite par partage d'écran / webcam : transceiver jamais arrêté — 24 novembre, source seulement (l'utilisateur builde).** Mesure sur l'instance réelle (19:08, 3 partages H.264 VAAPI) : `VideoEncoderQueue` 1→4, `AudioEncoderQueue` 2→5, contextes Mesa +3, clients DRM +3, VRAM 259→601 Mio, GTT 88→309 Mio, jamais libérés après l'arrêt (les BO VAAPI sont comptés sur le client du rendu GPUI : libdrm_amdgpu partage le périphérique). Cause : `livekit-0.9.5` `LocalParticipant::unpublish_track` fait `remove_track` sans `RtpTransceiver::stop()`, et chaque publication crée un nouveau transceiver : le VideoSendStream et son encodeur survivent. Correctif GPUI seulement : `sion-gpui/vendor/livekit` (copie exacte 0.9.5) + `[patch.crates-io]`, transceiver arrêté après `remove_track` (log `[Sion][livekit] transceiver arrêté…`), voir `vendor/livekit/SION_PATCH.md`. Couvre partage, son du partage, republication « Appliquer » et webcam (même `unpublish_track`). Preuves : `--check` rc 0, `--test` 712/0/8, Cargo.lock ne change que la source de livekit. **À vérifier en réel** : après chaque arrêt de partage/webcam, files d'encodage, clients DRM et VRAM reviennent au niveau d'avant ; webcam avec effet mesurée à part (moteur d'effets).

**Coupure réseau/DNS : crash au raccrochage, reconnexion vocale, bandeau d'état et reprises — 24 novembre, source seulement (pas de build, l'utilisateur builde).** Déclencheur : DNS perdu (Internet OK) ; SIGSEGV 13:40:51 au raccrochage (core dump : `webrtc::AudioTransportImpl::SendProcessedData` sur le fil d'enregistrement Pulse), puis à la relance `Room::connect` coupé à 40 s par GPUI pendant le 3e essai du SDK (« deadline has elapsed » brut) et aucune reprise pendant 16 min. Livré : (1) `voice.rs` — sortie ordonnée : micro muet + `stop_recording()` avant fermeture, `Session::fermer()` dans une tâche qui possède la session (close jusqu'au bout, plafond 30 s, puis room → micro → capture/caméra → tâches → ADM), jamais annulée ; `pending_close` sérialise la fermeture précédente avant tout nouvel ADM (`connect()`, plafond 35 s) ; `quitter_voix` borné à 5 s ; logs `[Sion][vocal] sortie : …`. Connexion portée à 90 s, erreurs traduites `gpui.voiceConnect*`. (2) Reprise vocale = port de `reconnexionVocale.ts` (pauses 3/5/10/20/30 s, 30 min max, muet/sourd restaurés, ni caméra ni partage, `session_a_reprendre`), `VoiceSnapshot.reprise`, `VoiceCommand::CancelReprise`, carte « Reconnexion à {salon}… » en disposition déployée et rail compact (`ui/reconnection_card.rs`). **Écart GPUI autorisé** : un échec de Join (y compris l'auto-join au démarrage) démarre aussi la reprise, sauf refus définitif. (3) Bandeau `ui/connection_banner.rs` (port de `ConnectionStatusBanner.tsx`, non cliquable) ; une `EtatConnexion::Erreur` sur session existante ne remplit plus le toast global (il revenait toutes les 5 s). (4) Médias/aperçus en échec : cache `Failures` (`image_cache.rs`, 30 s images, 10 s aperçus, oubli au retour `Connecte`) — avant, un échec était définitif jusqu'au redémarrage. (5) Messages en échec : bouton « Réessayer » (même transaction), ⏳ pendant l'envoi, **écart GPUI** : renvoi automatique unique au retour `Connecte`. Preuves : `--check` rc 0 sans avertissement, `--test` 712/0/8, traductions 1358 clés rc 0. **Non prouvé** : crash non reproduit (cause plausible, cohérente avec le core dump), aucune coupure réelle, aucun rendu capturé. **À vérifier en session réelle** : couper le DNS en appel puis raccrocher (plus de crash, logs `sortie :` complets) ; couper LiveKit > 2 min (carte + reprise) ; images et message envoyés pendant la coupure récupérés au retour.

**Import vidéo par lien : remux X réparé et import automatique (écart GPUI autorisé) — 23 novembre, build 11:54:58.** (1) Cause : le MP4 progressif `http-832` de X contient un paquet `pts < dts` (106480000 < 106480660, tb 1/6000000) ; `CopyReader::next` (`crates/sion-video/src/remux.rs`) le recopiait tel quel et le muxer mov renvoyait EINVAL (« Write video packet: Invalid argument »). Le CLI ffmpeg de Tauri survivait grâce à `mux_fixup_ts` : `fix_timestamps` en porte la règle (médiane pts/dts/last+1, dts strictement croissant) dans la base de temps du muxer, 5 tests unitaires, reproduction réelle verte (17,856 s, 0 paquet `pts<dts`). (2) **Écart demandé par l'utilisateur, GPUI seulement** (Tauri garde « Analyser ») : interrupteur « Import automatique » dans le dialogue (`Preferences.video_import_auto`, défaut vrai, persisté). Activé : coller un lien lance la sonde après 700 ms (Entrée/« Importer » aussi), puis `Info::auto_pick` télécharge la meilleure qualité de taille connue ≤ limite si durée ≤ 300 s ; sinon la liste reste à confirmer. Un lien collé pendant la détection yt-dlp reprend à `Imported::Ready`. Désactivé : flux manuel inchangé. Preuves : `--check` 0 avertissement, `--test` 689/0/8, `check-gpui-video-import.py` FR+EN rc 0 (manuel complet, auto réussi sans clic, surpoids sans téléchargement avant clic), 0 `[panic]` ; binaire sha256 `5567f642…`, `libsion_video.so` `06558879…`. Limite : pas encore essayé sur le vrai compte. **Complément build 12:21:03 — vidéo muette.** Un post X sans aucun format audio échouait sur « Aucune piste audio ou vidéo dans le fichier » : `ytdlp.rs::media_with` exigeait du son dans le second téléchargement `ba/b`, qui retombe sur la même vidéo muette. Parité Tauri (`bv*+ba/b` → `b`) : la copie muette est supprimée et la vidéo part seule ; un fichier sans flux vidéo reste refusé, l'import de son (`audio()`) exige toujours une piste. Test `silent_url_import_keeps_video_and_skips_the_missing_audio_track` (remux, conversion AV1 et import complet sans audio), remux réel du post 1206×2030 12,18 s OK ; `--test` 697/0/8, `check-gpui-video-import.py` rc 0 ; binaire sha256 `ab481b7c…`, module `06558879…` inchangé. Coût connu : une vidéo muette est téléchargée deux fois.

**Transcription par salons de session : refonte complète et suppression reprenable — 23 novembre.** Le module Transcription quitte le fil du salon vocal pour un **salon de session** chiffré par réunion (`m.room.create.type = com.sion.transcript`, `parent`/`session` dans `creation_content`), avec le vocal réduit aux marqueurs v2 `com.sion.transcript.session.v2`. Lots 0-4 livrés : contrat et parseurs v1/v2 sans changement visible ; création, élection du `start`, `link` autoritaire et pouvoirs complets (`invite: 0`, `state_default: 50`, états sensibles à 100) ; demande de join `com.sion.transcript.request`, invitation idempotente et auto-acceptation par la règle 3.4 (consentement local, type/parent/session, invitant dans l'appel, contrôles post-`join` avec leave/forget en cas d'échec) ; segments, résumé et historique publiés dans le salon de session, historique legacy v1 en lecture seule ; enfin retrait et suppression. « Retirer ma participation » redacte uniquement mes `com.sion.transcript`/`com.sion.transcript.summary`/`m.room.message`, arrête mon ASR si la session tourne, puis quitte et oublie. « Supprimer la session » n'est offert qu'au starter (PL 100) : tombstone d'état `com.sion.transcript.deleted` d'abord, redaction de tout le contenu, kick des membres restants, leave/forget ; la session v2 du vocal est terminée si elle est encore active. Les clients qui voient le tombstone (en direct ou à la synchro) arrêtent l'ASR, quittent, oublient et retirent la session de l'historique. La file est séquentielle, persistée en JSON dans le dossier de données du profil (ids, salon, mode, curseur — jamais de texte), avance après chaque succès, attend `retry_after_ms` sur 429 (backoff exponentiel sinon), réessaie les 5xx/réseau, compte les 404 comme faits, s'arrête proprement sur 403 en gardant la file, et reprend au démarrage ou à la prochaine ouverture en relisant le fil pour écarter les ids déjà redacted. L'UI du détail historique porte les deux actions destructives avec confirmation explicite : le contenu part du serveur et des clients Sion, les copies déjà exportées ou déchiffrées ne peuvent pas être effacées, et la coquille vide du salon reste sur le serveur (aucune purge serveur). Progression « Suppression n/N… », attente de limite affichée, erreur et « Reprendre ». Sessions legacy : aucune action. Le résumé de réunion complète est découpé par tranches et fusionné en cinq étapes : exécution réelle sur le modèle local, **61 222 caractères produits en 40 s**, et l'export Markdown local joint le résumé. Preuves : tests unitaires `sion-matrix` (classement 404/403/429/5xx, tombstone, types de contenu sans `m.room.create`), tests purs GPUI (file Own/All, 429 qui garde le même id, 404 fait, 403 qui conserve la file, reprise sans doublon, fichier sans texte, tombstone/ASR, action starter réservée à 100), `--check`, suite `--test`, traductions FR/EN, build, et harnais `check-gpui-transcripts.py` avec cinq nouveaux cas réels de clic/confirmation. Résultats du 23 novembre : `sion-matrix` **210 réussis / 0 échec**, GPUI **681 réussis / 0 échec / 8 ignorés**, traductions **1345 clés** rc 0, `--check` rc 0 sans avertissement, harnais transcripts **rc 0, 17 scénarios** (dont delete-mine, delete-all, delete-member, delete-rate, delete-tombstone), harnais espaces **rc 0**, aucun `[panic]` ; binaire debug 304 425 752 o, sha256 `c2c337f2…`, 03:46:49. **Vérifié** : code, tests, build et gestes graphiques sous Xvfb/Lavapipe sur fixtures. **Simulé seulement** : aucun serveur Matrix réel, aucun appel à deux comptes, aucun micro ni audio réel ; les redactions, le tombstone, les kicks et le 429 sont tracés par l'aperçu, pas exécutés contre un homeserver. **Restent à vérifier en session réelle** : création/join/invitation entre deux comptes, publication et déchiffrement des segments dans le salon de session, résumé publié relu par l'autre compte, redaction réellement acceptée par Continuwuity (droits 403, 404, 429), kick d'un membre hors ligne, tombstone vu à la synchro par un client resté hors ligne, et fin de session v2 dans le vocal pendant une suppression complète.

**Import vidéo Instagram : repli navigateur explicite et refus d’audience exact — 21 novembre, build 21:36:27.** Cause lue dans la revue : `sion-gpui/src/video_browser.rs::instagram_login_required` ne reconnaissait pas le texte exact de la capture `ERROR: [Instagram] DfmR0hwsxli: This content isn't available to everyone: It can't be seen by certain audiences.` ; le faux `yt-dlp` émettait un autre message et le vrai flux serait resté sans relance possible. Livré : marqueur exact (apostrophes ASCII et typographiques `U+2018`/`U+2019`/`U+02BC`, uniquement sur une ligne `[Instagram]`), négatifs explicites pour un 403 générique et une page d’un autre domaine ; `instagram_video_url` exige HTTPS, l’hôte exact `instagram.com`/`www.instagram.com`/`m.instagram.com`, le port 443, `/<p|reel|reels>/<code>` avec segments non vides (barres obliques intermédiaires refusées), code `[A-Za-z0-9_-]{1,64}`, et reconstruit l’URL canonique `https://www.instagram.com/<forme>/<code>/` en supprimant query et fragment (les paramètres de partage et une URL injectée ne peuvent donc pas accompagner la source de cookies). La sonde et le téléchargement authentifiés revalident tous deux cette forme côté backend ; aucun autre hôte ni import de board ne reçoit jamais `--cookies-from-browser`. `BrowserAccess` garde six identifiants distincts (Firefox, Chrome, Brave, Vivaldi, Chromium, Edge), un profil facultatif au nom strict sans chemin/`:`/`+`/contrôle, un `Debug` masqué, et les options restent avant `--` avec `--ignore-config` et `--no-cache-dir` ; aucun stderr authentifié brut n’est rendu (trois clés localisées fixes), et aucun nom de profil n’apparaît dans les journaux applicatifs. L’UI explique que yt-dlp lit le profil localement et que ce choix ne donne aucun droit supplémentaire dans Sion. L’état de consentement porte sur la requête réellement en vol (`PendingRequest`), n’est créé que par un échec de `Probe`, se vérifie sur l’URL canonique de cette sonde, et est effacé à l’édition d’URL, à la fermeture ou au changement de salon/compte ; un échec authentifié du même type reste lisible (`browserAccessDenied`) sans relance ni ouverture d’auth automatique. Le repli local passe par `pick_attachments()`, donc reste une mise en brouillon, sans envoi ni import. Rouge puis vert : en retirant temporairement le marqueur exact, `video_browser::tests::known_instagram_login_errors_are_recognised` échoue sur la phrase de la capture (`red-marker.log`) ; après rétablissement, 7/7 tests `video_browser` et le test ciblé `chat_video::tests::browser_retry_is_explicit_scoped_and_authenticated_failures_are_redacted` passent. Validation sur ce binaire, `SION_BUILD_NATIVE_VIDEO=0` : `--check` rc 0, 0 avertissement `sion-gpui`/`sion-matrix`/`sion-video` ; `--test -- --test-threads=1` rc 0, **628 réussis / 0 échec / 7 ignorés** ; `transcription::` **15 réussis / 1 ignoré** (E2E ASR lourd), aucune régression ASR ; `check-gpui-translations.py` **1321 clés** rc 0 ; `--build-only` rc 0, binaire **301 855 904 o**, sha256 `c96b52286d9c55899dba25e0d6c000060b2c66dca174aa3f4ef702b1e6c0d0b8`, 21:36:27, `libsion_video.so` **inchangé** `720e4337aa1e7bc4645c1116d412d2bebab1729d5e9f141edc41986ac50b9227` (20:12:17). Harnais `run-gpui-headless.py python3 build-scripts/check-gpui-video-import.py` rc 0, 0 `[panic]` : refus anonyme exact, choix Chrome + profil « Profil 1 », sonde et **deux** téléchargements avec la même source `chrome:Profil 1`, URL canonique sans query/fragment, profil facultatif avec Vivaldi, refus authentifié lisible sans relance, édition d’URL qui annule et purge le consentement, réouverture sans réutilisation, sélecteur de fichiers du repli local au bon salon sans envoi, et aucun `--cookies-from-browser` hors Instagram. Captures regardées : `sion-gpui/artifacts/video-import-nov10/parity-video-import/instagram-retry.png` (six navigateurs, profil facultatif, aide lisible), `instagram-browser-denied.png` (erreur rouge et Edge sélectionné), `instagram-attach-local.png` (modale fermée, compositeur intact). Sauvegarde indépendante du candidat précédent (`20:46:37`, `db5363b9…`) et du module dans `~/.hermes/cache/scratch/sion-instagram-browser/candidate-20-46-37/` ; journaux `check-3.log`, `test-suite.log`, `red-marker.log`, `test-video-browser-green.log`, `test-browser-retry-2.log`, `test-transcription.log`, `headless-video-import-3.log`, `build-1.log`, `translations.log` dans le même scratch. **Limites** : Xvfb/Lavapipe et faux `yt-dlp` uniquement ; aucun navigateur, cookie, trousseau, profil, compte Instagram ou Matrix réel n’a été lu, et aucun test navigateur réel n’a été exécuté ; les redirections internes du service Instagram ne sont ni suivies ni garanties ; l’instance utilisateur **PID 1739619** n’a pas été touchée ; aucun commit/stash/checkout, aucun changement ASR/Tauri, aucun cold build.

**Transcription : le lecteur survit au démarrage ASR — 21 novembre, build 20:46:37.** Cause lue dans le code, distincte du booléen d'arrêt corrigé plus tôt : `sion-gpui/src/transcription.rs::Session::start` prenait `sion_asr::subscribe_output()` **avant** `start_native` ; le démarrage valide appelle `start_engine_locked` → `stop_engine_locked`, qui fait `OUTPUT.senders.clear()`. Le récepteur d'avance était donc détruit à chaque démarrage, le lecteur sortait sur `Disconnected`, et Parakeet continuait de décoder sans lecteur ni ACK — exactement la capture de 20:16 (1 micro actif, aucun segment) alors que les logs 19:16:08–43Z montrent un moteur connecté et 8 segments décodés. Correctif : nouvelle API `sion_asr::start_native_with_output(model, lang, vad) -> Result<(u16, Receiver<String>), String>`, qui tient `ENGINE_LIFECYCLE`, factorise le corps de `start_native` dans `start_native_locked`, s'abonne **après** le stop/start dans la même section et rend le récepteur du moteur déjà installé. `start_native` (Tauri, `src-tauri/src/transcribe.rs:24`) garde son contrat `Result<u16,String>` et son WS : il passe par le même corps verrouillé et jette seulement le récepteur. Côté GPUI, `Session::start` reçoit `(port, récepteur)` du même `spawn_blocking`, ne s'abonne plus avant le restart, et le lecteur est extrait dans `spawn_reader` (partagé avec le test). La capture démarre fermée (`note_native_mic_enabled(false)`), `refresh_capture_gate` puis `start_is_current` la rouvrent avant `allow_publication` ; aucune activation automatique au rendu, gardes salon/session/génération et concurrence inchangées. Un `Disconnected` inattendu pendant que `stopped` est faux n'émet qu'une ligne de métadonnées (nombre de lignes, durée), jamais de texte ; l'arrêt normal reste silencieux. Aucun changement au résumé, à STUN/WebRTC, au bandeau ni au dispatch/réconciliation.
Preuves, dans l'ordre rouge puis vert. (1) Rouge : en remettant temporairement `subscribe_output()` avant le stop/start, `transcription::engine_route_tests::direct_route_keeps_its_reader_across_a_restart` échoue sur `statut du moteur: Disconnected` (`src/transcription.rs:913`) ; après rétablissement, il passe. Le test couvre deux démarrages : l'ancien récepteur est déconnecté, le nouveau reçoit le statut `error` du moteur installé (modèle volontairement invalide, sans charger un GGUF). (2) Test du crate `sion-asr` (target chaud partagé `CARGO_TARGET_DIR=src-tauri/target`, 20,3 s de compilation, aucun cold build) `tests::direct_output_subscription_survives_a_restart_and_stays_bounded` : 1 réussi en 0,01 s ; file bornée vérifiée (100 diffusions → 32 en attente, diffuseur retiré, jamais de blocage). (3) E2E réel avec le Parakeet installé `parakeet-tdt-0.6b-v3-Q5_K_M.gguf` (lecture seule) et le vrai tap : 5,2 s de PCM f32le 48 kHz mono synthétisés par `espeak-ng` (rééchantillonnage Python stdlib, aucun ffmpeg), Silero VAD du dépôt, frames de 480 échantillons ×32768 toutes les 10 ms, puis `note_native_mic_enabled(false)` ; la route directe GPUI rend le récepteur, `spawn_reader` livre au transport factice au point exact de `core.envoyer_evenement` : room `!vocal:sion.test`, type `com.sion.transcript`, payload `text/t0/t1/session/v=1` non vides, `t1>t0`, 26 tokens décodés (T_enc=66, 63,9 ms d'inférence au run final après revert, 95,5 ms au premier), test 6,23 s. Aucun micro, Matrix, RTC ni audio de sortie réels.
Validation du binaire : `SION_BUILD_NATIVE_VIDEO=0 bash build-scripts/run-gpui.sh --check` rc 0, 0 avertissement `sion-gpui`/`sion-matrix`/`sion-video` ; `--test -- --test-threads=1` rc 0, **617 réussis / 0 échec / 7 ignorés** (17,11 s de tests) ; ciblé `transcription::` 15 réussis / 1 ignoré (E2E lourd) ; `--build-only` rc 0, binaire **301 728 808 o**, sha256 `db5363b9e32b2df23321f8f3c83d4105ad0bb0683c8cf31ebc1199caad2bec34`, 20:46:37 ; `libsion_video.so` **inchangé** `720e4337aa1e7bc4645c1116d412d2bebab1729d5e9f141edc41986ac50b9227` (20:12:17). Harnais `run-gpui-headless.py python3 build-scripts/check-gpui-transcripts.py` rc 0, neuf cas FR/EN (narrow 19,3 s, narrow-en 19,1 s, band 7,7 s, armed 4,7 s, invite 5,5 s, active-banner 8,5 s, retry 7,4 s, segment `Event::Sion` 4,1 s, summary 21,3 s), aucun `[panic]`. Sauvegarde du build précédent (`3a9fdf90…`, 20:15:23) et du module dans `~/.hermes/cache/scratch/sion-backup-20261121-2015/` ; journaux `lot6-startup-{check1,check-final,test1..3,red,e2e1,e2e-final,transcription-tests,suite,build,harness}.log` dans le scratch. **Limites** : la livraison s'arrête au transport factice — seul un appel réel à deux comptes confrontera l'ACK/échec Matrix et le bandeau ; aucun micro ni audio de sortie réel, aucun envoi Matrix/RTC ; l'adaptateur Tauri n'est validé que par compilation, pas exécuté ; le résumé, STUN et le bandeau n'ont pas été touchés.

**Bandeau d'erreur global : carte opaque en haut, fermeture locale — 21 novembre, build 15:11:02.** Cause lue dans `ui/mod.rs` (~7004) : bandeau `absolute().bottom_4().left_4().right_4()`, `palette.error.opacity(0.3)`, sans `occlude`, et bouton `UiAction::Close` ; le listener racine `on_mouse_down` (~6599) appelle `admin_outside` en bubble avant que le bouton ne traite son clic, donc fermer l'erreur fermait l'administration. Livré : `ui/error_banner.rs` (géométrie centrée sur `main`, sous l'en-tête du salon, largeur 78 %/520 px max, fond `palette.error` opaque, texte `on_error`, bouton `on_error`/`error` opaque, corps `max_h 132` + défilement, `id` + `occlude`, arrêt du `mouse_down`), action `DismissError` qui n'efface que `self.error` et les sondes `global-error`/`error-message`/`dismiss-error`/`error-banner-witness`, aucun `Close`/admin/requête/focus ; notices et erreurs inline inchangées. Sondes replacées sur la carte et le bouton ; `global-error` n'est plus plein écran. Fixture `parity-admin-error-banner` (message long synthétique, réinjection par `preview-error-command.json`) + témoin interactif preview-only sous la carte. Preuves : `bash build-scripts/run-gpui.sh --build-only` rc 0 (2m20, binaire 301 734 760 o, sha256 `dd5f8f6ab6485b3d829ded7339e84fa719f84944e27e835f7ae158f50b6698ec`, module `libsion_video.so` 2 274 176 o `720e4337…` inchangé) ; `python3 build-scripts/run-gpui-headless.py python3 build-scripts/check-gpui-error-banner.py` rc 0, 0 `[panic]`, capture `sion-gpui/artifacts/error-banner/parity-admin-error-banner.png` : carte opaque en haut sous l'en-tête, texte/bouton contenus en 560×720, clic réel Fermer qui laisse `admin.open`, `dialog`, `form`, `requests`, `deleting` et le panneau inchangés, clic dans la carte sans effet (témoin sous-jacent jamais cliqué), clic hors carte fermant toujours l'admin, fermeture finale réussie au premier essai après stabilisation de la carte, sondes absentes après disparition ; contraste tokens `error`/`on-error` 7,66 (sombre) / 6,46 (clair). Non-régression courte : `run-gpui.sh --test -- --test-threads=1 transcription::` rc 0, 14 réussis / 0 échec (608 filtrés). Limites : Xvfb/Lavapipe, fixture admin synthétique sans compte/Matrix, thème clair vérifié par contraste de tokens seulement, corps long borné à 132 px défilable à la molette mais sans barre peinte dans la capture (survol non simulé), aucun relancement de l'instance réelle. Sauvegarde du candidat 14:52:01 `9cbe6b1c…` + module `720e4337…` dans `~/.hermes/cache/scratch/sion-error-banner/candidate-14-52-01/`, patch `error-banner.patch` (`git apply --check` OK avant application, `git apply -R --check` OK sur l'état appliqué), journaux `final-{build,banner-check,transcription-test}.log`. PID 3296041 jamais touché ; aucun commit/stash/checkout.

**Transcription : segments réellement publiés, résumé relu sans régénération, « Terminer pour tous » — 21 novembre, build 14:52:01.** Causes lues : (1) `transcription.rs` rejetait **tout** segment vivant — la garde du reader était `… || !stop.load(…)` dans la condition de rejet, donc `true` tant que la session n'était pas arrêtée, alors que les logs 12:40:33–12:40:57Z montraient bien des décodages ; (2) après un succès, `transcript_artifacts` laissait « Résumer » en action principale, `TranscriptSummary::begin` n'était bloqué que par une requête en vol (un second calcul repartait sur une session réussie) et la fermeture du volet faisait `reset()` du résultat ; la lecture était une carte 380×300 ; (3) le menu ⋯ n'exposait que le micro local. Livré : `transcription.rs` porte la frontière `outgoing_segment`/`deliver_segment` (ligne JSON ASR exacte `{"type":"segment","text","t0","t1"}`, porte de publication, arrêt, salon et id de session figés au démarrage) qui construit le payload v1 et **appelle le transport au même point que `core.envoyer_evenement`** ; logs de débit/ACK/erreur en métadonnées seulement (caractères, durée audio, latence d'envoi, erreur Matrix), jamais le texte. Tests : livraison positive avec transport factice (salon, type `com.sion.transcript`, payload `text/t0/t1/session/v=1`), et négatifs porte fermée, arrêt réel, texte vide, autre type (`ready`/`error`), ligne illisible, salon ou id de session absent — le transport n'est jamais invoqué. Résumé : un résultat par cible (compte + salon + session) dans un cache mémoire borné à 6, survit à la fermeture du volet (`transcript_summary_panel_closed` au lieu de `reset`), `begin` refuse toute cible qui possède déjà son compte-rendu et `summarize_transcript` rouvre la lecture au lieu de relancer ; après succès, l'action principale (des deux layouts) devient « Voir le résumé »/« Masquer le résumé », « Réessayer » n'existe que sur échec, aucun recalcul implicite ; le lecteur est une surface à la racine (voile `occlude` + panneau 680 px, hauteur 70 % du viewport réellement allouée, `flex_1`/`min_h_0` et barre propre, titre, « Copier le compte-rendu », X/Échap, clamp sur les 4 bords), pas de `Page::Summary`. Fin de session : entrée rouge « Terminer pour tous » distincte d'« Arrêter mon micro » dans le menu actif ; `UiAction::TranscriptEndForAll` revérifie salon/session/onglet/module/vocal au clic (`end_outcome`), puis `VoiceCommand::EndTranscriptSession` revérifie salon et session exacte au moteur (`end_session_request`) et publie `com.sion.transcript.session {action:"end",id,ts,v:1}` via `core.envoyer_evenement` ; l'ACK emprunte `apply_transcript_session` (chemin commun de `VoiceCommand::TranscriptSession`) et l'écho Matrix retombe sur un id déjà terminé (`Ignored`), donc un seul arrêt local, aucun envoi rejoué ; un échec laisse la session active (erreur visible, geste retentable). Preuves sur ce binaire, `SION_BUILD_NATIVE_VIDEO=0`, `libsion_video.so` **inchangé** `720e4337…` (13:24:46) : `--check` rc 0, 0 avertissement `sion-gpui`/`sion-matrix`/`sion-video` ; `--test -- --test-threads=1` rc 0, **616 réussis / 0 échec / 6 ignorés** ; `check-gpui-translations.py` **1305 clés** rc 0 ; `--build-only` rc 0 ; binaire **301 700 520 o**, sha256 `9cbe6b1c4b8152a0765fdc90546f65cddefaef8ca6050447dadad6d72570673e`. Harnais `check-gpui-transcripts.py` rc 0, 9 cas FR/EN sous `run-gpui-headless`, 0 `[panic]` : segment synthétique livré par le même `Event::Sion` que Matrix (visible, id rejoué dédoublonné, segment d'une autre session jamais peint), menu à deux entrées (25 px hors bande, entrée rouge contenue), clic réel « Terminer pour tous » tracé avec `room`/`session` exacts et **zéro action micro**, arrêt du micro qui ne termine pas la session, lecteur **678×628** dans 1440×900 (clamp 4 bords, voile plein écran), résultat long sur 8 sections, molette jusqu'à `offset == max` (265 px) et bas du Markdown aligné au bas de la vue (±3 px), copie du texte **entier**, réouverture sans nouvel id (fichier de dispatch inchangé), échec/réessai sur une autre session, retour tardif ignoré, deux résultats de session relus sans requête (`cached ≥ 2`). Captures : `sion-gpui/artifacts/transcripts-sessions-2026-11-21/` (`transcript-menu-end-fr/en.png`, `transcript-summary-reader*.png`, `-reopen*`, `-cache.png`, `transcript-band-menu.png`). Sauvegarde du binaire précédent (13:28:13, `68eebd61…`) et du module dans `~/.hermes/cache/scratch/transcript-lot6-backup/` ; journaux `transcript-lot6-{check-final2,test-final2,build9,harness-final}.log` dans le scratch. **Limites** : aucun WAV injecté dans le vrai Parakeet (les logs utilisateur prouvent déjà le décodage ; la preuve ici porte sur la livraison au transport), aucun envoi Matrix réel, aucune fermeture/réouverture du volet au harnais (cache prouvé par tests d'état) et lecteur en bande non ouvert (le panneau est peint à la racine, dimensionné par le viewport). `git diff --check` ne signale qu'un blanc en fin de `src-tauri/vendor/webrtc-sys/SION_PATCH.md`, fichier hors lot.

**Transcription : participation micro, sessions durables, bandeau et résumé local — 21 novembre, build 12:56:11.** Causes lues dans le code : `voice.rs::update_transcription_inner` n'autorisait le moteur que si `armed_peers` contenait un pair (`sion-transcribe-arm` transitoire) ; l'adoption d'un `start` enregistrait l'id sans recalculer le moteur ; l'UI envoyait la bascule `VoiceCommand::Transcribe` ; le fil de publication relisait un miroir d'id mutable ; le ruban d'invitation laissait ses rectangles après disparition. Livré : `transcription.rs` porte la décision pure (`engine_should_run` : une session durable armée suffit, sans paquet pair ; `Sessions` : start le plus ancien, ids terminés, péremption 12 h ; `start_is_current`), `voice.rs` distingue l'annonce de pair de la session adoptée, accepte `TranscriptionArmed { room, armed, preferences }` idempotent, revérifie salon/génération/session après le chargement, réapplique mute/PTT avant d'ouvrir la capture et la publication, et n'émet plus un segment sous l'id d'une autre session (`Session::start` reçoit l'id figé et une porte de publication fermée jusqu'à validation). L'UI n'envoie plus de bascule ; `UiAction::Transcribe`, `VoiceCommand::Transcribe` et leur allow temporaire sont supprimés. Le résumé local est inline : bouton Résumer sur le corpus affiché, une requête corrélée, progression, Markdown, copie, échec/Réessayer, carte ancrée (pas de `Page::Summary`), aucun auto-post Matrix. Modèle : bouton et moteur interrogent le même `model_storage::asr_path(preset)` qu'`inference_status` ; le cache de disponibilité est invalidé sur `AsrInstalled`, changement de preset/modèle et import de préférences, donc un modèle supprimé ne laisse pas une fausse disponibilité. Le menu ⋯ revérifie session/onglet/panneau/vocal à chaque rendu et se ferme sur fin, changement de salon, molette, Échap ou clic dehors ; le ruban du chat n'apparaît que dans le vocal connecté et purge ses sondes hors contexte. Preuves sur ce binaire, `SION_BUILD_NATIVE_VIDEO=0` : `--check` rc 0, 0 avertissement ; `--test -- --test-threads=1` rc 0, **601 réussis / 0 échec / 6 ignorés** (et, séparément, `sion-inference` **32 réussis / 0 échec / 1 ignoré**) ; `--build-only` rc 0 ; traductions **1302 clés** rc 0 ; `check-gpui-transcripts.py` **rc 0**, 8 scénarios (FR étroit, EN, bande 100 px, attente, invitation, session active, réessai, résumé) avec clics réels, 0 `[panic]` ; le cas résumé vérifie une requête au corpus exact, progression 42 %, Markdown, copie exacte, échec/Réessayer avec nouvel id, retour tardif ignoré, aucun mélange Direct/Historique et aucune modale générique. Non-régressions : `check-gpui-voice-panel-flow.py` **rc 0** (extrait PCM réel 1240→2470 ms FR / 1030→2230 ms EN, puits de test) et `check-gpui-imports.py` **rc 0** (10 scénarios, préécoute Soundboard sur `SION_GPUI_TEST_AUDIO_SINK`, aucun périphérique). Test réel du résumé : `summarize_transcript_with_assets` avec le GGUF Qwen3.5-4B installé et une transcription synthétique, profil factice vide + racine d'actifs en lecture seule, limites 400 %/6-12 G/nice 15 : **OK 4,4 s, 642 caractères**, aucune écriture dans le profil factice ; ce n'est pas un test de l'ASR ni d'un appel à deux pairs. Limites : Xvfb/Lavapipe, aucun GPU réel ni Wayland ; le premier clic sur Réessayer après l'échec peut être perdu sous Lavapipe et le harnais le rejoue avec oracle ; l'incident du 21 (logs 10:25:32/10:25:33) n'est pas reproduit, seules ses causes de cycle de vie sont couvertes. Binaire **301 661 640 o**, sha256 `bd2749eb8055884b40e45066e1b0d5256fd7094517eb2b0a26543956c8768602`, module `libsion_video.so` **inchangé** `720e4337…` ; sauvegarde indépendante du candidat Soundboard 11:14:13 et du module dans `~/.hermes/cache/scratch/transcript-fix-backup-20261121/`. Captures : `sion-gpui/artifacts/transcripts-sessions-2026-11-21/` ; journaux : `~/.hermes/cache/scratch/transcript-fix-2026-11-21/`. PID utilisateur **2024534** jamais touché (`/proc/2024534/exe` toujours 65026:12398963, 10:06:28) ; aucun commit/stash/checkout, aucun micro/réseau/Matrix/profil réel.

**Voix : extrait de référence écoutable et libellé redondant supprimé — 21 novembre, build 11:14:13.** Cause lue : `voice_panel.rs::raison_pied` peignait `tts.text` en pied alors que « Texte à prononcer (0/500) » est le libellé du champ vide, et le formulaire n'offrait aucune écoute de `Ouverte.reference_mxc`. Livré : carte « Extrait de référence » avant le texte, avec « Écouter l'extrait » / « Pause » / « Reprendre » / « Réécouter » (FR/EN), position et durée PCM réelles (`Player::position_ms`, échantillons consommés), curseur cliquable, et « Modifier la transcription » collé à l'extrait. Le lecteur s'ouvre au clic seulement, sans modèle installé, et reste utilisable pendant l'édition. Les retours `OpenFile`/`PlayerOpened`/`MediaFailed`/`PlayerFailed` sont routés avant le filtre global et corrélés à la demande ; Retour, autre voix, board/compte/droits arrêtent le seul lecteur et annulent la requête (`CancelMedia`) ; les retours périmés sont consommés sans toast. `raison_pied` ne répète plus `tts.text`, ni la transcription visible, le bandeau moteur ou la progression. Aucun `VoiceCommand::Play`, son, publication, RTC, ASR, source fichier/URL, édition serveur ni WAV T3. Preuves sur ce binaire, `SION_BUILD_NATIVE_VIDEO=0` : `--check` rc 0, 0 avertissement ; `--test -- --test-threads=1` rc 0, **577 réussis / 0 échec / 6 ignorés** ; `--build-only` rc 0 ; traductions **1297 clés** rc 0 ; binaire **301 299 736 o**, sha256 `43ab356507012de9e22071ee0a875ccb846f2cb9b3ddda1d40535b7923e4759a`, `libsion_video.so` **inchangé** `720e4337…`. Harnais `check-gpui-voice-panel-flow.py` **rc 0**, 0 `[panic]`, 8 scénarios FR/EN : clic réel avant génération, PCM **1240→2550 ms** (FR) et **1070→2170 ms** (EN), pause stable **2900/2900 ms**, reprise **3180/3200 ms**, durée **4000 ms**, relecture, écoute pendant l'édition, Retour qui arrête, `reference-late`/`reference-failed` consommés sans erreur globale, extrait indisponible avec erreur locale et « Réessayer », `voice-reason` absent sur texte vide, Générer toujours bloqué. Frontière remplacée : le téléchargement Matrix de `mxc://sion.test/voice-1` est servi par un WAV synthétique public de 4 s (`SION_GPUI_TEST_VOICE_REFERENCE`) et la sortie audio par un puits de test (`SION_GPUI_TEST_AUDIO_SINK`) qui consomme les vrais échantillons via `Stream::output` à 48 kHz ; le vrai décodeur, le vrai `Player` et la position PCM restent ceux du binaire. Limites : Xvfb/Lavapipe, aucun périphérique audio réel, aucun modèle/Matrix/réseau ; la lecture sur un vrai haut-parleur reste à confirmer. Captures : `sion-gpui/artifacts/voice-panel-flow/extrait/` (dont `voix-avant-reduction-fr.png` / `voix-apres-texte-vide-fr.png`). PID utilisateur **2024534** jamais touché (`/proc/2024534/exe` toujours 65026:12398963, 10:06:28) ; aucun commit/stash/checkout.

**Volet Transcription des salons vocaux — refonte build 16:05:25, échec de chargement corrigé au build 16:58:05.** Onglets Direct/Historique, liste des sessions puis détail, état d'attente et annulation, menu ⋯ du micro ancré dans la fenêtre. Le corpus pour Copier et Résumer suit la session affichée du vocal connecté, pas le chat texte. La demande d'historique est désormais corrélée (`Action::Transcripts { request, room }`, `Event::TranscriptHistory { request, room, result }`) : seule la réponse de la demande en vol (même id monotone et même salon) est acceptée ; un autre salon, un ancien essai, un salon rouvert ou une réponse d'avant déconnexion est ignoré. Un échec conserve le cache, éteint « Recherche des sessions… » et peint une erreur locale FR/EN avec « Réessayer » qui relance un nouvel id ; le succès fusionne historique et live. `Event::Connection(Deconnecte)` vide `transcripts` et invalide la demande. L'état vide n'annonce plus « 30 derniers jours » (clé native `no_transcripts_published_in_this_channel`). Binaire **16:58:05**, 301 201 048 o, sha256 `c6b0578e9a77e81806e6a70dd87d5ca3039c5ea133cf9864f090de608f457ca9`, `libsion_video.so` `720e4337…` inchangé (backup indépendant binaire+module dans `~/.hermes/cache/scratch/transcript-fix-backup-20261120/`). `--check` rc 0, 0 avertissement `sion-gpui`/`sion-matrix`/`sion-video` ; `--test -- --test-threads=1` rc 0, **577 réussis / 0 échec / 6 ignorés** (5 tests purs ajoutés) ; cinq scénarios graphiques synthétiques (FR, EN, bande de 100 px, attente, échec+réessai) rc 0 sous `run-gpui-headless`, 0 `[panic]`, dont le clic réel « Réessayer » avec nouvel id, la réponse ancienne rejetée puis le succès. Captures dans `sion-gpui/artifacts/transcripts-retry-2026-11-20/` et journaux `transcript-fix-{check-final,test-final2,build-final2,gui-final}.log` dans le scratch. Tests sans micro réel, sans ASR, résumé réel ni accès Matrix. Non portés dans ce build : Terminer pour tous, export Markdown, résumé attaché, recherche sur 30 jours et téléchargement automatique du modèle.

**Suppression d'un message : confirmation dans le même menu, sans modale — 20 novembre, build 12:17:45.** Demande utilisateur : le clic droit → « Supprimer le message » ouvrait une fenêtre de validation. Tauri (`src/components/chat/Message.tsx:887-907,1000-1014`, vérifié par `Message.test.tsx:201-215`) garde **le même menu** : première entrée rouge « Supprimer le message » qui ne ferme pas le menu, puis seconde phase rouge « Supprimer ce message ? » + « Annuler », Échap/clic dehors annulent, aucun envoi avant la confirmation. Cause lue : `ui/chat.rs:1510-1620` passait `UiAction::Delete` à `open_form(FormKind::DeleteMessage)` (`ui/mod.rs:4850`), soumis dans `ui/dialogs.rs:1098` ; et `gpui-component 0.5.1` (`menu/popup_menu.rs:730-755`) **ferme inconditionnellement** après un clic d'entrée, donc `keep_open` n'existe pas. Livré : nouveau `ui/message_menu.rs` — état possédé par l'app (compte utilisateur+appareil, salon, event, position, entrées, phase), menu `PopupMenu` construit par la même liste/les mêmes `UiAction` (répondre, réagir, copier, épingler, modifier ; entrées média Ouvrir/Enregistrer conservées) et **monté à la racine** comme `member_menu`, clampé par `snap_to_window_with_margin`, voile `occlude()` qui bloque les clics derrière. Le premier clic **arme** une seconde entité `PopupMenu` à la même ancre (pas une modale, pas une seconde fenêtre) ; `selected_index` repart à `None`, donc Entrée seule ne détruit pas. Le clic final consomme l'état **avant** l'envoi (pas de double dispatch) puis revalide le triplet compte/salon et l'event stocké (`active_messages` ou `preview_message`), et les mêmes droits (auteur ou `d.moi >= d.niveau_suppression`) — règle pure `delete_revalidation` testée : compte, salon, message disparu, cible différente, tiers sans droit (Forbidden), modérateur, auteur. `cancel`/Échap/clic dehors/navigation/changement de compte désarment ; `FormKind::DeleteMessage` et sa branche `UiAction::Delete` (devenue morte) sont supprimés, `Action::Delete` et le backend inchangés. Sondes préservées : `preview-message-menu.json` (labels hors entrées média, event, image, `delete_color`), `preview-chat-menu-opened` (oracle négatif des panneaux), nouvelle `preview-message-menu-phase.json` (phase, event, labels, position, salon actif, `power`) et trace JSONL `preview-message-delete.jsonl` (arm/cancel/dispatch/refused) écrite à la frontière du dispatch, sans envoi en aperçu. Preuves sur ce binaire, `SION_BUILD_NATIVE_VIDEO=0` : `--check` **rc 0** (0 avertissement `sion-gpui`/`sion-matrix`/`sion-video`), `--test -- --test-threads=1` **rc 0, 560 réussis / 0 échec / 6 ignorés**, `--build-only` **rc 0** ; binaire **300 941 008 o**, sha256 `c4e87193…`, module `libsion_video.so` **inchangé** `720e4337…` (baseline 20 nov. 10:49:50 `2c46f27a…` sauvegardée avec ses hashes avant compile). Nouveau `build-scripts/check-gpui-message-delete.py` (scénarios `parity-message-delete` et `-norights`, profiles jetables, gestes X11 réels) **rc 0** : 5 armements, **0 envoi** au premier clic, après Entrée seule, après « Annuler » souris et après clic hors menu (salon inchangé), réouverture en phase 1 non armée, puis **exactement un** `{room: !preview-0:sion.test, event: $preview-2}` à la confirmation clavier ; Entrée seule en phase 2 ne détruit rien ; permission retirée entre l'armement et le clic final (`moi` 100→0) → 1 refus `Forbidden`, **0 envoi** ; message tiers sans droit : aucune entrée de suppression, message propre conservé ; captures `menu-open`, `menu-confirm` (rouge + Annuler, même ancre, pas de `dialog`, une seule fenêtre), `after-confirm`, `permission-lost`, `menu-third-party-norights` dans `sion-gpui/artifacts/message-delete-2026-11-20/`, aucun `[panic]`. Non-régressions sur le même binaire : `check-gpui-chat-images.py` **rc 0** (menu média, pièce jointe exacte, visionneuse), `check-gpui-pins.py parity-pins` **rc 0** après **un** rouge intermittent `thread-report` (`bubble_bottom()` None, aucun `[panic]`, même binaire vert à la relance et baseline vert), `check-gpui-controls.py parity-voice-roster` **rc 0** (pas de traversée vers le menu de message), traductions **1271 clés** rc 0, `git diff --check` propre. Limites : Xvfb/Lavapipe, aperçu seulement (la suppression réelle n'est pas envoyée au serveur) ; reste à confirmer sur session réelle : clic droit sur un message, menu rouge, Échap/clic dehors, puis suppression confirmée sans fenêtre intermédiaire. PID utilisateur **4134376** jamais touché, aucun réseau/commit/stash/checkout.

**Voix : formulaire allégé, transcription repliée par défaut et « Générer » au gabarit d'installation — 20 novembre, build 10:49:50.** Cause lue : `voice_panel_ouvrir` préchargeait `voix.ref_text` dans l'entrée et `render_voice_form` peignait toujours le champ pour `needs_reference_text`, alors que le moteur n'exige qu'une valeur non vide (`crates/sion-inference/src/tts.rs:604-609,653`) : une transcription déjà enregistrée n'a pas à être rouverte. `Générer` utilisait `self.button` (gpui-component `small()`, 22 px) dans une rangée flex, quand `voice-install` est un `filled_control` pleine largeur de 36 px. Livré : la valeur reste chargée dans l'`InputState` et part telle quelle dans `tts-generate`; **déviation UI assumée** : l'éditeur est replié quand la voix portait déjà une transcription, avec l'accès secondaire discret « Modifier la transcription » / « Edit transcription » (clé native `gpui.ui.voice_edit_transcription`). Si la transcription manquait à l'ouverture et que le modèle l'exige, le champ est peint **avant** le texte à prononcer; sa visibilité vient de deux booléens figés (`transcription_ouverte`, `transcription_initiale`) et des fonctions pures `transcription_visible`/`controle_transcription_visible`, jamais du contenu courant — effacer le champ ne le referme pas. Aucun champ ni contrôle pour un modèle sans exigence; réinitialisation sur changement de voix/Retour; un changement de modèle non exigeant cache le champ avec purge ciblée. La correction explicite ne réécrit aucune métadonnée, aucun ASR n'est ajouté, le backend et Tauri sont inchangés. Bouton : helper local `voice_full_action` partagé par `voice-install` et `voice-generate` (`w_full`, 14/8 px, `min_h 36`, rayon 10, texte 13); actif = `filled_control` accent avec survol assombri; désactivé/en cours = variante calme `p.high`/`p.muted`, sans `on_click`, survol ni curseur pointeur, libellé centré; `Commande::Generer` et `raison_blocage` inchangés. Preuves sur le binaire **10:49:50**, 300 855 464 o, sha256 `2c46f27a…`; module `sion-gpui-libs/libsion_video.so` **inchangé** `720e4337…` (inode 65026:13788669, 09:45:11); baseline 09:48:58 `786d127c…` et module sauvegardés en copie indépendante dans `sion-gpui/artifacts/voice-form-2026-11-20/backup/`. `--check` **rc 0**, 0 avertissement `sion-gpui`/`sion-matrix`/`sion-video`; `--test -- --test-threads=1` **rc 0, 553 passed / 0 failed / 6 ignored** (3 tests purs ajoutés); `--build-only` **rc 0** en dernier; traductions **1270 clés** rc 0. Graphique Xvfb/Lavapipe, **6 scénarios rc 0** (flow, référence et installation × FR/EN, ≤ 9 injections) : Qwen auto-sélectionné, transcription « Bonjour » cachée et payload `reference=Bonjour` / `reference_mxc=mxc://sion.test/voice-1`; correction manuelle « Bonsoir corrige » reprise dans le payload; voix 3 « Bonsoir » chargée sans réutiliser la correction; voix 6 vide → clic réel sans dispatch puis `reference=Bonjour`; Chatterbox conserve `reference=""`; `voice-generate` et `voice-install` mesurés à ±1 px (même largeur, 36 px de haut). Captures : `sion-gpui/artifacts/voice-panel-flow/reference/voix-generate-{actif,en-cours}-{fr,en}.png`, `voix-transcription-{requise-vide,ouverte,manquante,manquante-saisie}-{fr,en}.png`, inactive `flow/voix-generate-inactif-{fr,en}.png`, gabarit `install/voix-modele-installable-{fr,en}.png`. Le harnais gagne un dossier `reference/`, une trace DÉMO `text_value`/`transcription_value`, des sondes de repeinte et des attentes de frames cohérentes; les sondes du formulaire sont persistantes tant qu'il est ouvert, avec purges explicites (une frame sans repeinte les faisait disparaître à tort). Limites : aucune synthèse réelle, aucun modèle, réseau ni Matrix; clics/frappes rejoués sous Lavapipe avec oracle de valeur/payload; PID utilisateur **4134376** jamais touché (`/proc/4134376/exe` toujours l'inode 65026:12398053 du 09:48:58).

**Voix : installer le modèle et le moteur depuis le formulaire — 19 novembre, build 16:52:28.** Le formulaire affiche « Installer le modèle (… Go) » sous le sélecteur pour un modèle absent, et « Installer le moteur » dans le bandeau si audio.cpp manque. Une action à la fois, avec pourcentage, erreur localisée et nouvel essai ; le catalogue de retour ne remplace pas un choix manuel valide. Aucun téléchargement automatique. Le bouton de sélection d'un binaire reste dans les Paramètres. Le build inclut aussi la visionneuse d'albums, sans « Copier l'image ». Binaire `src-tauri/target/debug/sion-gpui`, 300 833 680 o, `6cfdfb71…` ; module `libsion_video.so` `87ec29ca…` inchangé. Contrôle et build OK, **550 réussis, 0 échec, 6 ignorés** ; FR/EN à 280 px : 4 scénarios Voix OK avec vrais clics et réponses simulées, notamment le libellé à 42 %, l'erreur et le nouvel essai. Traductions (1269 clés) et FFmpeg lite OK. Albums : contrôle asynchrone rouge au premier passage (sondes X/compteur absentes au moment de la lecture), vert à la deuxième passe sans modification. Épinglés : échec préexistant non rejoué. Preuves : `~/.hermes/cache/scratch/sion-t2/` (journaux) et `sion-gpui/artifacts/voice-panel-flow/{flow,install}/` (captures). Aucun téléchargement réel, aucune synthèse, aucune modification de l'instance utilisateur. Prochain écart visible dans Voix : choix et préécoute de la référence (T3), pas encore intégrés.

**Visionneuse d'albums plein fenêtre + flèches circulaires — 19 novembre 16:28.** `ui/image_viewer.rs` remplace la carte 920×650 par une lightbox plein espace : voile 88 %, image centrée sans carte, ajusté 90 % / hauteur−144 (−200 sous 480), coins 8 + ombre, zoom taille réelle dans un viewport dédié avec pan, flèches 48 px à 18 px centrées, pied nom/compteur/Répondre et **boucle aux deux extrémités**. `ui/dialogs.rs` fait l'early return de `render_overlay` ; `ui/mod.rs` porte les hunks image (`ImageReply`, `Save` d'aperçu, overlay maintenu pendant le décodage, `blocking_overlay` vrai tant que la galerie tient le voile, purge `viewer-*`, clavier ←/→ hors zoom). Pendant le décodage, X/flèches restent disponibles mais Enregistrer/Répondre/Ajusté sont absents et gardés. FR « Ajusté » / EN « Fit ». **Copier l'image n'est pas livré dans ce build** (seulement Enregistrer/Répondre). Preuves : `--check` rc 0, `--test -- --test-threads=1` **543 passed / 0 failed / 6 ignored**, `--build-only` rc 0 ; binaire **16:12:19**, 300 795 648 o, sha256 `1f8962f0…`, module `sion-gpui-libs/libsion_video.so` **inchangé** `87ec29ca…`, `libavfilter.so.12` `648fb6c2…`, `check-ffmpeg-lite.py` rc 0. Xvfb/Lavapipe, vrais gestes : albums FR rc 0 (dont async : X/flèches pendant la requête tenue, Save/Reply/Zoom absents, `blocking_overlay` vrai puis faux, réponse périmée/fermeture), chat-media 3 visionneuses rc 0, modals viewer rc 0, traductions 1264 clés rc 0, voix panel-flow rc 0. **Blocage pré-existant** : `check-gpui-pins.py parity-pins` échoue sur `L'aperçu ne se redessine pas après redimensionnement` (`report_preview`, avant l'image) ; rejoué avec le binaire baseline 15:16:01 `356f1e18…` → même échec, sans rapport avec ce lot. Captures : `sion-gpui/artifacts/albums-nov9/`, `artifacts/regressions/parity-viewer-*.png`, `artifacts/modals/parity-viewer-portrait/`, `artifacts/voice-panel-flow/` ; journaux/rc : `~/.hermes/cache/scratch/sion-image-lightbox-150542/evidence/`. Durée baseline→verdict 15:54:51→16:28 (~33 min). PID utilisateur 1679423 et profil jamais touchés.

**Voix GPUI : premier modèle installé et état « non installé » visible menu fermé — 19 novembre 15:43.** Cause lue : `sion-gpui/src/ui/voice_panel.rs::modele_initial` préférait `chatterbox` (constante `MODELE_DEFAUT`) dès qu'il figurait au catalogue, **même non installé** ; les deux seuls appels de production passaient `None`, donc la préférence n'était jamais fournie et le champ fermé affichait « Chatterbox — 7.0 Go » alors que Qwen3-TTS était le seul installé. Le champ fermé ne reprenait pas non plus `tts.notInstalled` (seules les options l'ajoutaient) et `panel_select` bornait son libellé à 110 px. Livré : `modele_initial(&[ModeleVoix])` choisit le **premier `.installed` dans l'ordre réel du catalogue**, sinon la première entrée (non installée, état explicite), catalogue vide → aucun choix inventé ; `MODELE_DEFAUT` supprimé ; la réponse asynchrone du catalogue ne remplace plus un choix manuel encore valide (branche `receive` conservée) ; une ligne d'état dédiée sous le sélecteur peint `tts.notInstalled` avec la clé existante (aucune i18n nouvelle), le pied ne la répète pas (`raison_pied`, autres raisons conservées) ; libellé du sélecteur élargi à 196 px pour garder nom + taille entiers à 280 px ; le canal DÉMO peut relivrer un catalogue après la première réponse (id borné, aucun effet hors aperçu). La sélection manuelle d'un non installé reste possible et « Générer » reste bloqué (aucun téléchargement/installation ajouté). Preuves : RED pur `le_modele_initial_prend_le_premier_installe_du_catalogue` → `left: Some("chatterbox") / right: Some("qwen3_tts")` (`artifacts/voice-model-2026-11-19/red-test.log`, 14:59) ; GREEN 13/13 tests purs puis suite complète `--test -- --test-threads=1` **rc 0, 542 passed / 0 failed / 6 ignored**, `--check` **rc 0** (0 avertissement), `--build-only` **rc 0** en dernier → binaire **15:16:01**, 300 736 544 o, sha256 `356f1e18…`, module **réellement chargé** `src-tauri/target/debug/sion-gpui-libs/libsion_video.so` **non reconstruit** (`SION_BUILD_NATIVE_VIDEO=0`) : 2 326 432 o, 13:49:23, sha256 `87ec29ca…` (le `target/debug/libsion_video.so` voisin, 720e4337…, n'est pas celui que `video_loader.rs` préfère). `check-gpui-voice-panel-flow.py` (Xvfb/Lavapipe, FR/EN 280 px) **rc 0 trois passes** (15:35:47, 15:36:47, 15:51:14, 0 `[panic]`) : catalogue exact Chatterbox 7.0/Higgs 4.8/Qwen 4.1 avec Qwen seul installé livré après ouverture → `voice-panel-modele-qwen3_tts` ; choix manuel au vrai menu (clic, settle 0,6 s, `Down`+`Return`, oracle clé exacte, puis 1 s de fermeture du popover) de Chatterbox → champ fermé « Chatterbox — 7.0 Go » et mention `tts.notInstalled` sous le champ, 18 px de haut, 206/236 px clairs FR/EN, aucune répétition en pied, `voice-generate` sans aucun `tts-generate` tracé ; catalogue sans installé → première entrée `higgs_v3` + mention à la réouverture ; retour au catalogue installé → `chatterbox`, mention absente ; captures `voix-modele-initial-qwen-{fr,en}`, `voix-modele-non-installe-{fr,en}`, `voix-modele-aucun-installe-{fr,en}` (une capture antérieure montrait encore le popover ouvert : le harnais attend désormais le repaint du champ avant de photographier). `check-gpui-board-voices.py` **rc 1** : les scénarios 280 passent, le scénario large `parity-board-voices` échoue sur l'attente des sondes `voice-form` + `voice-panel-voix-$voice-1` ; la capture `parity-board-voices-failed.png` montre le formulaire inline ouvert (Qwen3-TTS) et `parity-board-voices.layout.json` ne contient plus aucune sonde du formulaire — même limite connue de `record_bounds` (purge par frame, zone non repeinte), pas un défaut produit ; rouge documenté, check non vert. `check-ffmpeg-lite.py src-tauri/target/debug/sion-gpui-libs` **rc 0**. Limites : Xvfb/Lavapipe, catalogue et tonalité WAV locaux, aucune synthèse audio.cpp, aucun réseau, aucune Matrix, installation de modèle non portée ; pas de parité complète du volet Voix (sources, édition, portrait, diffusion). PID utilisateur **1679423** revérifié avant/après : exe `65026:12398945`, supprimé 11:49:00, jamais touché. Journaux, rc, captures et backup binaire+module : `sion-gpui/artifacts/voice-model-2026-11-19/` et `~/.hermes/cache/scratch/sion-voice-model-backup-20261119/`.

**Build commun infobulles Réactions + souris masquée + smartphone — 19 novembre 14:33.** Un seul binaire réunit les trois lots : (`chat.rs`) `reaction_author_names` résout les auteurs d'une réaction depuis les seuls `details` du salon actif — profil courant s'il est renseigné, sinon nom du membre non vide, sinon ID Matrix complet ; aucune déduplication par nom, aucun nom inventé, aucune infobulle si `user_ids` est vide — et `chat_reactions` attache `gpui_component::tooltip::Tooltip` à chaque pastille, borne `max_w(420 px)`, sans changer le clic, le compteur ni l'export. Le même renderer couvre les messages et les tuiles d'album (`chat_albums.rs:137`), donc 🎉/🤣 ont la même infobulle sur `preview-4` et `album-1`. Sonde debug preview écrite dans le constructeur réel, fichier séparé `preview-reaction-tooltip.json` (`key` message+emoji, texte), nouvelle géométrie `reaction-authors-{message.id}-{emoji}` avec l'ancienne `reaction-{message.id}` conservée ; scénarios `parity-emoji-reaction-authors` et `parity-emoji-reaction-authors-album` (un nom connu + un ID absent par pastille). Le premier passage ne prouvait que le constructeur : la capture à 150 ms précédait la peinture. Le harnais compare désormais une référence souris au repos et la même scène avec bulle, exige une différence large près de la pastille, puis vérifie au clic `preview-reaction.json` ; les quatre crops montrent « Camille, @fantome:sion.test » et « Aperçu, @inconnu:sion.test » complets, non coupés, sous la pastille. Preuves sur le binaire **14:21:07**, 300 737 800 o, sha256 `21d69014…`, module `libsion_video.so` **inchangé** `87ec29ca…` (2 326 432 o, 13:49:23) grâce à `SION_BUILD_NATIVE_VIDEO=0` ; binaire précédent 13:58:30 `108dbeda…` et module `87ec29ca…` sauvegardés avant compile dans `sion-gpui/artifacts/integration-2026-11-19-1413/backup/`. `run-gpui.sh --check` **rc 0** (55,20 s, 0 avertissement `sion-gpui`/`sion-matrix`/`sion-video`) ; `--test -- --test-threads=1` **rc 0, 538 passed / 0 failed / 6 ignored** (14,85 s) ; `--build-only` **rc 0** (1 m 52 s) en dernier, limites du script. Graphique Xvfb/Lavapipe, **0 `[panic]`** : `check-gpui-emoji.py` rc 0 sur `parity-emoji-reaction-authors`, `...-album` et `parity-emoji-reaction` (4 captures d'infobulle + montage dans `.../captures/`) ; `check-gpui-share-stream.py` rc 0 (volume tuile/plein écran, souris partagée ON/OFF et expiration, boutons PiP/curseur/mute/géométrie, 120 frames, 600 files) ; `check-gpui-voice-devices.py` rc 0 (3 scénarios, glyphe smartphone 7×11, 4 lignes par appareil, rail et agrégat) ; `check-ffmpeg-lite.py src-tauri/target/debug/sion-gpui-libs` rc 0. Limites : rendu logiciel, aucun compte réel, aucun réseau, aucune publication ; le lot curseur/voix n'a pas été modifié ici. PID utilisateur **1679423** revérifié avant/après (même exe supprimé 11:49:00, inode 65026:12398945, sha256 `6cb795dd…`), jamais touché ; hashes, journaux et captures : `sion-gpui/artifacts/integration-2026-11-19-1413/`.

**Badges mobiles vocaux : combiné remplacé par le smartphone — 19 novembre 13:29.** Les deux badges d'appareil mobile de GPUI (`ui/hover.rs`, carte de survol du rail ; `ui/navigation.rs`, liste déployée) passent au `IconName::Smartphone` existant, taille 11 et couleur inchangées ; `Phone`, sans autre appel, est retiré de l'enum et du mapping, l'asset `sion/phone.svg` restant dormant dans `assets.rs`. Preuves sur le binaire **13:29:14**, 300 632 536 o, sha256 `4938523c…`, module `libsion_video.so` **inchangé** `720e4337…` : `--check` rc 0 (0 avertissement), `--test -- --test-threads=1` rc 0, **532 passed / 0 failed / 6 ignored** (16,32 s), `--build-only` rc 0 ; `check-gpui-voice-devices.py` rc 0 avec mesure du glyphe peint dans les quatre sondes `voice-mobile-*`/`hover-mobile-*` (7×11 px, ratio 1,57, sommet 7 px, creux 3/3) et captures/crops dans `sion-gpui/artifacts/gpui-phone-smartphone-2026-11-19/`. Limites : Xvfb/Lavapipe, aucun appel réseau ; PID utilisateur **1679423** jamais touché (exe 11:49:00, autre inode) ; `voice.rs`/`shares.rs`/`mod.rs` ont bougé après ce build (lot souris masquée), binaire valable pour l'icône seulement, fan-in commun à refaire.

**Import vidéo : sonde yt-dlp projetée et dialogue sans défilement fantôme — 19 novembre 11:45.** Deux causes reproduites sur le binaire archivé `a20f2648…` (`candidate-105710`) via le vrai dialogue : (1) `chat_video::probe` demandait `--dump-json` ; sur le Short réel (URL passée en variable d'environnement, aucun identifiant versionné) yt-dlp 2026.08.19 rend **11 608 297 o** (181 formats, `automatic_captions`), au-delà du plafond de 8 Mio, et l'analyse échouait sur « Sortie du processus trop volumineuse » (`red-oversize.log`) ; (2) le corps défilant portait `.py(16.)` **et** une sonde `record_bounds` absolue enfant directe, donc GPUI ajoutait le padding au contenu : 32 px de course fantôme sur un formulaire court (`red-phantom-scroll.log`, max 32). Livré : `probe` passe à `--simulate --print` avec une projection plate `{"title":…,"duration":…,"formats":%(formats.:.{height,vcodec,acodec,ext,filesize,filesize_approx,abr,tbr,vbr,url})j}` et `--output-na-placeholder null` (239 160 o, 181 formats, `resume()` identique) ; `--ignore-config`, `--no-playlist --playlist-items 1`, `-S formats::TRI_FORMATS`, URL HTTP(S) + `--`, délai 60 s, MediaJob annulable, plafond 8 Mio et secours sans hauteur conservés. Surface seulement dans `ui/chat_video.rs` : la zone défilante n'a plus de padding, un contenu flex en flux normal porte les 20/16 px, la sonde body et la barre (`scrollbar_over` sur le même handle, `.track_scroll` sur la zone) sont des frères absolus dans un wrapper relatif, `max_h` conservé ; sondes `scroll-view|total|max|offset|thumb-video-import-body` ajoutées pour le harnais (le handle n'étant publié qu'au prepaint, le test lit la course après le premier cran). Preuves sur le binaire **11:26:14**, 300 632 120 o, sha256 `8c2f29fa…`, module `libsion_video.so` **inchangé** `936b7187…` (2 326 432 o, 10:22:22) : `--check` rc 0, 0 avertissement ; `--test -- --test-threads=1` rc 0, **532 passed / 0 failed / 6 ignored** (15,61 s, dont projection compacte, avertissement, champs null et repli sans hauteur) ; `check-gpui-video-import.py` FR/EN rc 0 (5 crans sur formulaire court et sur erreur courte sans déplacer champ/erreur/pied, course et offset nuls, barre 0 pixel ; 800×420 + contenu long : molette descend, pied fixe, barre peinte 470 pixels) ; `check-gpui-imports.py` **10/10 scénarios rc 0** (boards via la même fonction) ; `check-ffmpeg-lite.py` rc 0 ; test ignoré `real_probe_stays_bounded_with_the_compact_projection` rc 0 **4,17 s** sur le Short. **Limites** : Xvfb/Lavapipe, fixture hors ligne pour le graphique, aucun téléchargement du Short ni envoi Matrix ; `inspect-url` Tauri/legacy (`imports.rs:1328`) demande encore `--dump-json`, aucun appel GPUI actif trouvé, hors lot. Journaux, rc, hashes et captures : `sion-gpui/artifacts/gpui-ytdlp-short-2026-11-19/`. Aucune instance `sion-gpui` active pendant la passe (vérifié avant remplacement du binaire).

**Voix multi-appareils (3 lignes du même compte + 1 autre) et formulaire inline Voix vérifiés sur un build commun 10:57:10 — 19 novembre 11:00.** Binaire `10:57:10`, 300 622 960 o, sha256 `a20f2648d7d2317cfa4550467492b1eae28c25adca52f60b9767d451a3f3cafd` ; `libsion_video.so` **inchangé** `936b7187…` (2 326 432 o, 10:22:22) grâce à `SION_BUILD_NATIVE_VIDEO=0`. Revue d'intégration fermée dans `ui/navigation.rs` : `appareil_declare` n'admet un suffixe que si l'appareil est réellement déclaré dans `user.devices` (un match exact d'identité reste direct), donc `@alice:hs:8448:PC` est résolu sur la déclaration `@alice:hs:8448` alors que `@alice:hs:8448` n'est plus pris pour l'appareil `8448` de `@alice:hs` ; `lignes_connectees` n'accepte plus un pair via `matrix_user_id_of` (qui tronque un hôte avec port) mais seulement sur une **déclaration du salon ou un témoin exact `user:device`**, et un pair restauré par témoin prend son `matrix_id`/`device_id` du témoin. `hover.rs` gagne des sondes propres `hover-muted-*`/`hover-afk-*` et une pastille `hover-badge-*` (avatar scopé) pour ne pas mesurer la pile compacte. Fixture rail = **cas utilisateur exact** : local `@apercu:…:PC-LOCAL`, `@apercu` aussi depuis `:PC` et `:TEL`, plus `@lou` (3+1) ; le scénario large garde le participant distant `@picsou` pour le menu/MP. Soundboard Voix : `ui/voice_panel.rs` est déclaré et son formulaire inline est exercé par `check-gpui-voice-panel-flow.py` FR/EN (modèles livrés, modèle peint, texte au clavier, payload `tts-generate`, préécoute locale, `Retour`, réponse tardive ignorée), avec `SION_VOICE_FLOW=1` **et** `SION_PREVIEW_VOICE_PANEL=1` (sans le second, le canal démo n'est pas monté). Preuves sur ce binaire : `run-gpui.sh --check` **rc 0**, 0 avertissement ; `--test -- --test-threads=1` **rc 0, 531 passed / 0 failed / 5 ignored** (13,97 s) ; `check-gpui-translations.py` **rc 0, 1267 clés** ; `--build-only` **rc 0**. Graphique Xvfb/Lavapipe, 0 `[panic]` : `check-gpui-voice-devices.py` **rc 0** (large 4 lignes exactes + menu Matrix, rail 3 appareils du compte local + 1 autre, agrégé hors appel), `check-gpui-voice-panel-flow.py` **rc 0** FR/EN, `check-gpui-voice-badges.py` **rc 0** (3 scénarios, jaune > vert, rail et survol), `check-gpui-board-voices.py` **rc 0** (5 scénarios). **Non prouvé / non porté** : génération moteur réelle, sauvegarde d'édition de portrait, source locale de référence, diffusion ; `check-gpui-controls.py` ciblé vocal et `check-gpui-members.py` non rejoués (temps). Journaux, rc, hashes et captures : `sion-gpui/artifacts/gpui-voice-devices-2026-11-19/final/` (candidat + `sion-gpui-libs` dans `candidate-105710/`, baseline 10:01:59 conservée dans `baseline-100159/`). PID utilisateur **477670** jamais touché.

**Build commun Rejoindre / Membres / Galerie Voix validé — 19 novembre.** Un seul binaire, `10:01:59`, 300 420 328 o, sha256 `ca033e10…`, réunit les trois lots : `add_space.rs` (bloc d'exemples supprimé, placeholder et erreur locale, ids par onglet, validation avant action) ; `panels.rs` (4 bandes horizontales à barre et pouce, 4 colonnes verticales, liste latérale `ListState` avec pouce, molette Y→X locale à la bande, revue `max`/clamp conservée) ; `boards.rs` (galerie Voix responsive 1/2 colonnes, portraits 44 px et repli emoji, onglets Sons/Voix aussi montés en zone haute/basse). Preuves sur ce binaire : `--check` rc 0, 0 avertissement ; `--test -- --test-threads=1` rc 0, **511 passed / 0 failed / 5 ignored** ; traductions **1267 clés** ; `--build-only` rc 0 ; `check-ffmpeg-lite.py` rc 0 ; `check-gpui-add-space.py` rc 0 FR et `--english` (2 parcours chacun), `check-gpui-members.py` rc 0 (7 scénarios, molette et glisser réels du pouce, 1500 membres virtualisés, recherche, groupes qui tiennent sans pouce prouvés au pixel), `check-gpui-board-voices.py` rc 0 (5 scénarios, clics vers le formulaire générique). Trois corrections locales : noms de sondes bande/colonne dans le harnais Membres (chemin jamais typé), `preferences.panels` remis pour `parity-board-voices*` (le `clear()` générique démontait le module), reprise Add Space qui relisait la première ligne `create` au lieu de la seconde. Visuel : disposition, barres/pouces, colonnes, captures FR/EN, 420×480. Réel : tests Rust, vraie molette et vrai drag X11. Simulé : fixtures (membres, sons, voix, Espace), aucun compte, réseau, TTS ni modèle ; formulaire inline de génération non couvert. Journaux, rc, hash et captures : `sion-gpui/artifacts/gpui-add-space-members-voices-2026-11-19/final/`. `ui/voice_panel.rs` n'est pas déclaré et reste hors build. PID utilisateur **477670** revérifié, jamais touché.

**« Rejoindre » d'Ajout d'Espace : paragraphe d'exemples retiré, défilement à vide supprimé — 19 novembre.** Retour à l'agencement Tauri de `GestionEspaces.tsx:194-202` : `ui/add_space.rs` garde `spaces.joinHelp`, le label et le champ avec son placeholder `https://matrix.to/#/…` ; le bloc `.id("add-space-formats")`, sa sonde et la clé native `gpui.ui.add_space_formats` FR/EN sont supprimés (**1256 clés**). Le corps garde `overflow_y_scroll` mais son id devient `add-space-body-join` / `add-space-body-create` : l'offset de Créer (migrations) ne s'applique plus à Rejoindre ; une sonde `add-space-help` décrit l'aide et est purgée au changement d'onglet. Validation locale inchangée sous le champ, clic et Entrée toujours inertes sur format invalide. Preuves sur le binaire **09:30:03**, 300 370 640 o, sha256 `e3f04c54…` : `run-gpui.sh --check` **rc 0**, 0 avertissement ; `--test -- --test-threads=1` **rc 0, 506 passed / 0 failed / 5 ignored** ; `check-gpui-translations.py` **rc 0, 1256 clés** ; `--build-only` **rc 0** ; `check-ffmpeg-lite.py src-tauri/target/debug/sion-gpui-libs` **rc 0**. `check-gpui-add-space.py` **rc 0** FR et `--english` **rc 0** (normal + premier, 4 parcours) sous Xvfb/Lavapipe : absence stable de `add-space-formats`, aide + champ contenus dans le corps et dans la carte à 1440×900 et **420×480**, bornes des onglets/aide/champ/pied identiques avant/après 5 crans de molette sur Rejoindre (aucun défilement à vide), même erreur locale et clic inerte en bas, adhésion réelle depuis le pied en 420×480, Créer avec migrations défile encore (champ remonté) avec pied fixe. Journaux, rc, hash et captures : `sion-gpui/artifacts/gpui-add-space-compact-2026-11-19/` et `sion-gpui/artifacts/add-space/` (`join-empty[-en]`, `narrow-invalid[-en]`, `narrow-join-success[-en]`, `narrow-create[-en]-first`). Un passage FR a échoué une fois sur le clic de `add-space` après `position=left` (bornes périmées, sonde présente) ; relance identique verte sans changement de source. Limites : Xvfb + Lavapipe, aucun compte/réseau (adhésion simulée) ; instance utilisateur PID 477670 (09:07:55) revérifiée, jamais touchée ; le binaire a été remplacé sous elle à 09:30:03, sans relance. `panels.rs`, `boards.rs`, `mod.rs` et `preview.rs` ont bougé après ce build (lot Membres) puis le binaire a été remplacé par le build coordonné **09:57:51** (300 419 944 o, sha256 `7b68ce74…`), non couvert par ces preuves.

**Recadrage d'image, adresse d'Espace et webcam : trois tranches livrées sur un build unique 08:36:59 — 19 novembre.** (A) **Recadrage** : `ui/image_cropper.rs` ne convertit en BGRA que la texture (plus de copie CPU par image), le masque rond peint les **vrais coins** du disque via `PathBuilder` (le carré garde son rayon), et `add_space.rs` réutilise la même texture pour le logo brouillon. Preuve : `check-gpui-image-cropper.py` rc 0 sur six scénarios — compte FR/EN, logo de salon FR/EN, logo d'espace FR/EN — pixels des quatre quartiers sur les diagonales (72 px en rond, 100 px en carré), rouge/bleu franchement opposés (aucune inversion R/B), coins hors arc à la couleur du panneau, bord couvert. L'échantillon « bord gauche » du cadre rond passe de `frame[0]+1` à `frame[0]+4` : le disque PathBuilder et son liseré de 2 px occupent `frame[0]..frame[0]+2` (pixels relevés : 592 `(168,199,250)`, 593 `(191,143,161)` anti-aliasing, 594 `(214,88,74)`), oracle inchangé. La capture attend désormais que la texture soit peinte (3 lectures bornées, même seuil de couleur) car `crop_keys` voit les sondes de layout avant le décodage. (B) **Adresse d'Espace** : `ui/add_space.rs` valide la saisie avec la syntaxe partagée `backend::adresse_espace` (alias, `!opaque`, matrix.to encodé, `matrix:r/…`, `matrix:roomid/…`, serveur avec port), affiche les exemples FR/EN avant la première frappe, rend « Rejoindre » et Entrée inertes sur un format invalide **avant** tout journal ou réseau, conserve l'erreur réseau jusqu'à une vraie modification, et retire les bornes devenues fausses à la correction. Preuve : `check-gpui-add-space.py` rc 0 FR et `--english` rc 0, chacun avec le parcours normal et la première création (`migrations=oui` seulement sans Espace existant) : clic et Entrée sans dispatch sur format invalide, payload `matrix.to` avec `via`, erreur/retour, logo recadré conservé, création et échec partiel. Le test prouve la frappe (`type_into` → valeur exacte) au lieu d'un clic nu, et l'oracle d'état `error == None` s'ajoute ; `add-space-error` est purgé de la trace quand l'édition efface l'erreur (sinon une borne fantôme faisait croire l'erreur encore peinte). (C) **Webcam** : fermeture automatique de l'aperçu privé au seul ACK `Published` portant l'`attempt` et la `session` activés, sans arrêt de la capture ; bouton **Activer** explicite et aperçu privé conservés ; ✦ ouvre l'éditeur d'effets en direct **sans bouton « Terminer »** (écart autorisé par l'utilisateur), la croix ferme sans couper ; glyphes d'action blancs au survol dans `camera_strip.rs` ; `voice.rs` + `camera_effects_service.rs` installent une autorité d'effet amorcée une fois depuis les préférences et appliquent réellement le choix à la capture suivante au lieu de relire Preferences, `confirmed_version` séparant un ACK postérieur d'une édition en route ; test Aurore→Flou→échec suivant, **17/17** tests du module d'effets. Correction d'intégration : dans `voice.rs::camera_publish`, les refus de préflight (erreur de capture, image non prête, effets en préparation/échec) faisaient `?` → `VoiceEvent::Error` global alors que l'UI attendait un ACK pour la tentative activée ; ils passent par `CameraMachine::publish_refused` (Ready + erreur, uniquement pour le couple courant et en phase Ready, deux tests) puis émettent l'état — aucun changement d'encodeur/capture, aucun ACK à une autre tentative, aucun arrêt forcé. Le contrôle de bande lit ses six sondes dans un snapshot borné et relit la vignette Aurore jusqu'à 3 captures si elle est uniforme ; ACK rejoué, timeout et oracles de couleurs conservés. Preuves communes : `run-gpui.sh --check` **rc 0**, 0 avertissement `sion-gpui`/`sion-matrix`/`sion-video` ; `--test -- --test-threads=1` **rc 0, 506 passed / 0 failed / 5 ignored** (14,67 s) ; traductions **1257 clés** FR/EN ; `py_compile` des harnais touchés OK ; `--build-only` **rc 0**, binaire **08:36:59**, 300 370 768 o, sha256 `47cf643b…`, module `libsion_video.so` 08:35:57 sha256 `936b7187…`, `libavfilter.so.12` sha256 `648fb6c2…`, aucun `.rs`/locale plus récent ; `check-ffmpeg-lite.py src-tauri/target/debug/sion-gpui-libs` **rc 0**. Sur **ce** binaire, Xvfb/Lavapipe, profil privé : `check-gpui-camera.py` **rc 0** (privé FR/EN + bande FR/EN ; ACK rejoué inerte, timeout, hover contrasté par pixels, ✦ en direct), recadrage **rc 0** (6), adresse **rc 0** FR et EN (4). Journaux, rc et sha dans `sion-gpui/artifacts/gpui-crop-adresse-2026-11-19/final/`. Limites : Xvfb+Lavapipe, **aucune webcam ouverte** (cadence C920 non mesurée), aucun compte, appel ni serveur (publication caméra simulée par la fixture) ; aucune capture privée utilisée. Instance utilisateur **PID 4147834** (lancée 07:39:53, exe supprimé depuis 07:42:57) revérifiée et jamais touchée ; le binaire a été remplacé sous elle, relancer GPUI pour charger 08:36:59. Prochain point : valider sur la vraie C920 et en appel (aperçu, Activer, ✦, fermeture auto) ; `git diff --check -- sion-gpui/src/ui/mod.rs` signale toujours la ligne vide EOF d'un lot antérieur, non touchée ici car non introduite par nos hunks.

**Validation commune caméra / Ajout d'Espace / avatars MP : les trois harnais verts sur le binaire 01:42:01 — 19 novembre 01:50.** Le build lite (`SION_VIDEO_FFMPEG=lite`, préfixe `~/.cache/sion-gpui/ffmpeg-lite/out-9.0.2-linux64` validé par `check-ffmpeg-lite.py`) compile et passe : `run-gpui.sh --check` **rc 0**, 0 avertissement `sion-gpui`/`sion-matrix`/`sion-video` ; `--test -- --test-threads=1` **rc 0**, **486 passed / 0 failed / 5 ignored** (14,21 s) ; `--build-only` **rc 0** ; binaire **01:42:01**, 300 334 856 o, sha256 `f2dece77…`, module `libsion_video.so` `936b7187…` (2 326 432 o) et `libavfilter.so.12` `648fb6c2…` ; aucun `.rs`/locale/script plus récent ; `check-ffmpeg-lite.py src-tauri/target/debug/sion-gpui-libs` **rc 0**. Les trois harnais passent sur **ce** binaire : `check-gpui-camera.py` **rc 0** (`parity-camera`, `-en`, `-strip`, `-strip-en`, 4 OK), `check-gpui-add-space.py` **rc 0** FR et `--english` **rc 0** (`parity-add-space` + `-first` migrations, 2 OK chacun), `check-gpui-dm-avatars.py` **rc 0** FR/EN. Quatre défauts réels corrigés, sans reformatage : (1) `settings.rs::render_settings_panel` partageait le handle persistant `with_scrollbar("settings")` entre Audio et Caméra ; l'entrée Caméra est en bas de la page Audio, donc le clic ouvrait la page Caméra avec l'offset Audio, en-tête au-dessus du clip — handle et id `settings-camera` distincts, ancrage conservé pendant le défilement, et le contrôle vérifie l'en-tête visible au clic sans `scroll_to` préalable ; la sonde manquante de `close-settings` et les clés `settings-*` jamais purgées empêchaient de prouver la fermeture, sonde ajoutée et purge conditionnelle dans `mod.rs` (trace de rectangles seulement). (2) `camera_effects_ui.rs::camera_effect_tiles` : une carte `flex_1` bordée et une cale nue n'ont pas le même modèle de boîte ; la rangée incomplète sortait `[75,76,75,79,80]` en 3 colonnes. Cellule neutre `flex_1().min_w_0().flex()` et carte `flex_1().min_w_0()` (un `w_full` en pourcentage se résolvait sur une largeur indéfinie et retombait sur le libellé) : rangées égales, échantillons pleine largeur, grilles 5/4 colonnes de la modale comprises. (3) `add_space.rs` plaçait le pied (Annuler / Créer) **dans** le corps défilant : avec la liste de migrations il sortait du clip et son rectangle enregistré devenait inatteignable (création non journalisée) — le pied est désormais un enfant de la carte sous le wrapper `flex_1().min_h_0()`, le corps défile seul. (4) `components.rs::dm_tile` enregistrait `dm-tile-<salon>` depuis la liste large (18 px), le rail compact (20 px) et l'en-tête du salon actif ; le dernier peint écrasait les autres et le harnais lisait une géométrie de liste pendant le contrôle du rail — clé `dm-tile-<surface>-<salon>` et paramètre `probe` (l'en-tête ne sonde pas). Côté harnais, sans retirer d'assertion : snapshot groupé (modale + panneau + onglets + contenu mesuré dans la même lecture), attente bornée des contrôles de l'agrandissement caméra au lieu d'une lecture immédiate, attente bornée de l'adresse complète (76 caractères sous Lavapipe), couleurs MP comparées au FNV exact et aux PNG décodés (tolérance 16, quantification 8, rejet de la permutation R/B et du repli). Vérifié : avatar `(40,160,80)` et logo `(192,48,144)` passés par le vrai chemin `watch_image` → `request_sized_image` → `media::decode_image`, deux couleurs distinctes, initiales `(160,152,48)/(80,48,160)/(48,160,48)/(160,48,48)` ; rail compact 20 px, pastilles rondes, rail de salons inchangé. Limites : Xvfb + Lavapipe, aucune webcam ouverte (la cadence C920/Aurore n'est **pas** mesurée), aucun compte ni réseau, la publication caméra est simulée par la fixture — pas de preuve d'envoi réel ; Add Space ne prouve pas le réseau. Journaux et codes de sortie : `sion-gpui/artifacts/gpui-retours-2026-11-19/final/` (`*.rc`, `binary.txt`, `README.md`). PID utilisateur 1970870 revérifié, jamais touché ; le binaire a été remplacé sous lui, relancer l'application pour charger le build 01:42:01.

**Retours du 19 novembre : revue « Ajouter un Espace » fermée, build commun webcam / MP compilé, validation graphique incomplète — 19 novembre 00:50.** Point de revue corrigé sans refonte : dans `backend.rs::space_create`, plus aucun `?` après `creer_espace` — la lecture `details_salon` de la bibliothèque et les lectures de membres (salon public, bibliothèque, `m.room.member`) deviennent des `partial_failures` au lieu d'annuler `{space, partial_failures}` ; un membre `ban` n'est plus silencieusement ignoré (ligne `« @membre : membre banni, invitation non envoyée »`), une liste de membres illisible est dite, les `join`/`invite` restent ignorés comme la reprise Tauri. Le retour passe par `Backend::space_create_payload`, testé : `un_echec_de_lecture_apres_creation_conserve_l_id_de_l_espace` prouve que l'ID reste renvoyé avec un échec partiel (reprise sans second Espace) ; `les_invitations_ignorent_joint_et_invite_et_signalent_un_banni` couvre `join`/`invite`/`ban`/`leave` et une lecture vide. `ui/add_space.rs` n'affiche plus `spaces.invitePartial` (faux pour un logo ou un lien) mais `gpui.ui.space_partial`, phrase générique FR/EN avec `count` et conservation de `created`/retry ; deux clés natives ajoutées (`gpui.spaceMemberBanned`, `gpui.spaceMembersUnreadable`). Preuves : `run-gpui.sh --check` **rc 0**, 0 avertissement `sion-gpui`/`sion-matrix`/`sion-video` ; `--test -- --test-threads=1` **486 passed / 0 failed / 5 ignored** (14,70 s) ; `check-gpui-translations.py` **1257 clés** FR/EN ; `--build-only` **rc 0**, binaire **00:41:48**, 300 330 568 o, sha256 `9dd5fc48…`, aucun `.rs`/locale plus récent ; `libsion_video.so` 00:39:16 (sha256 `87ec29ca…`), `libavfilter.so.12` **inchangé** 18/11 21:11:42 (sha256 `648fb6c2…`) ; sonde `check-ffmpeg-lite.py src-tauri/target/debug/sion-gpui-libs` **rc 0** (`filtres et graphe camera OK`). **Échecs de harnais à ne pas lire comme verts** (clos par la validation commune de 01:50 ci-dessus) : `check-gpui-camera.py` FR/EN échoue deux fois sur `camera-effect-tab-{background|filter}` absent de `preview-layout.json` (onglet manquant différent à chaque passe, les trois autres présents) — la table `record_bounds` n'écrit que les bornes changées et la capture montre le panneau complet ; `check-gpui-add-space.py` échoue sur la sonde `add-space` jamais présente dans `preview-layout.json` (au démarrage comme après fermeture du parcours, alors que le « + » pointillé est peint sur la capture), donc le clic réel sur « + » et la reprise `created_space` **ne sont pas validés graphiquement** ; `check-gpui-dm-avatars.py` FR échoue sur le logo compact : dominant `(144,48,192)` = violet de repli d'`@eve`, attendu `(196,54,148)` — le logo n'est pas peint, en liste large comme en rail (l'avatar vert est compatible avec un repli, pas une preuve de photo chargée). Le harnais add-space a reçu des lectures stabilisées (`stable_bounds`, deux lectures identiques) et une fermeture Échap bornée (le premier Échap défocalise le champ, le second atteint `CloseOverlay`) ; aucune assertion supprimée. Instance utilisateur **PID 1970870** (18/11 23:44:24) revérifiée, jamais touchée. Limites : Xvfb/Lavapipe, aucune webcam, aucun compte ni appel réel ; le module a été relinké en mode système mais l'artefact installé `sion-gpui-libs` porte bien le `libavfilter` lite avec `pad` (sonde verte), le mapping réel au runtime n'a pas été relu dans `/proc` pour cette passe. Prochain point : réparer l'écriture de `preview-layout.json` (flush complet après peinture) puis rejouer camera, add-space et dm-avatars ; vérifier le logo de MP dans les deux dispositions.

**Caméra : `pad` manquait au FFmpeg lite, l'aperçu privé ne s'ouvrait plus — 18 novembre 21:12.** Constat réel (21:04:38) : C920 MJPEG 1280×720 30, ouverture de l'aperçu privé → `Parse camera filter graph: Invalid argument`, avec `No option name near '1280:720:(ow-iw)/2:(oh-ih)/2'`. Cause reproduite **sans webcam** : `build-scripts/build-ffmpeg-lite.sh:64` énumérait les filtres mais omettait `pad`, alors que `crates/sion-video/src/camera.rs:338` l'exige pour centrer le 4:3 dans le 16:9 ; le préfixe lite 9.0.2 en cache (`~/.cache/sion-gpui/ffmpeg-lite/out-9.0.2-linux64`) était copié tel quel dans `sion-gpui-libs/`. Un préfixe lite sans `pad` expose pourtant `buffer`, `buffersink`, `scale`, `fps` et `format` : seul le graphe complet révèle le trou. Livré : `pad` ajouté à la liste `filters` avec commentaire (graphe et ratio inchangés) ; nouveau test **non ignoré et matériel-indépendant** `camera::tests::camera_graph_scales_then_centres_a_synthetic_frame` qui appelle la vraie `camera_graph` sur une image synthétique 640×480 (aucun `/dev/video`, aucun appel système) et valide 1280×720 YUV420P, PTS 0, contenu centré et barres noires de 160 px ; nouveau `build-scripts/check-ffmpeg-lite.py` qui charge le `libavfilter.so.12` **livré**, nomme les 23 filtres des graphes `sion-video` (camera, decode, meme) puis analyse et configure le graphe camera exact, branché dans `build-gpui-video.sh --lite` sur le préfixe résolu **et** sur le dossier installé ; l'installation des .so passe désormais par copie temporaire + `rename` par bibliothèque (plus de `cp` en place sur des `.so` mappés par une instance vivante, qui les tuerait en SIGBUS). Preuves : RED sur les bibliothèques livrées **avant** rebuild (`EXIT 101`, message exact du log utilisateur 21:04:38, `Parse camera filter graph: Invalid argument`), sonde RED `REFUSE : filtres absents … : pad` ; rebuild lite incrémental (reconfiguration forcée par la liste, `libavfilter.so.12.1.102` 313 088 → **317 208 o**, sha256 `648fb6c2…`) → sonde verte sur le préfixe et sur l'artefact installé, test vert, suite `sion-video` **39 passed / 0 failed / 1 ignored** (`encode::measures_a_conversion_on_this_machine`, préexistant). Garde de packaging exercée en négatif : un faux préfixe en cache construit avec les anciennes bibliothèques est refusé avant toute copie (`Prefixe FFmpeg lite refuse (graphe camera)`, rc 1). Installation atomique des sept `.so` dans `sion-gpui-libs/` (attribute 21:11:42) ; `libsion_video.so` **inchangé** (21:01:24) et binaire `sion-gpui` **inchangé** (21:04:28). Un processus neuf qui charge le module mappe les sept FFmpeg depuis `sion-gpui-libs/` (`HORS_MODULE=aucune`), donc ce n'est pas la bibliothèque système. Instance utilisateur **PID 1438895 préservée** : elle mappe toujours l'ancien inode, désormais marqué `(deleted)`, aucun fichier tronqué. Limites : aucune webcam, aucun compte ni appel ; le rendu de l'aperçu reste à constater sur la vraie C920 après fermeture/relance de GPUI ; la suite UI complète n'a pas été rejouée (aucun diff d'interface). Prochain point : relancer GPUI et rouvrir l'aperçu privé.

**Caméra L7b : budget d'admission, 9 flux et preuve intégrée — 18 novembre.** Suite de `docs/parite-camera.md` (critères 23-25, 27), cette tranche ferme les plafonds réseau et le harnais à neuf flux. Nouveau `sion-gpui/src/video_budget.rs` pur : `VideoAdmission` (catalogue, focus/visibles, `REMOTE_BUDGET_BYTES` 192 Mio = estimation de travail en trois copies BGRA, **pas** un RSS/VRAM), `PendingFrames` (une trame par clé, génération de pompe, distant 96 Mio / local 16 Mio, trame absurde refusée), `StreamInfo { key, camera, receiving }`, `SubscriptionCommand` et `plan()` (désabonnements avant abonnements, focus toujours admis dans le budget normal). `voice.rs` exécute ce plan, publie `video_streams`, émet `VideoSuspended` (catalogue/sélection/PiP conservés), expose `set_video_view` et `video_frame_allowed`. Revue : une seule demande d'abonnement par clé et par réconciliation (`subscribe_requested`, plus de double `set_subscribed(true)` entre la boucle autoritaire et `SubscriptionCommand::Subscribe`) ; publications d'ancien SID ignorées pour caméra **et** partage ; `TrackUnsubscribed` tardif vérifie le SID avant de consommer la marque de suspension (une nouvelle pompe n'est plus retirée) ; `spawn_camera_loopback` revérifie tentative/session et `Published` **à l'acceptation** de l'image convertie avant `PREVIEW_KEY` (L1). PiP : double-clic transmet `pip_focus` au budget sans boucle ; la mosaïque garde le partage d'onglet comme focus ; `PREVIEW_KEY` ne peut plus prendre le focus de la bande. **Preuve essentielle** : la fixture `parity-camera-suspended[-en]` ne fabrique plus les `StreamInfo` ; elle pilote le vrai `VideoAdmission` (seuil réduit contrôlé 148 000 000 o, 2 caméras + 6 partages) avec un transport factice derrière `preview_video_step` et une garde d'admission réelle sur les frames. Focus initial → 6 flux distants admis, Sacha et Fanny suspendus ; **clic réel** sur le 9e item → `Unsubscribe(Elio)` puis `Subscribe(Fanny)`, Fanny réadmise avec pixels, Elio évincée ; frame tardive de Sacha refusée ; PiP unique conservant tuile/focus suspendus ; budget normal → 9 caméras (8 distantes + locale) dans une carte. Preuves : `--check` rc 0, 0 avertissement `sion-gpui`/`sion-matrix`/`sion-video` ; `--test -- --test-threads=1` **465 passed / 0 failed / 5 ignored** (13,42 s), dont 15 tests `video_budget` ; `--build-only` rc 0, binaire **19:54:28**, 299 954 568 o, sha256 `589c57cf6612871143c04c489b090f1e3bc0c8918a24cbe1b9d3119aec3388ab`, aucun `.rs`/locale plus récent ; traductions **1254 clés** FR/EN ; `verify-gpui-chat-appearance.sh --meeting-suspended-only` **EXIT 0** FR+EN (captures `suspended-*`). Journaux `sion-gpui/artifacts/camera-l7b/{check,tests,build,translations,meeting-suspended}.log`. Limites : Xvfb/Lavapipe, aucun SFU/webcam/compte/appel (preuve d'intégration logicielle, pas transport) ; 192 Mio ne couvre ni WebRTC ni RSS/VRAM réels, 96+16 Mio = une trame par clé ; cadence/latence, Wayland/Windows et fermeture OS du PiP non validés. Instance PID 1921524 revérifiée, jamais touchée. Prochain point : relancer l'instance sur ce binaire et valider les gestes caméra/partage sur le vrai compte.

**Caméra L7a : réunion caméras + partages, sélection et PiP resynchronisé — 18 novembre.** Demande utilisateur « Fait tous pour qu'il soit à niveau », suite de `docs/parite-camera.md` ; cette tranche = **UI de L7** (L7a), pas les plafonds moteur. Nouveau `sion-gpui/src/ui/meeting.rs` : état unique fermé/interne/système, catalogue stable (caméra locale publiée d'abord, caméras puis partages, **jamais l'aperçu privé**, clé complète et nom humain), `selection=None` qui suit les arrivées, décocher/« Seul »/« Tous » sans jamais vider la sélection, focus automatique qui préfère un partage, `""` = grille explicite, `meeting_sync` qui retire les clés parties ou muettes et referme quand il ne reste rien. Carte interne 560×370 avec en-tête déplaçable (souris et flèches, Maj = taille), poignée de redimensionnement, grille quasi carrée ou principale + rail, sélecteur Tous/cases/Seul dans la carte, boutons grille/`n/N`/PiP système/croix et infobulles existantes FR/EN ; contrôleur compact en mode système ; ouverture depuis la tuile caméra, la caméra agrandie et la barre du partage même sans caméra (`share-meeting`). En réunion, `meeting_owns` retire ces flux de la bande et du panneau (pas de doublon) ; croix/Échap les rendent au chat, et quitter le vocal remet l'état à zéro et libère les images. **PiP** : nouveau `PipManyFocus { keys, focus }` ; l'ancien `PipMany` s'arrêtait dès qu'une clé avait un handle et n'ajoutait pas les flux manquants. `VideoPopout::sync_tiles` resynchronise **la même fenêtre** (tuiles ajoutées/retirées, images retirées libérées, focus explicite, routage par clé, collisions repliées sur un handle) : aucun second handle pour un focus, une case ou une arrivée. `take(4)` retiré des deux endroits de `shares.rs` (mosaïque et PiP), grille N quasi carrée bornée par le panneau ; `share_keys` garde son exclusion des caméras et le catalogue de réunion est séparé. **Pas touché** : `voice.rs`, plafonds `VideoTasks`/`FrameMailbox` 8 et budget de frames UI restent à L7b. TDD : 8 tests `meeting` écrits d'abord, un RED réel observé (`une_selection_none_suit_les_arrivees_et_une_liste_explicite_non`, arithmétique de sélection corrigée dans le test puis vert), les autres verts directement ; `--check` rc 0, **0 avertissement** `sion-gpui`/`sion-matrix`/`sion-video` ; `--test -- --test-threads=1` **450 passed / 0 failed / 5 ignored** (14,10 s) ; `--build-only` rc 0, binaire **19:04:20**, 299 702 208 o, sha256 `6e83f457b676806ea58db3468dc0889e851f9b8b0930d9960db8e8247dfae294`, aucun `.rs` plus récent, traductions **1253 clés** FR/EN (clé native `gpui.ui.meeting_waiting_frame` ajoutée aux deux catalogues). Nouveau `check-gpui-meeting.py` (branche `--meeting-only`), scénarios `parity-camera-meeting`/`-en`, **EXIT 0** : 2 caméras + 4 partages, carte 560×370 contenue à 760×620, clics réels décocher/« Seul » (décocher l'unique refusé), « Tous » + arrivée suivie, départ et mute sans tuile ni frame tardive, **une seule fenêtre X** PiP resynchronisée à l'arrivée, caméra focalisée sans volume/curseur et partage avec (captures `meeting-system-pip-camera.png`/`-screen.png` regardées), retour interne puis flux rendus aux panneaux. Non-régression : `check-gpui-camera.py` (L2-L6), `check-gpui-share-stream.py`, `check-gpui-share-options.py` verts. Limites : Xvfb/Lavapipe, aucune webcam/compte/appel réel ; « Tous » est déclenché par l'action de fixture dans ce harnais (la trace de layout se publie par morceaux pendant un déplacement de pointeur ; « Seul »/case sont de vrais clics) ; Wayland/Windows et un vrai redimensionnement de l'hôte non exercés ; la fermeture OS du PiP n'est pas reproductible sous Xvfb sans gestionnaire de fenêtres, `meeting_prune_dead_pips` est une garde préventive (sonde au rendu, repli carte interne) et non un comportement constaté ; plafonds réseau inchangés, donc aucune prétention « sans limite ». Instance utilisateur PID 1921524 jamais touchée.

**Caméra L6 : fonds vidéo natifs importables — 18 novembre.** Suite du programme `docs/parite-camera.md` ; cette tranche = L6 (critères 36-37), **pas** L7. Nouveau module pur `sion-gpui/src/camera_import.rs` : images/GIF et **MP4/WebM/MOV** jusqu'à 40 Mio, décodés par l'ABI existante `video_loader::Decoder::video` (`sion_video_play_v1`, `Options { offset_ms: 0, max_width: 320, max_height: 320, fps: 10, blur: 0, looping: 0 }`), sans nouveau symbole ni processus ffmpeg/ffprobe. Le rappel respecte `stride` (BGRA→RGBA ligne par ligne), l'aspect est conservé (sortie 160×80 pour la fixture 2:1), la conversion s'arrête **explicitement** à 60 trames / 6 s, encode le GIF en flux (`GifEncoder`, délai 100 ms) dans un dossier de travail privé 0700 supprimé par `Drop`, et un chien de garde annule au-delà de 30 s. `sion_camera_effects::validate_background` valide le temporaire **avant** promotion et ACK ; `hard_link` empêche l'écrasement, un fichier existant n'est réutilisé qu'après validation, les symlinks sont refusés, et les noms diffèrent entre GIF original (`<hash24>.gif`) et vidéo (`<hash24>-video.gif`). Lecture bornée par descripteur (`take(40 Mio + 1)` + compteur en flux) : un fichier creux de 40 Mio + 1 est refusé sans être lu. **Propriété** : seuls le dossier temporaire et un artefact invalide de la requête sont supprimés ; les anciens fonds valides restent (Tauri ne les nettoie pas), aucun balayage du cache, l'original n'est jamais modifié. **Corrélation UI** : `Action::PickCameraBackground { request }` + `Event::CameraBackground { request, result }`, IDs monotones (`Requests`) ; un résultat tardif après fermeture de modale, fin de session ou choix plus récent est ignoré, un sélecteur annulé renvoie `Cancelled`, et le booléen `camera_effects_uploading` qui pouvait rester bloqué est supprimé. Le fond n'est persisté qu'après `CameraEffectsApplied` (chemin versionné L5), avec erreur traduite et retour arrière en cas d'échec. Libellé « Image, GIF ou vidéo » + erreurs ajoutés aux catalogues FR/EN. TDD : 11 tests `camera_import` écrits d'abord (RED observé), dont MP4/WebM/MOV réels, rouge/bleu asymétrique, stride, aspect, 60×100 ms/6 s, réimport sans réécriture, autre choix intact, collision GIF/vidéo, décodage invalide, sparse, annulation, symlinks, PNG/JPEG/GIF et résultats périmés. Preuves : `--check` rc 0, **0 avertissement** `sion-gpui`/`sion-matrix`/`sion-video` ; `--test -- --test-threads=1` **442 passed / 0 failed / 5 ignored** (14,07 s), crate `sion-camera-effects` **16/16** ; `--build-only` rc 0, binaire **18:16:09**, 299 375 720 o, sha256 `02664ab0a47317bbe14a26818b92130a7b1dedb3efe47c303741b40e46ce07de`, aucun `.rs` plus récent ; traductions **1238 clés**. `check-gpui-camera.py` sous `run-gpui-headless.py`, quatre scénarios FR/EN **EXIT 0** : sous une fixture qui ne remplace que le sélecteur, clic réel sur `camera-effects-import` → GIF 60 trames/160×80/100 ms, gauche rouge/droite bleue, nom affiché, ACK prêt, préférence persistée, réimport au même chemin sans changement de mTime, temporaires absents ; L2-L5 (Activer inerte, sélecteur, bande, mute, PiP, ✦, reset) inchangés. Captures dans `sion-gpui/artifacts/camera-l6/`. Limites : Xvfb/Lavapipe, aucune webcam ni appel réel ; les liens durs/symlinks Windows ne sont pas exercés par ce harnais. Instance utilisateur PID 1921524 jamais touchée. Prochaine étape : L7 (réunion, flottant, PiP, plafonds 8/4).

**Caméra L5 : panneau d'effets avant et pendant l'appel — 18 novembre.** Demande utilisateur : « Fait tous pour qu'il soit à niveau », programme `docs/parite-camera.md` ; cette tranche = L5 (effets), **pas** les fonds vidéo L6 ni la réunion L7. **Une seule logique d'effets** : nouveau `sion-gpui/src/camera_effects_service.rs` (`EffectsFlow` versionné, patch JSON, accent du thème, flou par 2 borné 4–24, reset conservant chemin + nom, `can_activate`) et commande moteur dédiée `VoiceCommand::CameraEffects { version, settings }` exécutée hors du fil GPUI (`spawn_blocking`) : une demande ou une réponse plus ancienne est ignorée, le succès seul met à jour la configuration mémorisée et les préférences (`persist`), l'échec restaure la dernière configuration confirmée et affiche l'erreur. `Devices` n'applique plus les effets (un seul propriétaire) et garde le choix de périphérique hors appel ; `Page::Camera` garde ses contrôles mais passe par la même commande. `CameraEffectsStatus` sonde le processeur toutes les 800 ms (`Preparing`/erreur réels, pas un délai de fixture). **Moteur d'effets** (`src-tauri/camera-effects`) : la révision n'avance qu'au **commit** et un compteur `applying` couvre tout le décodage du fond ; `deliver_i420` retient la frame si `applying` ou si la révision a changé — plus de fenêtre « révision stable, snapshot ancien ». Tests crate : succès/échec (révision inchangée sur échec, config précédente conservée), indicateur de préparation. **UI** : `ui/camera_preview.rs::camera_effects_slot` peint le panneau (quatre onglets à vignettes Fond/Filtre/Réglages/Accessoire, flou −/+ et clavier ←→/Début/Fin, import, nom du fond, préparation, reset) ; modale 840 px en deux colonnes, empilée sous 900 px, corps `flex_1` défilant et pied toujours visible ; bouton ✦ dans l'aperçu et sur la tuile locale publiée (`camera_strip.rs`, ouvre la même modale sans redémarrer capture/piste) ; accent = `theme::tokens(&preferences)["primary"]` ; import : `Event::CameraBackground { path, name }` (nom d'origine conservé, filtre images/GIF inchangé, garde 40 Mio, aucun MP4 — L6). **Correctifs de revue L2 inclus** : la conversion d'aperçu capture l'identité de modale (`camera_modal_token`) et la tentative avant le travail et n'adopte la frame que si les deux sont inchangées ; une seule tâche de pompe ; une erreur de **publication** (Ready + error) ne bloque plus « Activer », seules les erreurs locales le font. Limite : la fixture simule le succès des effets ; l'échec/rollback est prouvé par les tests purs (`EffectsFlow::failed`), pas par un scénario graphique. Preuves : `--check` rc 0, **0 avertissement** `sion-gpui`/`sion-matrix`/`sion-video` ; `--test -- --test-threads=1` **431 passed / 0 failed / 5 ignored** (12,71 s) ; crate `sion-camera-effects` **16/16** ; `--build-only` rc 0, binaire **17:31:37**, 299 353 072 o, sha256 `7eebdbed417d42e5b0dd39c204d6677e4b6bf7a29b552c8277514ea1862616b0`, aucun `.rs` plus récent ; traductions **1231 clés**. `check-gpui-camera.py` sous `run-gpui-headless.py`, quatre scénarios FR/EN **EXIT 0** : ouverture du panneau (840 px, 4 onglets), filtre persisté, fond flou, flou +2 puis reset aux défauts, retour à 460 px, ✦ présent sur la tuile locale, tous les contrôles L2/L3 conservés ; captures `sion-gpui/artifacts/camera-l5/{parity-camera,parity-camera-en}/camera-effects.png` (regardée : deux colonnes, pied visible, aucun chevauchement). Non-régression ciblée : `check-gpui-share-options.py` et `check-gpui-share-stream.py` verts. Instance utilisateur PID 1921524 jamais touchée. Prochaine étape : L6 (fonds vidéo MP4/WebM/MOV) puis L7.

**Caméra L3 + réception L4 : bande dédiée, noms, mute et qualité simulcast — 18 novembre 16:50.** Suite du programme `docs/parite-camera.md`, cette tranche = L3 visuel et transport caméra + la partie réception de L4 ; **pas** les effets L5 ni la réunion L7. **Bande** (`ui/camera_strip.rs`) : tuiles de 200 px au-dessus du chat, piste locale d'abord puis les pairs, nom résolu par `camera_member_name` (suffixe d'appareil retiré pour la résolution seulement, clé complète conservée pour le flux), `camera.you` pour `camera:local-preview`, icône caméra, agrandissement dédié refermé par Échap (prioritaire dans `CloseOverlay`), PiP caméra seule qui réutilise `popout.rs` — son et pointeur déjà refusés pour `camera:`. Aucun bouton de réunion ni d'effets inerte. **Partage séparé** : `shares.rs::share_keys` exclut `camera:` (plus d'onglet, mosaïque ni curseur de volume sur une caméra) et `share_name` délègue à `camera_display_name` ; `chat.rs` et `desktop.rs` ne montent plus de panneau partage vide quand seules des caméras existent. **Voie locale** : aucun appel UI au `PREVIEW_KEY` n'existait ; `spawn_camera_loopback` convertit les images post-effets et les pousse dans `FrameMailbox` uniquement pendant `Published`, vérifie tentative/session à chaque tour, et s'arrête à l'arrêt, au remplacement ou au départ ; l'UI refuse en plus toute frame `camera:` non admise (publication locale ou SID actif). **Réception** (`voice.rs`, nouveau `camera_reception.rs`) : SID courant par caméra, `TrackMuted`/`TrackUnmuted`/`TrackUnpublished` **caméra seulement**, mute initial, mute/désabonnement tardifs d'une ancienne piste ignorés, frame déjà dans la mailbox ou en transit sur l'UI/PiP rejetée, `LocalTrackRepublished.previous_sid` met à jour le SID local, reprise idempotente des caméras connues au `Reconnected`, qualité `VideoQuality::Medium` + `TrackDimension(640,360)` sur les caméras distantes **simulcast** (Connected/TrackSubscribed/reprise, aucun appel sur une piste non simulcast ; pas d'extension High, Tauri reste Medium même agrandi). Témoin, micro, partage et reconnexion hors vidéo inchangés. Plafonds `VideoTasks`/`FrameMailbox` 8 et `take(4)` conservés : reliquat L7 explicite, la borne mémoire n'a pas été retirée pour faire passer le lot. TDD : 8 tests purs `camera_reception` (mute initial, frame bloquée, SID tardif, unmute du bon SID, désabonnement courant, republish, réabonnement idempotent, oubli de pair), 3 tests de nom (id simple, id+appareil, aperçu, inconnu, nom vide), 1 test de clé caméra/partage ; `--check` rc 0, **0 avertissement** `sion-gpui`/`sion-matrix`/`sion-video` ; `--test -- --test-threads=1` **424 passed / 0 failed / 5 ignored** (13,16 s) ; `--build-only` rc 0, binaire **16:50:04**, 299 214 784 o, sha256 `43309bf6a87f4c0382e28639fb7e611278854a65042875c8946d8d3abc2d65a6`, aucun `.rs` plus récent ; traductions **1223 clés** FR/EN. `check-gpui-camera.py` sous `run-gpui-headless.py`, scénarios L2 existants **et** nouveaux `parity-camera-strip`/`-en`, **EXIT 0** : caméra distante `@camille:sion.test:APPAREIL` + locale publiée + partage → bande 200 px au-dessus de `chat-message-list`, noms « Toi »/« Camille » (et « You » en anglais), aucun `share-volume` caméra, PiP caméra `focus` caméra avec `share_controls:false`, mute → tuile absente, frame tardive toujours absente, démutage → nouvelle tuile, retrait laissant le partage intact, agrandissement refermé par Échap, arrêt local puis frame tardive jamais peinte, publication locale ramène la tuile, 760×620 contenu, 0 `[panic]`, 0 `could not find asset`. Non-régression ciblée : `check-gpui-share-stream.py` et `check-gpui-share-options.py` verts (FR/EN). Captures regardées : `camera-l3/parity-camera-strip/strip-{initial,pip,expanded,unmuted,small}.png` et `parity-camera-strip-en/strip-small.png`. Limites : Xvfb/Lavapipe uniquement ; aucune webcam, aucun compte, aucun appel — les frames et le mute sont simulés par la fixture, la qualité simulcast et le republish sont prouvés par lecture et tests purs, pas par un pair réel ; le PiP est constaté par l'état de sa fenêtre (`pip_status`) et non capturé par `import`; restes documentés : L5 (effets/`camera_effects_slot`), L6 (fonds vidéo), L7 (« Seul/Tous », fenêtre interne, plafonds 8/4 et tests live Windows/Wayland). Instance utilisateur PID 1921524 (13:11:09) jamais touchée.

**Caméra L2 : aperçu privé, activation explicite, annulation sûre — 18 novembre 15:46.** Demande utilisateur : « Fait tous pour qu'il soit à niveau », programme `docs/parite-camera.md`, cette tranche = L1 intégré + L2 et les deux défauts de revue. **Moteur** (`voice.rs`, `camera_state.rs`, `camera.rs`, `src-tauri/camera-effects`) : `CameraStop{attempt}` et `CameraPreview(device)` sont désormais des **intentions hors file** traitées dans `dispatch` — jeton incrémenté, machine remise à zéro, drapeau d'arrêt de la capture levé immédiatement, image d'aperçu effacée si elle appartient à la tentative, puis teardown asynchrone jetonné (`teardown_camera(Some(attempt))`, caméra + Room sous un seul verrou). Une fermeture pendant une publication ne peut plus attendre la boucle ni retirer une capture plus récente. `CameraPublish{attempt,session}` vérifie le couple à l'entrée et **après** `publish_track` (borné à 10 s) via `CameraMachine::settle_publish(attempt, session, génération, caméra_présente)` : toute piste qui aboutit après arrêt/remplacement/départ est retirée ; un échec réseau revient en `ready` avec erreur, retentable. `CameraDevices` fournit une énumération dédiée (l'échec audio ne masque plus les caméras). Images : `Control::revision()` (crate partagée, aucune règle Tauri changée) est relu avant/après `process` et avant l'envoi, dans la branche effets **et** sans effets ; une frame calculée pendant une reconfiguration est retenue. Le filtre `is_bootstrap_frame` est **supprimé** : vérification faite que `sion-video` n'émet aucune frame artificielle (uniquement des images décodées, `crates/sion-video/src/camera.rs`), donc un plan réel sombre ne bloque plus la préparation et aucune image figée ne subsiste. **UI** : nouveau `ui/camera_preview.rs`, bouton caméra avec infobulle (`camera.start`/`camera.stop`), modale 460 px / contenue à 760×620, image I420→RGBA convertie hors fil GPUI sur une tâche bornée dédupliquée par `PreviewFrame::seq`, jamais dans `videos` ; texte « Cet aperçu reste privé… », attente / aucune caméra / erreur + « Reprendre l'aperçu », sélecteur async qui mémorise `camera_device`, Activer seulement en `Ready` et une fois, mode publié « Terminer » sans arrêt, second clic bouton = couper, voile/croix/Échap/Annuler avec `blocking_overlay`, Tab piégé sans activation par défaut, changement de salon libère et ferme, `camera_effects_slot()` vide prêt pour L5 (aucun bouton mort). TDD : test déterministe `un_resultat_reseau_tardif_ne_survit_pas_a_un_arret_un_remplacement_ou_un_depart` sur la machine et les jetons réellement utilisés par `camera_publish` (arrêt, remplacement, départ + contrôle positif) ; test `une_reconfiguration_invalide_la_frame_en_cours` sur `Control::revision()` (vraie crate partagée) ; tests `frame_decision`/instrumentation `seq` mis à jour. Preuves : `--check` rc 0, **0 avertissement** `sion-gpui`/`sion-matrix`/`sion-video` ; `--test -- --test-threads=1` **412 passed / 0 failed / 5 ignored** (12,24 s) ; `--build-only` rc 0, binaire **15:46:08**, 298 977 600 o, sha256 `c263f57c9e63a9a99d36285a8a55eae37ce4c67bd0f5db6cafc1980d2a846521`, aucun `.rs` plus récent ; traductions **1222 clés** FR/EN ; `check-gpui-camera.py` sous `run-gpui-headless.py`, scénarios `parity-camera` **et** `-en`, **EXIT 0**, clics réels : Activer cliqué en préparation → **0 activation**, aperçu peint (pixels > 60), sélecteur → préférence mémorisée + nouveau jeton, Activer → **1** activation puis mode publié, « Terminer » → caméra conservée, `stops=0`, second clic bouton → coupure, Annuler puis Échap → `stops` 2/3 et phase `idle`, capture 460 px à 1440×900 et modale entière à **760×620**, 0 `[panic]`, 0 `could not find asset`. Journal rouge conservé : première passe graphique `red-graphical-1.log` (la modale ne s'ouvrait pas : le bloc aperçu de `voice_action` court-circuitait les actions caméra) puis `red-graphical-2.log` (mode publié non peint au bon instant), corrigés ; traces dans `sion-gpui/artifacts/camera-l2/`. Limites : Xvfb/Lavapipe ; la publication et les trames sont **simulées par la fixture** (aucune webcam, aucun compte, aucun appel) — le chemin moteur réel est couvert par la machine et la lecture, pas par un pair ; `camera.rs` reste à valider sur webcam réelle et le rejet anti-race `revision` est unitaire/statique, non rejoué avec deux configurations concurrentes sous charge. Instance utilisateur PID 1921524 (13:11:09) jamais touchée. Suite : L3 (tuiles/noms/présence), L4 (options/qualité), L5 (panneau d'effets via `camera_effects_slot`).

**Ajout boards, lot 4 : plus d'action Analyser, pied séparé, son de 20 s pile accepté — 18 novembre 12:55.** Demande utilisateur : « Toujours le bouton analyser ? Le texte est collé au bouton … j'ai pris la valeur max permis par les sélecteurs et je suis bloqué » (captures 12:07–12:08 : champ + Analyser collé au pied, barre de téléchargement au contact d'Annuler, découpeur à 20,0 s / 20 s max refusé à l'envoi). **Cause du refus reproduite** : `clip_range` accepte 0–20 s pile et le garde GPUI tolérait `<= 20_100`, mais `publish_import` relisait la durée du **conteneur** (`probe` → `input.duration()`) et la transmettait brute à `ajouter_son_dans`, qui refuse `> DUREE_MAX_SON_MS` (20 000) — « Son trop long (max 20s) ». Une coupe Opus de 20 000 ms mesure **20 006 ms** d'enveloppe (pre-skip ; déjà documenté par `crates/sion-video/src/audio.rs` : 1 234 → 1 241 ms, 4 000 → 4 007). Test rouge d'abord (`imports::tests::a_twenty_second_sound_is_published_with_its_audible_duration`) : vraie conversion WAV 30 s → Opus 20 000 ms, ancienne règle de production remise temporairement dans `sound_publish_duration` → `durée transmise : 20006 ms` (échec), puis vert. Correctif : `imports.rs::audible_duration_ms` compte les samples **décodés** via `decode_audio` (48 kHz mono, PCM rendu au callback donc jamais gardé, borne 21 s, fin réelle) ; `sound_publish_duration` exige `0 < durée <= 20 000` et `publish_import` transmet cette valeur au cœur. Le mème garde sa mesure de conteneur (`10_100`), la politique `sion-matrix` est inchangée. Test vert : 20 000 ms pile et source déplacée (2,5 s) → 20 000, court (3 s) → 3 000, 21 s → refusé ; l'assertion d'enveloppe `20 000..20 100` reste dans le test pour documenter la reproduction. **UI** : bouton `Analyser` retiré de `render_board_url_card` (champ seul, pleine largeur) ; Entrée dans le champ URL exécute `ImportUrlDownload` (même chemin que le bouton, `ui/dialogs.rs` champ + `submit_form`), donc une sonde, les gardes 40 Mo / plage > 5 min et un seul job, jamais de publication ; `Télécharger` garde tout. Vidéo : action secondaire **« Choisir la qualité… »** (`gpui.importChooseQuality` FR/EN, 1211 clés) dans une zone options bordée sous le champ, qui sonde seule (`ImportUrlAnalyze`, sans intention) et peint les formats ; sans choix, `Info::preferred` comme avant, y compris quand une plage est obligatoire. Aucun libellé « Analyser » renommé pour le son. **Pied** : carte `flex/flex_col/max_h(viewport−32)`, corps `flex_1/min_h_0/overflow_y_scroll`, espaceur `flex_shrink_0` de **14 px**, pied `flex_shrink_0` ; le `max_h(viewport−76)` qui rognait la fin est supprimé ; sondes `board-url-body` et `board-url-footer`. Preuves : `--check` rc 0, **0 avertissement** `sion-gpui`/`sion-matrix`/`sion-video` ; `--test -- --test-threads=1` **392 passed / 0 failed / 5 ignored** (11,61 s) ; `--build-only` rc 0, binaire **12:28:16**, 298 549 576 o, sha256 `a51dec566f6f25feb73c26c64d1bac0a483be8c028c65f90f87e1a67a60f5221c`, aucun `.rs` plus récent ; traductions **1211 clés** ; `check-gpui-imports.py` sous `run-gpui-headless.py` **10/10 scénarios, EXIT 0, 25 lignes `OK`**, 0 `[panic]`. Le harnais mesure désormais à chaque ouverture de carte : absence de `board-url-analyze`, champ à la largeur du corps (≥ corps − 8 px), `footer.top − body.bottom` **dans [11,5 ; 16,5] px**, pied à 19–22 px du bas de la carte ; état plage à **760×620** (capture `import-url-range-small.png`) : carte dans la fenêtre, pied entier, séparation conservée ; Entrée = Télécharger vérifié sur `http://a/long` (sonde, info, plage obligatoire, **aucun** téléchargement, aucune intention) ; `Choisir la qualité…` sur `http://a/video` (mème) : formats peints, aucun téléchargement, aucune intention ; `missing` sonde désormais après installation par le geste du pied (aucun téléchargement) ; annulation lente, échec/nouvel essai et annulation de sonde inchangés. Deux fragilités de harnais corrigées sans relâcher d'assertion : `draft()` réessaie sur JSON partiel (écriture pendant la peinture) et `to_url_card()` n'exige le champ que lorsqu'il est peint (sans yt-dlp la carte ne montre que l'installation). Captures regardées : `import-url-installed.png` (champ pleine largeur, aucun Analyser, pied séparé), `import-url-formats.png` (zone options bordée, 1080p sélectionné), `import-url-progress.png` (barre nette au-dessus du pied), `import-url-range-small.png` (760×620), `parity-import-url-missing.png`. Limites : Xvfb/Lavapipe, fixture yt-dlp hors ligne, aucun envoi Matrix ; la durée audible est prouvée par test unitaire avec vraie conversion, pas par une publication réelle (l'aperçu GUI simule le backend) ; le chemin « original conservé » (≤ 20 s/≤ 1 Mio) passe par la même mesure mais n'est pas rejoué avec un original à padding (MP3) — la règle est la même fonction. Instance utilisateur PID 1535639 (12:05) jamais touchée.

**Ajout boards, lot 3 : « Télécharger » en un clic, l'analyse n'est plus un passage obligé — 18 novembre 11:47.** Demande utilisateur : « au moment du lien on clique sur télécharger le fichier sans être obligé de faire l'analyse ». `imports.rs` porte `UrlDownloadIntent { job, url }`, **distinct** d'`ImportPending` (Envoyer/Tester), consommé une seule fois par `ImportDraft::take_download_intent(job, url)` : une autre sonde ne le reprend pas, une adresse changée non plus, et `clear_prepared`/`prepare_url_probe`/l'échec l'effacent. `board_import.rs` : `import_url_download` sans `info` valide l'adresse HTTP(S) et `installed == Some(true)`, remet titre/durée/formats/plage à zéro, écrit l'intention **avant** `dispatch` puis lance `BoardUrlStep::Probe` en phase `Analyzing` ; la branche `Info` consomme l'intention et appelle `start_url_download(&info, surface = false, cx)`. Ce chemin est le **seul** départ de téléchargement, partagé avec le clic analysé (`surface = true`) : mêmes gardes 40 Mo audio / plage > 5 min et même `Info::preferred` qu'après Analyse (1080p dans la fixture mème) ; un refus automatique est silencieux car la carte affiche déjà la raison et les champs. `can_download` s'ouvre donc sans analyse (URL non vide, yt-dlp détecté, pas occupé) ; le pied affiche `extAudio.analyzing` pendant la sonde puis `Téléchargement…`, sans barre ni pourcentage fictif (`progress = None` en `Analyzing`). `Analyser` et Entrée dans le champ URL restent l'option de consultation : aucune intention écrite, aucun téléchargement. Une adresse corrigée efface l'erreur de sonde (`overlay.error` entre dans la condition « périmé »). Origine lien et payload inchangés : après adoption, `origin = link` avec titre/adresse, `draft.url = None`, seule la copie stagée part à la préparation. TDD : test pur `a_one_click_download_continues_only_its_own_probe_once` écrit d'abord — RED observé (E0422/E0599, API absente, exit 101) puis vert. Preuves : `--check` **0** avertissement `sion-gpui`/`sion-matrix`/`sion-video` ; `--test -- --test-threads=1` **391 passed / 0 failed / 5 ignored** (11,65 s, arbre final) ; `--build-only` rc 0, binaire **11:20:46**, 298 533 248 o, sha256 `c68d02e292e8ab5a2b80026cbe8f246fe9ca60571282c208a0491040c045a8e8`, aucun `.rs` plus récent ; `check-gpui-imports.py` sous `run-gpui-headless.py` **10/10 scénarios, EXIT 0, 25 lignes `OK`**, dont le nouveau parcours : clic Télécharger sur `http://a/delayed-probe` sans Analyser → phase `analyzing` avec intention corrélée au job et à l'adresse, **aucune** sonde `board-url-progress` peinte, capture `import-url-oneclick-probe.png` regardée (« Analyse… » sur le bouton Analyser **et** le pied), puis source `.m4a` stagée, une seule sonde et **un** téléchargement dans le journal, origine lien conservée ; mème `http://a/oneclick` → défaut `height<=1080` dans les arguments yt-dlp, `.mp4` stagé ; `huge-audio` et `long` cliqués **directement** → info affichée, garde 40 Mo / plage obligatoire, aucun téléchargement et intention consommée ; `http://a/failure` → erreur visible, aucun média, intention effacée, puis `http://a/retry` télécharge (sonde + un téléchargement) ; annulation pendant `delayed-probe` → retour carte fichier, 6 s d'attente, aucune source ni téléchargement tardif ; analyse manuelle (mème et scénario « absent ») → aucun téléchargement, aucune intention. Traductions **1210 clés** FR/EN (aucun libellé nouveau, `extAudio.analyzing` réutilisé). Limites : Xvfb/Lavapipe, fixture yt-dlp hors ligne, aucun envoi Matrix ; la « portée périmée » (changement de compte/board pendant la sonde) est prouvée par la garde `import_scope_valid` relue dans `start_url_download`, pas par un scénario graphique ; l'échec de sonde n'est injecté que par `http://a/failure`. Instance utilisateur PID 143155 (09:03:16) jamais touchée.

**Ajout boards, lot 2 : un seul clic sur Envoyer prépare et publie, « Tester chez moi » reste local — 18 novembre 10:40.** Constat utilisateur : « quand je clique sur Envoyer, j'ai un premier message extrait prêt et le second envoi ». Cause lue : `board_import.rs` remplaçait `Préparer l'extrait` par `Envoyer` dès que `prepared_key` existait, affichait `gpui.importReady` (« Extrait prêt · N s »), et `publish_board_import` exigeait un clip déjà préparé ; `dialogs.rs::submit_form` rejouait le même aiguillage clavier ; il fallait donc deux gestes. Tauri (`SoundboardUploadModal.tsx:130-161`, `MemeboardPanel.tsx:613-647`) prépare sous le clic Envoyer, ferme après la réponse, et « Tester chez moi » prépare/réutilise puis lit sans publier. Livré : `imports.rs` porte `ImportIntent` (`None`/`Send`/`Test`) et `ImportPending { intent, job, fingerprint }` ; `import_fingerprint(meme, source_staged, url, {start,end})` arrondit au millième et couvre type + source + plage ; `import_fields_fingerprint` relit l'écho `import_fields` du backend avec la même règle ; `take_pending(job)` ne consomme l'intention que pour son job. `board_import.rs` : `send_board_import` valide source/plage/nom/gain (`import_form_valid`), réutilise un clip **dont l'empreinte égale la sélection** (`prepared_clip_matches`), sinon `dispatch_import_stage("prepare", Some((intent, fingerprint)))` écrit l'intention **avant** l'envoi et `apply_import_preview` ne reprend que si `draft.job == id`, que l'empreinte échouée égale la sélection courante et que l'intention correspond — puis publie (`Send`) ou écoute en local (`Test`) une seule fois. Un résultat périmé est supprimé (`discard_import_preview`) sans toucher au brouillon ; une préparation en échec efface l'intention (`import_failed`) ; une publication en échec garde modale et clip (le clip n'est plus réutilisable si la sélection a changé). Pied : `Annuler` + `Envoyer` (son), `Annuler` + `Tester chez moi` + `Envoyer` (mème, Tester toujours au pied) ; Envoyer affiche `importPreparing` puis `importPublishing` (libellés inactifs distincts, `can_send` remplace `can_publish`) ; `Annuler` est inerte pendant `Publishing` (une publication partie ne se promet pas annulable) et ferme/annule pendant la préparation. `Préparer l'extrait` n'existe plus qu'en **aperçu** (`#[cfg(debug_assertions)] && preview_mode`, id `prepare-import` conservé pour le découpeur, l'invalidation et S4) : jamais rendu au binaire utilisateur. `gpui.importReady` retiré (capture « ready » sans mention) ; la vignette mème reste seule. Clavier (`dialogs.rs`) : Entrée sur la carte fichier = même envoi en un clic, Entrée sur la carte lien = `ImportUrlAnalyze`, jamais une publication. TDD : deux tests purs écrits d'abord (`an_import_fingerprint_covers_kind_source_and_millisecond_range`, `an_import_intent_is_single_use_and_correlated_with_its_job`) — RED observé (API absente, 20 erreurs de compilation) puis verts ; le harnais a servi de RED d'intégration et a révélé un vrai défaut : l'intention était écrite **après** `dispatch_import_stage`, donc l'aperçu synchrone publiait sans elle (`Envoi préparé non raccordé`) — corrigé en la passant avec la requête. Preuves : `--check` **0** avertissement `sion-gpui`/`sion-matrix`/`sion-video` ; `--test -- --test-threads=1` **390 passed / 0 failed / 5 ignored** (12,25 s, rejoué sur l'arbre final) ; `--build-only` rc 0, binaire **10:47:07**, 298 511 056 o, sha256 `88061bf803ee5235ac4eda9668b8943d4016976c40d0a88d69850dd5b3ae6ff7` (le build de 10:36:28, sha `a670105d…`, portait le même code et a servi aux rejeux intermédiaires), aucun `.rs` plus récent ; `check-gpui-imports.py` sous `run-gpui-headless.py` sur ce binaire final **10/10 scénarios, EXIT 0, 22 lignes `OK`**, dont le nouveau parcours : un clic Envoyer avec plage invalide n'écrit ni clip ni payload, puis un **seul** clic produit exactement un payload et la fermeture (`mtime` du payload inchangé 1,2 s après, aucune seconde action) ; mème : `Tester` écrit `import-listen`, **aucun** `preview-import-publish.json`, prépare le clip, puis `Envoyer` réutilise ce clip (même action `import-listen`, aucune nouvelle préparation) ; découpeur FR/EN : préparation technique, glisser qui supprime le clip périmé, puis Envoyer repart d'une préparation et publie la sélection visible ; traductions **1210 clés** FR/EN ; 0 `[panic]` dans les journaux. Deux fragilités de harnais révélées et corrigées sans relâcher d'assertion : le fond « repos » du survol est lu pointeur écarté (`f.point(8,8)`, un geste précédent laissait le pointeur sur le bouton et les deux fonds étaient identiques), et `empty_first_page` attend une frame stable des deux actions d'origine avant de conclure à une absence (une frame partielle faisait passer l'absence pour une preuve). Limites : Xvfb/Lavapipe, la publication est le payload d'aperçu (aucun envoi Matrix réel) ; les échecs de préparation/envoi ne sont pas injectés par le harnais — la reprise sans encodage et la conservation du clip sur échec sont prouvées par lecture (`import_failed` ne touche ni `prepared_key` ni les fichiers) ; profil release non reconstruit ; `measure-gpui-resources.py` (S4) non rejoué : son clic `prepare-import` reste servi par la voie debug d'aperçu, non cassée par lecture (id et rendu inchangés, désormais gaté aperçu). Instance utilisateur PID 143155 jamais touchée.

**Ajout boards : origine affichée séparée du mode technique, première page Tauri, survol des actions — 18 novembre 10:10.** Constat utilisateur : après un téléchargement depuis un lien, la modale montrait « Depuis un fichier » actif **et** un second bouton « Choisir un fichier » avec le nom cache `…webm` ; à la réouverture, « Depuis un fichier » était déjà actif avec des champs vides. Cause lue dans le code : `BoardUrlOutcome::Source` appelait `apply_import_metadata` sans signal d'origine, et `board_import.rs::apply_import_metadata` déduisait la source de la présence de `metadata["url"]` — une origine d'analyse — puis forçait `draft.mode = File` en effaçant `url`/`title` pour un fichier téléchargé ; `pick-import-file` doublait l'action du bouton de mode. Livré : `imports.rs` porte `ImportOrigin` (vide/fichier/lien) + `origin_url`/`origin_title`, `BoardSource.url`, et le mode technique reste `File` avec `draft.url = None` après téléchargement (une seule source stagée au payload). `board_import.rs` : « Depuis un fichier » ouvre directement le sélecteur (`ImportStage("choose")`), « Depuis un lien » ouvre la carte, `pick-import-file` supprimé, aucun champ (nom/emoji/catégorie/bornes/découpeur) tant qu'aucune source n'est choisie, pied vide = Annuler + Envoyer désactivé (+ Tester mème désactivé), titre du lien et nom du fichier sur la ligne des actions avec infobulle `titre\nURL` (jamais le chemin cache), bouton Lien accentué après adoption. Annulation du sélecteur sans changement (fixture `SION_GPUI_TEST_IMPORT_CANCEL`), remplacement réel d'une copie stagée, nom saisi conservé. Survol : `board-url-download`/`prepare-import`/`publish-import` passent par `filled_control`/`import_filled_button` (assombrit l'accent au lieu de `p.high`) ; désactivés, sans survol ni clic ; `import_mode_button` aligné, découpeur déjà correct. Catégorie : saisie libre conservée, liste de suggestions déjà bornée par gpui-component (`min(50 % fenêtre, 450 px)` + défilement), aucun changement. Preuves : `--check` **0** avertissement `sion-gpui`/`sion-matrix`/`sion-video` ; `--test -- --test-threads=1` **388 passed / 0 failed / 5 ignored** (11,21 s) ; `--build-only` **rc 0**, binaire **09:53:37**, 298 453 120 o, sha256 `0254f9b2fe4dafa2131d72a433bf97190e3f3788657cc663f8d0343356aa5913`, aucun `.rs` plus récent ; `check-gpui-imports.py` sous `run-gpui-headless.py` **10 scénarios** (23 lignes `OK`, RC 0, 0 `[panic]`), dont `parity-import-sound(-en)`, `parity-import-meme`, `parity-import-cancel`, les deux découpeurs FR/EN et les quatre scénarios URL ; survols mesurés au pixel **3,76–3,87:1** (`prepare`, `publish`, `board-url-download`), bouton Lien et fichier de fonds différents après téléchargement, infobulles lues via `preview-import-origin.json`. Captures regardées : `import-soundboard-empty(-en).png`, `import-memeboard-empty.png`, `import-sound-empty-narrow.png` (760×620), `import-soundboard-local.png`, `import-url-origin-soundboard(-en).png`, `import-url-origin-memeboard.png`. Limites : Xvfb/Lavapipe, aucun envoi Matrix réel ; l'envoi en un clic et le « Tester chez moi » restent au lot 2 ; la liste de 30 catégories n'est pas exercée par la fixture mais son débordement est déjà borné par le composant. Instance utilisateur PID 143155 (09:03:16) jamais touchée.

**Import local : la copie stagée n'est plus abandonnée avant d'avoir été supprimée — 18 novembre 07:57.** Dernier chemin de cette classe fermé dans `sion-gpui/src/imports.rs`. Branche `choose` de `media_import` : après `stage_source` et `register`, l'échec de sonde faisait `forget(&staged)` **avant** `tokio::fs::remove_file`, dont l'échec était ignoré ; le `JoinError` de la sonde rendait aussi sans rollback local. Extraction `Backend::probe_registered_staged` (même site d'appel, comportement succès inchangé) : la sonde tourne en `spawn_blocking`, puis sur `Ok(Err)` **ou** `JoinError` la copie passe par `ImportTemps::discard_owned(folder, path)` dans un second `spawn_blocking` — suppression d'abord, `forget` seulement si le chemin a réellement disparu, `PermissionDenied` conservé au registre pour la fermeture, `NotFound` certain relâché ; l'erreur rendue reste celle de la sonde. Appels frères vérifiés : `discard_work` (`imports.rs:1389`) et `discard_import` (`:1611`) oublient déjà **après** succès, aucun autre `forget` de cette classe. Test déterministe orienté branche `imports::tests::a_failed_probe_keeps_the_staged_copy_owned_until_removal_succeeds` : faux MP4 (`moov atom not found`) + dossier `0555` → l'erreur est celle de la sonde, la copie reste sur disque **et** dans le registre, puis `close_import_temps()` après `0755` rend **1** et la supprime ; sentinelle non enregistrée et original intacts. Rouge observé sur l'ancien ordre remis dans le helper (`une suppression refusée garde la copie dans le registre`, `close` aurait rendu 0), vert après. Preuves : `--check` **0** (0 avertissement `sion-gpui`/`sion-matrix`/`sion-video`), `--test -- --test-threads=1` **388 passed / 5 ignored** en 10,58 s, `--build-only` **rc 0**, binaire **07:57:24**, 298 462 784 o, sha256 `368453704785b14e2b36ebd22747b94028b5a54402a9dab0fa9c2f01287fc80a` ; `check-gpui-imports.py` sous `run-gpui-headless.py` **8/8 scénarios** (16 lignes `OK`, 0 `[panic]`). Journaux : `sion-gpui/artifacts/qualite-2026-11-18-import-probe/`. Aucune source `.rs` plus récente que le binaire. La passe graphique complète reste celle du **07:19:42**, sha256 `f63fb262…` (136 `OK`, 0 `FAIL`, ≈ 1120 s), non rejouée pour cette retouche locale. Boîte de dialogue native (rfd/portail) **non couverte** : le test appelle la branche après le choix, sur profil jetable ; échec de suppression simulé par permissions POSIX, Windows natif (verrous antivirus/indexeur) et quit pendant un téléchargement URL non rejoués.

**Revue des imports : la responsabilité suit la suppression, jamais l'ordre du code — 18 novembre 07:43.** Finding de revue fermé dans `sion-gpui/src/imports.rs` : le rollback des cibles déjà promues (`media_import`) appelait `forget` **avant** `discard_import_file_sync` et ignorait son résultat — un clip promu dont la vignette ne pouvait pas être promue restait orphelin si sa suppression échouait ; `ImportTemps::register` retirait de même l'entrée avant l'effacement lors du croisement avec `close`. Les trois branches passent par `discard_owned` : suppression d'abord, `forget` seulement si le chemin a disparu ; sinon le chemin reste (ou est remis) au registre pour une fermeture ultérieure. `discard_import_file_sync`/`remove_import_directory` distinguent l'absence certaine (`symlink_metadata` → `NotFound`) d'un `PermissionDenied` — l'ancien `!path.exists()` après canonicalisation refusée pouvait relâcher un fichier présent, et un chemin déjà absent rendait `false` puis était ré-enregistré. `promote` inscrit déjà ses cibles sous verrou : le double `register` final est conservé car il porte le contrôle `closed` entre la dernière promotion et l'envoi de l'événement ; le retirer laisserait cette fenêtre sans contrôle. Aucun changement d'architecture, de harnais, ni de promesse de persistance après crash. Tests déterministes (rouge → vert) : `a_failed_rollback_keeps_promoted_files_owned` (1 au lieu de 3 avant correctif), `a_refused_late_register_keeps_ownership_when_discard_fails` (0 au lieu de 1), garde-fous `a_successful_rollback_releases_promoted_files` et `a_rollback_releases_a_file_already_absent` ; le premier passage complet a rougi sur `2 au lieu de 3` (ordre du `HashSet` : la vignette dérivée était déjà supprimée avec le clip, puis le chemin absent était ré-enregistré), ce qui a conduit au correctif d'absence établie. Preuves sur le binaire **07:19:42**, sha256 `f63fb26253925cbe08e912f794204620e6686420886438c92f98a333d05019a1`, 298 438 208 o, module `720e4337…` relinké 07:38:25, aucun `.rs` plus récent : `--check` rc 0 (0 avertissement) ; `--test -- --test-threads=1` rc 0, **387 passed / 5 ignored** ; `--build-only` rc 0 ; `verify-gpui-chat-appearance.sh` complet rc 0, **136 OK / 0 FAIL**, test final 387/5, 1212 clés, ≈ 1120 s, 0 `[panic]` ; `check-gpui-imports.py` **8/8** rc 0 ; S4 `close-import` **4/4** rc 0, `cache/imports` = sentinelle seule (32 o), `prepared_exists: false`, original et sentinelle intacts. Journaux : `sion-gpui/artifacts/qualite-2026-11-18-finale/`. Limites : Xvfb/Lavapipe, échecs de suppression simulés par permissions POSIX, Windows natif non rejoué, rétention en mémoire (pas de promesse après crash/SIGKILL), quit pendant un téléchargement URL en cours non rejoué ; chemin WM prouvé par lecture (même `Drop`). Reliquat identifié **hors bornes** (non corrigé à cette passe) : `media_import` branche `choose`, échec de sonde (`imports.rs:1096`), oublie la source stagée avant `tokio::fs::remove_file` dont le résultat est ignoré — même règle de propriété, à traiter dans un lot dédié ; **fermé le 18 novembre 07:57** (voir le point en tête). Prochain point : relancer l'instance sur le binaire 07:19:42.

**Fermeture pendant `prepare` : les sorties vivent dans un dossier de travail possédé — 18 novembre 06:55.** Finding §1.1 de `docs/revue-stabilisation-gpui.md` fermé. `media_import` (`imports.rs`) crée désormais `cache/imports/prepare-XXXX` avant le `spawn_blocking`, l'enregistre dans `ImportTemps` **avant la première écriture**, et y confine le téléchargement préparatoire, les `.part` natifs, le clip et la vignette ; plus aucune sortie n'est écrite à la racine du cache avant d'être possédée. Après conversion, chaque sortie est promue vers `cache/imports` par `ImportTemps::promote`, qui contrôle `closed`, renomme et enregistre **sous le même verrou** que `close` : une fermeture déjà commencée refuse la promotion, le dossier de travail (déjà possédé) est retiré par `close_import_temps`, et le worker libéré ne recrée rien. `close` compte les suppressions réussies et conserve la propriété d'un chemin qui résiste. Test déterministe `imports::tests::quitting_during_prepare_leaves_neither_output_nor_working_folder` (vraie orchestration + module natif, barrière après écriture, `close_import_temps` puis `events.close()` avant libération du worker) : rouge sur l'ancien code (`work == folder`, sortie à la racine) puis vert, avec un `.part` simulé et l'absence de `Completed` tardif. Findings §1.2/§1.3 : `discard_import` supprime d'abord et n'oublie qu'en cas de succès (`spawn_blocking`, reprises bornées, test `a_failed_discard_keeps_registry_ownership` simulant `PermissionDenied` par permissions POSIX) ; `SionApp::drop` arrête les lecteurs **avant** le nettoyage et `import_temp_paths()` lit aussi `previous_overlay` (mème en écoute). Windows natif non validé : seules les branches `PermissionDenied`/ordre sont simulées sous Linux. Preuves sur le binaire **06:56:21**, sha256 `966d1d0460dc7197b4b4c770f2d9ef9c9320306450c8ffabe85a2872b5843162` : `--check` 0 avertissement ; `--test -- --test-threads=1` **383 passed / 5 ignored** ; `--build-only` rc 0 ; `check-gpui-imports.py` **8/8** ; S4 `close-import` (4 conditions Ctrl+Q) rc 0, `cache/imports` = **sentinelle seule** (32 o), original et sentinelle identiques avant/après, aucun `[panic]` (`s4-p1-fermeture-prepare/`). Journaux : `sion-gpui/artifacts/qualite-2026-11-18/fermeture-prepare/`. Limites : quit au milieu d'un téléchargement URL non joué (le dossier partagé est exercé par le test URL normal) ; chemin WM non rejoué.

**Rétention des imports à la sortie (P1) et source orpheline après `probe` (P2) corrigées — 18 novembre 01:44.** P1 : quitter avec une modale d'ajout ouverte laissait la copie stagée (S4 : `source-preview.wav`, 400 044 o) parce que `SionApp::drop` ne fermait pas l'import et que les `Action::DiscardImport` partaient après `Backend::shutdown` / `events.close()`. Livré : `SionApp::drop` supprime **synchroniquement** les chemins exacts de `import_temp_paths()` par `imports::discard_import_file_sync` (confinement `local_import_file`, vignette `_apercu.webp/jpg` du même stem, `remove_file` avec deux reprises bornées sur `PermissionDenied` pour Windows), et `Backend::shutdown` ferme avant `events.close()` un registre `ImportTemps` des fichiers créés par cette instance ; un résultat tardif enregistré après la fermeture est supprimé au lieu d'être envoyé. Aucun balayage de `cache/imports`, aucun original, aucune sentinelle d'une autre instance touchés. P2 : `OwnedTemp` (RAII) est armé **avant** `std::fs::copy`/`rename` dans `stage_source`, la découpe audio et `adopt_video_source` (ex-`download_video_source`) et rendu seulement à `BoardSource` ; il couvre la source adoptée du chat et une copie partielle. Test ciblé `a_failed_video_probe_leaves_no_staged_source` : sonde en erreur sur un faux MP4 → aucun `source-*`, source adoptée supprimée. Preuves S4 sur le binaire **01:44:56** (même sha256 `283a4533cabc0c37c9f63b30f1455a52d13dd2477ad8d34218605c853406ed52` qu'à 01:26:49) : quatre conditions Ctrl+Q code 0 (modale fermée, modale ouverte, clip son préparé, clip mème + vignette) laissent **la sentinelle seule** (32 o) dans `cache/imports` ; l'`avant` identique laissait 400 044 o, puis source + `preview-clip.ogg`, puis source + `preview-clip.mp4` + `preview-clip_apercu.webp` (`s4-p1-avant/` / `s4-p1-apres/` sous `sion-gpui/artifacts/qualite-2026-11-18/`). Original (`drafts/original-sentinelle.wav`) et sentinelle gardent leur sha256 dans les huit passes ; aucun `[panic]`. Le chemin WM_DELETE_WINDOW a été tenté (`--quit-path window-manager`) mais l'application ignore `xdotool windowquit` sous Xvfb sans WM : le harnais refuse la sortie SIGTERM (-15), donc ce chemin reste prouvé par lecture (même `Drop`) et non graphiquement. `check-gpui-imports.py` → 8/8 scénarios ; `check-gpui-video-import.py` → 12/12 contrôles ; `run-gpui.sh --test -- --test-threads=1` → **380 passed, 0 failed, 5 ignored** ; `--check` → 0 avertissement. Limites : sentinelle et original créés par le harnais, aucun vrai sélecteur de fichiers ni publication ; Xvfb/Lavapipe.

**Découpeur audio : vérification intégrée rejouée, harnais corrigé, resize 760 px prouvé — 18 novembre.** La passe précédente s'était arrêtée sur `check-gpui-imports.py` avant d'être rejouée ; la suite complète passe maintenant **8/8 scénarios** (FR/EN) via `run-gpui-headless.py`, `EXIT=0` (`sion-gpui/artifacts/imports-nov8/logs/run-final.log`). Premier rejeu : `KeyError: 'board-import-dialog'` à `open_dialog()` (ligne 183), c'est-à-dire **après** l'attente qui avait vu la clé — une lecture unique de `preview-layout.json`, réécrit pendant la peinture. Origine mesurée par deux passes sonde sur `parity-import-meme` : modale enregistrée à **0,40 s**, **40/40** lectures immédiates présentes, **0** bascule sur 6 s, **aucun `[panic]`**, capture d'échec sans modale (frame non encore présentée) ; ce n'est donc pas un défaut produit. Correctif minimal du harnais, sans toucher aux assertions : `stable(name)` relit le rectangle jusqu'à deux lectures identiques (même discipline que `click`), utilisé par `open_dialog` (560 px) et `to_url_card` (500 px). Preuve du redimensionnement sur le binaire **23:29:18**, découpeur son FR **et** EN : fenêtre **1440×900** → **760×620**, modale **[101, 18, 558, 584]** (contenue, 101 px de chaque côté), pistes **518×80** à **[121, 355]** (vue d'ensemble) et **[121, 482]** (zoom), état **`start=0`, `end=20`, `readout "0:00.0–0:20.0 · 20.0 s / 20 s max"`, `peaks=ready`**, puis retour **1440×900** et modale **[441, 43, 558, 814]** recentrée ; captures `import-sound-trimmer-narrow(-en).png` en **760×620**. `run-gpui.sh --check` → **0 avertissement** `sion-gpui`/`sion-matrix`/`sion-video` ; `--test -- --test-threads=1` → **375 passed, 0 failed, 5 ignored** ; `--build-only` → rien à reconstruire, binaire inchangé ; `check-gpui-translations.py` → **1212 clés** ; aucun `.rs` plus récent que le binaire. Limites inchangées (Xvfb/Lavapipe, aucun périphérique audio : la préécoute est prouvée par son intention locale et l'absence d'encodage). Référence qualité : `docs/plan-qualite-gpui.md` §1.

**Ajout Soundboard, lot 3B : découpeur audio dans la modale, préécoute locale avant encodage — 17 novembre.** Constat : la modale son ne proposait que deux champs `Début`/`Fin` et un aller-retour « Préparer → Modifier l'extrait », sans forme d'onde ni audition avant encodage, alors que Tauri monte `AudioTrimmer` (deux pistes, zoom, poignées, curseur). Livré : `ui/audio_trim.rs` est déclaré (`mod audio_trim;`, **36** tests purs) et `render_sound_trimmer` (`ui/board_import.rs`) remplace, **pour le son uniquement**, les champs numériques et l'étape « Modifier l'extrait » par deux pistes de 80 px à la largeur de la modale (vue d'ensemble + zoom sélection ±10 s), une forme d'onde peinte au canvas depuis une enveloppe de pics calculée en **une passe bloquante** (`backend.runtime.spawn_blocking`, `Decoder::decode_audio` borné à la durée, 8 kHz, 2 canaux, `PeakEnvelope`), annulable et corrélée à la source (`import_trim_source` + `AtomicBool`), poignées de 10 px (calées entièrement dans la piste aux bords), corps glissable, clic de recentrage/curseur, readout « 0:15.0–0:20.0 · 5.0 s / 20 s max · ● … », boutons « ⇤ Fixer le début », « Fixer la fin ⇥ », « ▶ Lire (curseur) » / « ⏸ Pause », « ▶ Sélection », « Tester » et gain 0–3 au pas de 0,05. Une seule source de vérité : la région du `Trimmer` ; les champs `start`/`end` masqués sont resynchronisés à chaque geste, juste avant `ImportStage` et avant la publication (qui réécrit les bornes), et `apply_import_preview` rejette un clip préparé dont la plage ne correspond plus. Changer la sélection annule la préparation en cours et supprime le clip préparé ; la préécoute s'arrête sur changement de source/mode/URL, réinitialisation, publication, fermeture et déconnexion (`apply_import_metadata`, `set_import_mode`, `import_url_back`, `import_url_changed`, `reset_import_preview`, `cleanup_import_temps`, `finish_import_success`, `UiAction::Close`). L'original n'est jamais touché : seule la copie stagée est lue, la règle `keep_original` est inchangée. Routage de lecture vérifié dans `media.rs` avant usage : `play_short_audio` passe par `output()`, qui route vers le registre de rendu (référence AEC de l'appel) quand un rendu tourne et vers CPAL sinon — jamais le micro ni Matrix ; `play_clip` (qui supprime son fichier d'entrée) n'est pas utilisé et le gain n'est appliqué qu'une fois (`Stream::new(gain)`). Fixture : un vrai WAV de 25 s pour tous les scénarios son (le découpeur décode une vraie forme d'onde) et `SION_GPUI_TEST_IMPORT_AUDIO` fournit un WAV de 60 s au scénario ciblé ; la fixture applique `is_full_window`/`keep_original` par copie d'octets. Preuves : `check-gpui-imports.py` **8 scénarios verts** (FR/EN), dont `parity-import-sound-trimmer` et `-en` — sonde `board-sound-trimmer` visible, deux pistes, zoom présent sur 60 s et absent sur 25 s, clic zoom + « Fixer le début », glisser de la poignée gauche qui change `start`, le readout, les champs et le payload publié, préécoute locale (`preview-sound-audition.json` `{start,end,gain,source,local:true}`) **avant** préparation avec zéro clip encodé, Lire/Pause (preuve d'arrêt `pause`), Tester deux fois, gain 0,55 répercuté, préparation puis glisser qui supprime le clip périmé et l'action Envoyer, re-préparation/publication avec `start`/`end` = sélection, fenêtre 760×620 contenue et capture, original intact (SHA-256), source stagée et clip supprimés au succès ; branche URL son : source complète de 10 s conservée octet pour octet puis découpe 0→8,94 s publiée. `run-gpui.sh --check` → **0 avertissement** `sion-gpui`/`sion-matrix`/`sion-video` ; `--test -- --test-threads=1` → **375 passed, 0 failed, 5 ignored** (dont 36 `audio_trim`) ; `check-gpui-translations.py` → **1212 clés** ; aucun `[panic]` dans les journaux ; binaire `src-tauri/target/debug/sion-gpui` du **17 novembre 23:29:18** (à relancer). Limites : Xvfb/Lavapipe, aucun périphérique audio (la préécoute est prouvée par son intention locale et l'absence d'encodage, pas par un son capturé), aucun envoi Matrix ni GPU réel ; `keep_original` prouvé par les tests purs et la copie d'octets de la fixture, pas par l'encodeur natif en mode graphique ; pas de capture Tauri de la modale (lignes visuelles « à comparer ») ; « Tester » et « ▶ Sélection » partagent volontairement la même routine d'audition (le libellé Test reste l'affordance de volume de Tauri), et le curseur de gain à 100 % se place au tiers de la piste puisque l'échelle est 0–3, comme Tauri. Prochain lot : 4 (découpeur mème), puis 6 (vérifications, `--imports-only`, captures Tauri).

**Salon vocal : anneau jaune et pastille emoji des sons Soundboard/Memeboard rétablis sur les avatars — 17 novembre.** Constat : GPUI publiait déjà `sion-soundboard`/`sion-memeboard` (`voice.rs`, `VoiceCommand::Sound/Meme`) et lisait ces topics dans `DataReceived`, mais `VoiceSnapshot` ne portait aucun état de lecture ; `navigation.rs::voice_avatar` ne peignait que l'anneau vert, le micro et l'AFK, et la liste déployée avait son propre avatar sans badge. Tauri (`UserAvatar.tsx:26-34,84-107`, `ChannelItem.tsx:368-410`) peint un anneau **jaune** (`var(--color-yellow)`) prioritaire sur le vert et une pastille ronde de 60 % de l'avatar (24 px → 14 px, rail 20 px → 12 px, survol 36 px → 22 px) avec l'emoji du son ou 🎬, bordée de jaune, fond `surface-container-low`. Livré : `VoiceSnapshot::sound_badges` (identité LiveKit, emoji, échéance `Instant`) avec helpers purs `sane_badge_ms` (0/absente → 3 s, plafond 60 s), `apply_sound_badge` (échéance monotone, jamais raccourcie ; l'emoji suit le dernier son), `expire_sound_badge` et `badge_emoji_at` (id Matrix réduit, suffixe d'appareil accepté, badge le plus long gagne, jamais un badge échu) ; `VoiceSnapshot::sound_emoji` ne lit que le salon dont la session LiveKit est réellement connectée. Règles Tauri reprises : badge de **son distant dès la réception** (avant la garde de sourdine, paquet sans `mxc`/emoji ignoré comme `SoundboardPayload`), **extension après une lecture acceptée** (sourdine ou Soundboard coupé : pas d'extension), **mème distant seulement après les gardes** (`memeboard_enabled`, pas AFK, anti-rafale, `mxc://`, réservation et lecture valides), **badge local après envoi réussi uniquement** (LiveKit ne renvoie pas le paquet ; hors appel, `own_identity` est nul, donc pas de pastille), mème plafonné à 10 s. Expiration : une tâche Tokio bornée par badge, réveil à l'échéance, relecture sous verrou (un son plus long réarme), sortie si le badge disparaît ou si la génération change ; `reset_sound_badges` vide l'état au join et à la déconnexion, donc aucun badge ne survit ni ne ressuscite. UI : `voice_avatar` porte l'anneau jaune prioritaire, la pastille et le masquage du badge micro/AFK (priorité `sound > afk > muted` de Tauri), réutilisé par le rail compact (`desktop.rs`), la carte de survol 36 px et la liste déployée (`voice_roster`, 24 px) ; `Palette` gagne `yellow` (thème dark/light/AMOLED et jetons personnalisés). Preuves : `run-gpui.sh --check` → **0 avertissement** (sion-gpui/sion-matrix/sion-video) ; `--test -- --test-threads=1` → **369 passed, 0 failed, 5 ignored** (état d'avant les deux derniers garde-fous de réception, puis `voice::tests` **26 passed** et `--check` vert après ceux-ci) ; nouveau `check-gpui-voice-badges.py` (`--voice-badges-only`, aussi dans la suite par défaut) sur le binaire **23:01:04** : scénario déployé (pastille Camille **14×14** dans [97,375], anneau jaune alors qu'elle parle, badge micro de Lou intact, pastille dans sa rangée et pas sur la suivante), extinction par `preview-voice-command.json` puis **anneau vert** de retour et plus aucune pastille, réarmement et retour du 🎬 d'Alex ; scénario sans badge (vert seul) ; scénario rail compact (pastille **12×12** dans [30,238], salon suivant non recouvert) et survol (**22×22** dans la carte, anneau jaune), captures `sion-gpui/artifacts/voice-badges/` ; non-régression `check-gpui-controls.py` **5 scénarios verts** (éditeurs son/mème, rail et menu du participant, droits admin, raccourcis), aucun `[panic]`. **Non prouvé** : un vrai appel entre deux comptes (chemin distant de bout en bout, échéance réelle, AFK réel) ; l'écho local n'est vérifié que par les tests purs et la fixture. Durée du son : mesurée par `media::play_clip` sur le PCM réellement admis (`Result<Option<u64>>`, arrondi depuis les trames stéréo 48 kHz, `None` si rien n'a été mis en lecture), la sonde du conteneur a été retirée de `play_sound` ; le plafond de décodage reste 20 s et le mème garde son propre plafond de 10 s. La durée est déclarée quand le clip est accepté en lecture (décodé et confié au thread de sortie), pas à la fin : un périphérique indisponible n'est donc découvert qu'après, par `Event::Failed`.

**Ajout Soundboard/Memeboard, lot 2/6 : panneau URL partagé, et clôture du faux échec vidéo — 17 novembre.** Livré par le lot : détection/installation de yt-dlp réutilisée du chat (`chat_video::detect`, `tools::install_ytdlp`), analyse `--dump-json` avec titre, durée, résolutions/tailles et estimation audio (`video_import_formats::resume` renvoie `audio_size`), plage de téléchargement obligatoire au-delà de 5 min, Entrée = Analyser (jamais Préparer), progression 0–100 et annulation réelle (yt-dlp tué, `.part` supprimé), modes **Depuis un fichier / Depuis un lien** exclusifs avec carte URL de 500 px, et garde **40 Mio** sur le son (`SOUND_URL_MAX_BYTES`, estimation avant téléchargement puis `--max-filesize 40M` sur le fichier). Aucun `--download-sections` : le média long est téléchargé **entier** puis découpé localement par `sion-video` (`download_audio_source`). Diagnostic du scénario vidéo qui échouait (`Champ vidéo non mis à jour : video-url`, deux passes) : instrumenté, au moment de l'échec le champ contenait **exactement** `https://sion.test/delayed-probe`, `focus.url=true`, `changes=79` (toutes les frappes reçues), `request=None`, phase `idle` ; le traitement des 32 caractères prend ~8,45 s (une trame par frappe, ~2,3 trames/s sous Lavapipe) et le délai fixe de 8 s expirait juste avant. Les échecs `Contrôle instable` sur `video-download`/`video-url` venaient de `preview-layout.json`, réécrit **pendant** la peinture : `video-import-dialog` est enregistré en dernier, donc une lecture qui l'exige avec un contrôle plus tôt tombe presque toujours au milieu d'une trame. Sonde corrélée : **44/80** échantillons sans rectangle vidéo alors que `video_import` est non nul, `ready=true`, le champ URL focalisé, et que le fichier passe de 45 à 75 clés dans la même trame — **rect volatil, pas fermeture réelle**. Correctifs du harnais, sans toucher aux assertions : clic vérifié par son **effet réel** (état relu, recliqué si absent), saisie sans recliquer un champ déjà focalisé et attente de la valeur exacte jusqu'à 15 s (4 tentatives). Le scénario de sonde annulée est renforcé : la sonde doit avoir démarré (appel `--dump-json` dans le journal + pid vivant), le changement d'un caractère d'URL doit l'annuler (`request=None`), le processus doit disparaître, et **5,2 s après le début** (délai de la fixture porté à 5 s) aucun résultat ne doit revenir (`late_results` inchangé, `info`/`error` nuls, URL intacte) ; une vraie analyse du chat réussit ensuite. Preuves : `check-gpui-video-import.py` **FR et EN** vert (`probe_cancel` inclus, capture `probe-cancelled.png` : `…/delayed-probex`, aucun titre/erreur) ; `check-gpui-imports.py` **6 scénarios verts** (son/mème, URL son FR+EN, URL mème, yt-dlp absent), garde 40 Mo (estimation 50 000 000 > 40 Mio, bouton inerte, aucune source stagée) et plage > 5 min prouvée par le journal yt-dlp (`http://a/long` téléchargé avec `--max-filesize 40M`, sans `--download-sections`) puis source `.ogg` stagée de 9,5–10,5 s ; `check-gpui-composer.py` FR+EN et `check-gpui-memes.py` (4 cas X11) verts ; traductions **1199 clés** FR/EN ; `run-gpui.sh --check` → **0 avertissement** `sion-gpui`/`sion-matrix`/`sion-video` ; `--test -- --test-threads=1` → **328 passed, 0 failed, 5 ignored** ; `video_import_formats` (fichier partagé Tauri) **7 passed** côté GPUI et **7 passed** côté `sion-client` ; binaire `src-tauri/target/debug/sion-gpui` du **17 novembre 21:12:38** (à relancer). Limites : harnais sous Xvfb/Lavapipe, aucun GPU réel, Wayland, réseau ni envoi Matrix ; la garde 40 Mo n'est prouvée que par l'estimation avant téléchargement (la fixture ne produit jamais un fichier > 40 Mio, le refus par `--max-filesize` n'est donc pas exercé) ; le scénario vidéo EN ne couvre que les formats (la branche FR exécute l'annulation de sonde) ; les lignes visuelles Tauri restent non prouvées faute de capture de référence.

**Ajout Soundboard/Memeboard, lot 1/6 : orchestration et staging — 17 novembre.** Constat dans l'audit `docs/parite-ajout-boards.md` : le formulaire d'ajout n'avait ni mode de source exclusif, ni copie stagée, ni plage de téléchargement distincte, la publication renvoyait `Null` (modale ouverte, second clic sur un fichier déjà supprimé) et l'encodage audio ignorait le jeton d'annulation. Livré : `imports.rs` porte un `ImportDraft` sérialisé dans `overlay.data["draft"]` (`mode`, `account`, `board`, `job`, `source_staged`, `source_name`, `source_size`, `source_mime`, `url`, `title`, `duration`, `download_range`, `clip_range`, `prepared_key`, `phase`, `progress`, `cancel`) ; les modes **Depuis un fichier / Depuis un lien** sont exclusifs et vident l'autre source ; le fichier choisi est copié en `cache/imports/source-<uuid>.<ext>` (0600) puis sondé, l'original n'est jamais touché ; les plages sont séparées (`clip_range` 0,3–20 s son / 0,5–10 s mème, `download_range` grossière bornée par la durée, la découpe devant rester dedans) ; un clip complet ≤ 20 s et ≤ 1 Mio garde ses octets et son mime au lieu d'être réencodé ; `encode_audio` reçoit `job.cancellation()` et la sortie partielle est supprimée sur échec/annulation ; la publication renvoie `{"import_published": true}`, `ui/mod.rs` ferme alors la modale, affiche « Son ajouté… » / « Mème ajouté… », supprime source stagée, clip et vignette, et un second clic est impossible ; l'édition d'un son/mème ferme aussi au succès (`edit_saved` sur `Null`). Noms : 60 (son) / 40 (mème), préremplissage 60/40, validation à la publication (mème vide → « meme ») ; saisie tronquée à la limite dans le champ. Textes : titres/limites Tauri (`soundboard.uploadTitle`, `soundboard.limits`, `memeboard.importTitle`, `memeboard.limits`), libellés d'emoji localisés et bouton ×, suggestions de catégories sans `kind == "voice"`, clés natives FR/EN ajoutées (`importInvalidRange`, `importClipTooShort`, `importClipOutsideDownloadRange`, `importAmbiguousSource`, `importSourceTooLarge`, `importNotVideo`, `importNameRequired`, `importNameTooLong`, `importPublishing`, `importPublishedSound/Meme`). Filtre de choix : audio (mp3/wav/ogg/opus/m4a/aac/flac/webm) pour le son, vidéo/GIF/WebP pour le mème, 30 Mo max avant copie. Nettoyage à la fermeture et à la déconnexion (`cleanup_import_temps`), jamais l'original. Preuves : 9 tests `imports` (dont `clip_ranges_respect_each_board_minimum_and_maximum`, `the_download_range_is_not_the_clip_range`, `keep_original_only_for_a_complete_small_short_clip`, `names_are_bounded_per_board_and_memes_default`, `staged_source_is_a_private_copy_and_the_original_is_kept`, les deux tests ffmpeg conservés et adaptés au staging) ; `run-gpui.sh --check` → **0 avertissement** `sion-gpui`/`sion-matrix`/`sion-video` ; `--test -- --test-threads=1` → **317 passed, 0 failed, 5 ignored** ; `check-gpui-translations.py` → **1185 clés** ; `check-gpui-imports.py` vert FR sur les deux scénarios (modes exclusifs, source stagée, titre/durée URL, plages refusées, préparation unique, Test, emoji/gain, publication qui ferme, nettoyage) ; `check-gpui-composer.py`, `check-gpui-video-import.py` et `check-gpui-memes.py` (4 cas X11) verts ; binaire `src-tauri/target/debug/sion-gpui` du **17 novembre 18:41:30** (à relancer). Limites : la plage de téléchargement n'a pas encore d'UI (lot 2), pas d'installation/analyse yt-dlp ni de progression (lot 2), pas de waveform/découpeur visuel (lots 3-4) ; la troncature de saisie est couverte par les tests purs, pas par une frappe X11 (instable sous Lavapipe) ; aucun envoi Matrix réel, seuls les payloads et fichiers du harnais.

**Aperçu d'épinglé et fil virtualisé : le rapport réel tient ses bornes, tableaux lisibles, plus de vide interne — 17 novembre.** Constat sur le rapport fourni par l'utilisateur (`sion-gpui/src/ui/pins/report-fixture.md` / `.html`, épinglé du 26 oct. 2026) : à 718×1150 l'aperçu mesurait **149 396 px** de haut pour une bulle peinte de **5 575 px** (pouce de barre à 28 px, molette sans fin) ; dans le fil, la même ligne faisait **6 973 px**, la bulle **1 200 px** de large dans un fil de **764 px**, avec **~2 782 px de vide sous le dernier bloc**. Causes prouvées par les sondes `record_bounds` : (1) les tableaux passaient par gpui-component, qui donne à chaque cellule `relative(longueur)` (150 = 15 000 %) — débordement de plusieurs milliers de pixels et hauteur intrinsèque gonflée ; (2) dans le fil, la bulle sans largeur imposée prenait sa largeur max-content (1 200 px, imposée par les blocs de code) alors que la hauteur de ligne avait été mesurée à 70 % du fil : le document peint (4 125 px) ne remplissait pas la bulle (6 907 px) ; (3) les sondes de barre (`scroll-view/total/max/offset/thumb-*`) n'étaient pas purgées entre frames, donc une lecture mêlait la zone de l'ancienne taille aux blocs de la nouvelle. Correctifs : `rich_text.rs::markdown_table` peint le tableau nativement, colonnes réparties selon le mot le plus long et la longueur du texte, plancher `min(0.72/colonnes, 0.22)` — l'ancien plancher de 6 % laissait ~9 px utiles et écrivait « Commit » une lettre par ligne ; `chat.rs` donne à la bulle `.max_w_full()` (elle ne dépasse plus son corps borné à 70 %) et purge `scroll-` avec les autres préfixes volatils ; `message-body-*` et `markdown-root-*` tracent le corps et le document pour comparer leurs hauteurs. La fixture ajoute le rapport au fil par l'op `thread` (`report: markdown|html`, ids distincts). Preuves sur le binaire final **17:01:20**, `check-gpui-pins.py` étendu : rapport MD **et** HTML, à **718×1150** et **1440×900**, dans l'aperçu **et** dans le fil. Aperçu : message 6 868 / 6 559 px (MD), 6 787 / 6 519 (HTML), `offset == max`, bas du message == bas de la zone (0 px), pouce à ±1 px du bas, **45-46 px** après le dernier bloc, 5 tableaux contenus et lisibles (mot peint ≥ 25 px dans la première colonne), 5 blocs de code non vides avec texte peint (6 608-6 712 px clairs) ; la clôture finale vide ne produit ni cadre ni sonde. Fil : ligne à la largeur du fil (602 / 764 px), bulle 384 / 497 px, document 8 368 / 6 295 px (MD), 8 308 / 6 275 (HTML), vide sous le texte **20 px**, message suivant collé à la ligne, dernier message à 20 px du bas de la liste ; avant/après à 1440×900 : bulle 1 200 px et vide 2 782 px → bulle 497 px et vide 20 px. Aucune clôture Markdown imbriquée n'a été « réparée » : la coupure du bloc de code externe par la clôture interne est le rendu CommonMark du texte fourni. `run-gpui.sh --check` → **0 avertissement** ; `--test -- --test-threads=1` → **312 passed, 0 failed, 5 ignored** ; contrôles pins (5 scénarios), chat, formatted FR/EN, chat-media (5), scroll-down FR/EN et large-room (3) verts. `check-gpui-formatted.py` relit désormais une frame portant les blocs (échec isolé sur une lecture entre purge et peinture, pas une régression de l'application).

**Dépôt de fichier et collage d'image avec Paramètres ou Compte ouvert — 17 novembre.** Constat : le panneau latéral ouvert, glisser-déposer une image dans le chat ne faisait rien et Ctrl+V sur une image collait `file:///…` au lieu de la joindre. Cause : quatre gardes prenaient toute `Overlay` pour une modale — `chat.rs::render_chat` `on_drop` (ligne 444), `chat.rs::drag_paths_move` (1706), `chat.rs::message_context_menu` (1321) et `composer_files.rs::paste_attachment` (384) — alors que Paramètres (`desktop.rs:539`, colonne de 280 px) et Compte (`dialogs.rs:18`, `mod.rs:5776-5783`, popover) sont rendus **à côté** du chat et le laissent utilisable chez Tauri. Correctif : `OverlayKind::blocks_chat()` (`mod.rs:220`, match exhaustif : seul `Page(p)` avec `p.settings_panel() || p.account_panel()` ne bloque pas) et `SionApp::blocking_overlay()` (`mod.rs:2754`), utilisés aux quatre sites ; les vraies modales (`Form`, `Image`, `Player`, pages modales, aperçus) gardent le blocage. Le focus ne bouge pas : `paste_attachment` exige toujours le focus du composeur, donc si un champ des Paramètres ou d'une modale l'a, l'événement continue vers ce champ. Preuves : test unitaire `mod.rs::overlay_blocking_tests` (les 17 pages classées à la main + `ChatVideo`, `MessagePreview`, deux `Form`, `Image` ; `Player` partage le bras modal du match exhaustif) ; `check-gpui-composer.py` (FR/EN) ouvre Paramètres (Ctrl+,) puis Compte, dépose une image par un vrai `FileDropEvent` au centre du chat, colle `image/png` et `text/uri-list file://` X11 : pièce jointe à chaque fois et composeur vide (aucun `file:///`), captures `settings-panel-attachment.png` / `account-panel-attachments.png` regardées ; Paramètres du salon ouvert, le dépôt est refusé et le collage reste dans le champ focalisé de la fenêtre. Non-régression verte : composer, chat-media (5 scénarios), settings FR/EN, account FR/EN. `--check` → 0 avertissement ; `--test -- --test-threads=1` → **312 passed, 0 failed, 5 ignored**. Binaire du lot : `15:40:58` (rebuild après les lots parallèles, aucun `.rs` plus récent).

**Paramètres : Général dans l'ordre Tauri, « Disposition avancée » repliée en bas d'Avancé, canal au démarrage illustré — 17 novembre.** L'onglet Général suivait Tauri mais finissait par les trois cartes de l'ancienne page Disposition ; il reprend désormais l'ordre de `SettingsPanel.tsx:439-611` : Apparence, Taille du texte (ajout GPUI, replacé juste sous Apparence), fonds, profil, puis la carte Langue → « Canal au démarrage » → « Rejoindre en vocal ». Cette dernière n'apparaît que si le salon choisi est vocal (`SettingsPanel.tsx:600`), condition déjà vraie côté GPUI et maintenant vérifiée par le harnais dans les deux sens. Les cartes Disposition / Modules / Taille des panneaux ne sont plus dans Général : `layout_settings.rs::layout_advanced_section` les replie tout en bas de l'onglet Avancé, derrière un en-tête à chevron fermé par défaut (`UiAction::DispositionAdvanced`, état de session `SionApp::disposition_advanced_open`, pas une préférence) et une phrase d'aide FR/EN qui rappelle les gestes souris (Ctrl+B, poignée `⠠⠿`, bords des panneaux, double-clic). La mise à 280 px remplace les boutons segmentés par trois sélecteurs déroulants comme « Langue » (« État du menu », « Côté du menu », « Barre des espaces »), chaque module tient sur une ligne (nom elliptique en 11 px, zone en 9 px, ↑ ↓ de 18 px, interrupteur 34×18) et les tailles alignent −, +, ↺ dans une colonne fixe de 26 px. Le champ « Canal au démarrage » n'est plus un `settings_select` : `appearance.rs::default_channel_field` ouvre une liste peinte à la racine (`render_default_channel_menu`, après le menu des membres) et donc jamais rognée par la colonne ; chaque entrée porte le logo du salon (`bare_tile`/`channel_icon`), une pastille colorée à l'initiale pour un vocal, un badge haut-parleur sur les vocaux et `#` pour un textuel sans logo, le nom en ellipse ; l'entrée « Aucun », le regroupement par espace quand tous les salons en ont un, la recherche au-delà de quinze salons, une hauteur bornée à 320 px avec barre de défilement et la valeur sélectionnée qui garde son logo complètent la surface. Les salons MP, espaces, soundboards et le salon d'administration sont exclus, comme la liste Tauri filtrée sur `!c.isDM`. Cinq clés natives FR/EN ajoutées (`gpui.dispositionAdvanced`, `dispositionAdvancedHint`, `dispositionMenuState`, `dispositionMenuSide`, `dispositionSpacesBar`). Preuves : `check-gpui-settings.py` FR **et** EN verts (ordre des sections par y croissants, « Disposition avancée » absente de Général, repliée puis dépliée en bas d'Avancé, trois cartes contenues à 280 px et auditées pendant le défilement, pastilles et badges vocaux non uniformes au pixel, « Aucun » présent, recherche absente à cinq salons, canal textuel mémorisé sans « Rejoindre en vocal » puis canal vocal avec la ligne et la préférence enregistrée, logo du champ peint) ; `check-gpui-disposition.py` FR/EN verts (sélecteurs, modules, tailles, reset, Échap, focus) ; `check-gpui-advanced.py` vert (section repliée/dépliée, fenêtre 950×650). Captures regardées : `settings-nov8/settings-channel-menu.png`, `settings-advanced-disposition-{menu,modules,sizes}.png`, `disposition/disposition-{fr,en}-{haut,bas}.png`. Traductions : **1175 clés** FR/EN. `run-gpui.sh --check` → **0 avertissement** `sion-gpui`/`sion-matrix`/`sion-video` ; `--test -- --test-threads=1` → **312 passed, 0 failed, 5 ignored** ; `--build-only` vert, binaire `src-tauri/target/debug/sion-gpui` du **17 novembre 15:49:53**. `check-gpui-controls.py` vert (raccourcis et modération intacts).

**Pastille d'ESPACE fantôme : le Soundboard caché du rail était additionné — 17 novembre.** Constat : « Le Noobistant » (`!78kroCmLxZ5pFBQUyo2cyo8toI7TOo35PmNufY9VLZU`) affichait **4** alors qu'aucun salon visible n'avait de pastille et que l'utilisateur venait d'écrire dans le salon actif Chihuahuatistant (`!YIT4…`). Preuve sur les données réelles en lecture seule : la hiérarchie de l'espace (`sion_hierarchies` du client Tauri, recoupée par les `m.space.child` du magasin local) contient cinq enfants — Limonadistant (`!SF5…`, vocal), Cucumbistant (`!ttCW…`, vocal), Chihuahuatistant (actif), **Soundboard (`!iuOM7JshMp77jLMrIC:sionchat.fr`, alias `#soundboard:sionchat.fr`, donc `is_soundboard`)**, et TEST (`!Kpmw…`, quitté, non publié). Le Soundboard est un `m.space.child` comme un autre mais `sidebar_rooms()` ne l'affiche jamais ; `unread::compter` additionnait pourtant `space.space_children` sans filtre. Son fil portait quatre messages de `@picsou` après le repère global (`last_seen_at` = **14:30:26**, mon dernier message — les deux messages de l'utilisateur visibles sur la capture, 14:25 et 14:30, concordent) : 14:43:52, 14:44:34, 14:45:38, 14:48:25 — le message de 14:47:45 a été supprimé à 14:47:55 et le suivant est arrivé à 14:49:22 ; la capture se situe donc entre 14:48:25 (quatrième vidéo) et 14:50:24 (message suivant dans le salon actif, qui aurait fait avancer le repère). Le magasin local porte aujourd'hui `num_unread: 6` pour ce salon. D'où « 4 » sans aucune pastille de salon visible. Règle Tauri (`useNonLusNavigation.ts:36-49`) : la somme d'un espace ne prend que les salons de `salonsDansEspace`, qui écarte `isSpace`, `isDM`, `isSoundboard` et `membership === "invite"` ; le marqueur de lecture y est **local** (`lastReadMessageId`, `sion-last-read`), Tauri ne lit pas `m.read`/`m.fully_read` du serveur pour soi — GPUI fait de même avec `preferences.read_markers`, rien à porter de ce côté. Correctif : `unread::compter` boucle sur les **salons publiés** (plus sur les fils, un fil orphelin ne crée plus de pastille), écarte espace/tableau sonore/invitation (les MP restent comptés pour la ligne des messages privés), et la somme d'espace utilise `compte_dans_espace()` — la même fonction que `sidebar_rooms()` dans `navigation.rs`, d'où pastille d'espace = somme des pastilles affichées. `mark_room_read` est aussi appelé à l'envoi (écrire vaut lecture, comme `markAsRead` de `MessageList.tsx`) : le repère n'attend plus l'écho du fil. Hypothèses écartées avec preuve : les événements d'état/appels/réactions ne sont pas des `Message` (le cœur ne publie que les messages affichables, `messages.rs::extraire`) et n'avancent ni le repère ni le compteur ; le repère du salon actif n'était pas bloqué (`!YIT4` = 14:54:15, dernier message reçu). Tests purs : 6 dans `unread` dont `a_hidden_soundboard_child_does_not_feed_the_space_badge` (capture exacte : Soundboard 4 messages, salon actif où je suis dernier, salon visible à 2 non-lus → espace = 2) et `only_the_rooms_listed_by_the_rail_feed_the_space_badge`. Fixtures `parity-unread-space` (Soundboard seul non lu → **aucune** pastille d'espace, capture regardée) et `parity-unread-space-visible` (salon visible à 2 → pastille **2**, capture regardée) ; `build-scripts/check-gpui-unread.py` + `--unread-only` vert sur le binaire. Preuves de build : `run-gpui.sh --check` → 0 avertissement `sion-gpui`/`sion-matrix`/`sion-video` ; `--test -- --test-threads=1` → **312 passed, 0 failed, 5 ignored** ; `--build-only` → binaire **15:30:57** (relancer l'instance, celle de 14:06 le précède). Limite : la fixture ne prouve pas le compte réel du serveur ; la confirmation est à faire sur le compte de l'utilisateur après relance.

**`formatted_body` Matrix rendu comme Tauri — mention en pastille, HTML prioritaire ; deux checks cassés réparés à leur cause — 17 novembre.** Constat : un message envoyé par Element affichait « @picsou » alors que Tauri peint une pastille « picsou ». Cause : `chat.rs:835` et `:1004` (et `chat_albums.rs:219`) ne passaient que `message.text` à `rich_text.rs`, alors que `MarkdownRenderer.tsx:204-236` assainit `formattedBody` par DOMPurify **et le peint en priorité**, `body` ne servant que de repli (HTML absent, ou chaîne assainie vide, fausse en JavaScript). Le moteur n'a pas eu besoin de changer : `sion_matrix::Message.formatted_body` existe déjà (`messages.rs:198`, rempli quand `format == org.matrix.custom.html`, `mx-reply` retiré sur une réponse) et Tauri lit la même structure. Nouveau module pur `sion-gpui/src/ui/matrix_html.rs` (`scraper`/html5ever, déjà dépendance) qui convertit le sous-ensemble autorisé par Tauri vers le markdown que rend `rich_text.rs` : `script`, `style`, `head`, `title`, `iframe`, `object`, `embed` et `mx-reply` supprimés **avec leur contenu** ; balise inconnue dépliée (son texte reste, comme DOMPurify) ; `javascript:`/`data:` réduits à leur texte ; `img` rend son `alt` (aucun fetch inline dans GPUI, à la différence de la WebView) ; `data-mx-color`/`data-mx-bg-color` ignorés — la feuille Tauri ne les peint pas non plus ; `br` → saut dur, entités décodées, caractères markdown échappés (`*`, `_`, `[`, `]`, `` ` ``, `#`… un message « a *b* » reste littéral) ; listes imbriquées et `ol start`, citations, tableaux GFM, blocs de code avec `class="language-…"`. Les liens `https://matrix.to/#/@user:serveur` (y compris `%40…%3A`) deviennent `[nom](sion-mention:@user:serveur)` : `rich_text.rs::message_body` préfère le HTML, retombe sur `text` si la conversion ne rend rien, et `markdown_with_mentions` découpe le paragraphe en segments texte + pastille — fond `accent_container`, texte `on_accent_container`, 13,3 px semibold, rayon 999, padding 1/8, exactement `.matrix-html a[href^="https://matrix.to/#/@"]` de `index.css:374-391`. Les tailles de titre HTML suivent `.matrix-html` (18/16/14/14/13/12) et le cadre de code 12 px de rayon/rembourrage, le markdown gardant 20/17/15/14/13/12 et 16 px. `chat.rs` et `chat_albums.rs` appellent `message_body`, un message dont seul le HTML porte du texte compte comme corps, et les clés `mention-` sont purgées à chaque frame avec les autres sondes volatiles. Tests purs : 11 dans `matrix_html` (HTML Element réels — mention + gras/italique/code, bloc de code dont le `body` diffère, mention `%40`, citation/liste/`ol start`, `mx-reply`/script/style retirés, balise inconnue dépliée, `javascript:`, échappement markdown, entités et `<br>`, HTML vide → repli, tableaux, HTML mal fermé) et 2 dans `rich_text` (détection de la pastille) ; suite **309 passed, 0 failed, 5 ignored**. Nouveau scénario `parity-chat-formatted`/`-en` (mention, bloc de code dont le texte brut diffère, HTML vide, `mx-reply` avec mention, citation/liste/lien) et `check-gpui-formatted.py` (+ `--formatted-only`) : pastille 57×21 px dans la bulle avec nom peint et fond distinct de la bulle, bloc de code 180×98 px (le texte brut n'en a aucun — preuve que le HTML prime), repli texte présent, aucune pastille pour `mx-reply`, citation/liste/paragraphe distincts, captures FR et EN regardées. Limites assumées et dites : une mention imbriquée dans `<strong>` (rare) reste un lien markdown au lieu d'une pastille, et une image `formatted_body` n'est pas chargée.

**Deux checks cassés par les lots parallèles, réparés sans toucher aux bornes — 17 novembre.** (1) `check-gpui-chat-media.py` (`parity-history-scroll`) échouait sur `delta 15 < 8` et parfois `assert rows`. Mesures : les 100 mises à jour d'un salon masqué ne rendent **aucune** frame (deuxième passe identique du même trafic : 0 ; `idle` de même durée : 0), mais la pagination F6 laisse une queue de repeinte mesurée à **7 frames entre 0,6 et 1,5 s sans aucune touche** — sous Lavapipe chaque frame de 100 lignes est lente, le premier silence de 0,25 s tombait entre deux frames et la borne attribuait cette queue au trafic. Correctif : attendre **2,1 s sans rendu** (sept lectures égales du compteur `preview-frame-count`) avant la mesure ; la borne `< 8` est inchangée et le résultat est désormais **0 rendu** (3 passes FR + 3 passes EN vertes). Les deux lectures de lignes (ancre et `verify`) attendent une frame complète au lieu d'un instantané entre purge et `record_bounds` — c'était le `assert rows` intermittent. Aucune régression de performance : ni le bouton « aller tout en bas » (`set_scroll_handler` ne notifie que lorsque l'état « en bas » change), ni les sondes `markdown-code-{id}` n'ajoutent de rendu. (2) `check-gpui-scroll-down.py` : F8 servait à injecter `PreviewChatIncoming`, mais c'est le raccourci de sourdine par défaut (`config.rs:268`) et, sans champ focalisé (`preview-focus.json: focused: []`), `on_key_down` (`mod.rs:5675`) le consomme avec `cx.stop_propagation()` — le message n'arrivait plus. Le déclencheur passe par le **canal de commandes de l'aperçu** (`preview-chat-command.json`, `{"action":"incoming"}`, même boucle que les canaux espaces/salon/compte), la liaison `f8` et l'action `PreviewChatIncoming` sont supprimées. `grep` : aucun autre scénario n'utilise F8/F9 ainsi (`check-gpui-controls.py` teste le vrai mute/sourdine). Vert FR et EN.

**Deux défauts révélés par la suite complète, corrigés — 17 novembre.** (1) `check-gpui-image-cropper.py` échouait sur `1 recadrage(s) CPU pendant le glisser et la molette, attendu 0` : `image_cropper.rs::crop_confirm` appelait `final_jpeg` (qui exécute un `square`) **avant** de lire le compteur, donc la validation elle-même comptait 1 ; le compteur est prélevé avant le recadrage final, le payload garde `crops: 0` et les six scénarios repassent. (2) `check-gpui-controls.py` (`parity-voice-roster`) échouait sur « La modération est proposée sans droits » : la fixture `preview_details()` porte `moi: 100` et le scénario non-admin héritait des droits — `parity-voice-roster` force maintenant `moi: 0` sur les détails du salon vocal, `parity-member-menu-admin` garde les droits et l'entrée « Expulser ».

**Suite graphique du 17 novembre sur le binaire final (13:41:27), OK/FAIL.** Vert : chat (blocs, défilement, trois tailles, participants vocaux), chat-media 5 scénarios (documents, historique **0 rendu**, trois visionneuses), formatted_body FR/EN, scroll-down FR/EN, épinglés 5 scénarios, link-preview (client OG, E2EE, aperçu vide), albums (mosaïques, galerie asynchrone), large-room (pièces jointes), inline-video, composer, autocomplete FR/EN, emoji, poll (cartes + formulaire), room-settings FR/EN, spaces FR/EN, modals (5), colored-buttons, settings FR/EN, account FR/EN, image-cropper (6), controls, panels FR/EN, layout ×4 (workspace, layout-many, share-floating, layout-stack), disposition FR/EN, share-stream/options/settings, admin (3 scénarios + remainder admin/membre), video-import, memes (4 cas X11), ui camera, chat-grouping. Un seul échec réel, corrigé (le compteur de recadrage) ; relances uniques vertes pour des entrées synthétiques manquées sous Lavapipe : compte (état « téléphone connecté »), contrôles (curseur de volume), disposition (deux assertions différentes sur deux passes, verte à la troisième), remainder admin (bouton du rail) — aucun `[panic]`, aucun processus résiduel. `run-gpui.sh --check` → **0 avertissement `sion-gpui`, `sion-matrix`, `sion-video`** ; `--test -- --test-threads=1` → **309 passed, 0 failed, 5 ignored** ; `check-gpui-translations.py` → **1167 clés** FR/EN. Binaire : `13:41:27`, aucun `.rs` plus récent.

**Aperçu d'un message épinglé : défilement borné, cadre de code vide et capsule d'aperçu vides supprimés — 17 novembre.** Le rapport utilisateur (fenêtre 720×1137, message du 26 oct. 2026) montrait, après le message, ~750 px de vide, une barre de défilement au pouce minuscule et un défilement sans fin, plus un bloc de code noir sans texte et une capsule arrondie vide. Mesures : le code du bloc est uniformément `(13,14,19)` et son cadre fait exactement la hauteur du rembourrage (32 px + bordure) — la clôture ``` de la source est vide ; la capsule fait 399×21 px, soit une carte d'aperçu de lien sans titre ni description (Tauri exige `data.title || data.description`, `LinkPreview.tsx:109`). Le défilement sans fin, lui, venait de l'ancien overlay de barre posé dans la zone défilante (`top(-offset)`), que `components.rs::with_scrollbar` a corrigé aujourd'hui à 10:48 en plaçant la barre dans une boîte de taille nulle : l'instance de l'utilisateur, lancée à **10:35:27**, tournait encore sur le binaire d'avant (le `HEAD` n'avait même aucune barre dans l'aperçu). Correctifs de ce lot : `rich_text.rs` ne rend plus un `Node::Code` dont la valeur est vide ou blanche (cadre + bouton copier sans texte ; Tauri dessinerait un cadre vide, choix assumé pour ne pas laisser une forme qui se lit comme cassée) et trace `markdown-code-{id}` en mode aperçu pour que le harnais mesure le bloc ; `links.rs::preview_has_card` (+ test) et `ui/link_preview.rs` suppriment la carte quand titre et description sont vides, sans toucher aux cartes complètes. Preuves sur le binaire final (12:39:40) : `check-gpui-pins.py` (5 scénarios, FR/EN) ouvre l'épinglé long, envoie 50 crans de molette et mesure au pixel — à 720×1137 comme à 1440×900, `scroll-offset == scroll-max`, le bas de `message-old-text` est égal au bas de `scroll-view` (0 px d'écart) et `scroll-max == total − fenêtre` ; le bloc de code visible est haut de plus de 40 px et contient des pixels de texte clairs, et les trois blocs vides de la fixture ne produisent aucune sonde (cadre absent). `check-gpui-link-preview.py` gagne une page `/empty` sans OpenGraph : trois scénarios verts (carte OG, salon chiffré sans requête, page vide sans capsule). `run-gpui.sh --test -- --test-threads=1` → **296 passed, 0 failed, 5 ignored** ; `--check` vert, **zéro avertissement**. Reste : relancer l'instance (celle de 10:35 précède le binaire), confirmer sur le compte réel — la fixture ne peut pas prouver le message exact de l'utilisateur (bloc de code réellement vide ou `formatted_body` ignoré par GPUI, écart de fond non traité ici).

**Dette release payée : 32 → 0 avertissement, garde active sur tout build release, badge téléphone vérifié — 17 novembre.** Le profil release émettait **32 avertissements `sion-gpui`** (17 variables ou paramètres d'aperçu inutilisés — `cx`, `window`, `crops`, `pending`, `busy_control`, `history`, `join_rule`, `alias`, `overview_reads`, `save_enabled`, `action`, `key` — et 15 aides mortes : `share_options_status`, `room_action_name`, `room_settings_fixture`, `room_conservation_fixture`, `space_action_name`, `space_fixture_role`, `observed_portal_milestones`, `admin_status`/`admin_rooms_summary`/`single_use`, `image_cache::bytes`, `image_crop::{Target::key, crops}`, `Page::Notifications`, `UiAction::Popout`, les méthodes de harnais de `popout.rs`, `focus_snapshot`, `crops_at_open`, `PopoutKind::Detached`/`VideoPopout::new`, `setting_toggle`). Correctif sans aucun `allow` : les aides purement d'aperçu passent sous `#[cfg(debug_assertions)]` avec leurs appelants ; celles que les tests utilisent aussi passent sous `#[cfg(any(debug_assertions, test))]` (`space_browse_fixture`, `image_crop::fixture`, `image_crop::crops`, `image_cache::bytes`, `media::Player::native_decoding`, `single_use`, `space_action_name`) ; les variables de `render_room_dialog` sont calculées **dans** le bloc `preview_mode`, `crops` dans le bloc de `crop_confirm`, et les paramètres restants sont consommés par `#[cfg(not(debug_assertions))] let _ = …`. Le `--check` release compile aussi la cible de test : quatre erreurs y apparaissaient (fixtures et `native_decoding` gatés debug), corrigées par les mêmes `cfg(any(debug_assertions, test))`. La garde ne dépend plus d'un drapeau : `run-gpui.sh` l'active pour **tout profil release** (`--check`, `--test`, `--build-only`, paquet), la CI pose en plus `SION_DENY_WARNINGS=1` sur la construction du paquet, et `SION_ALLOW_WARNINGS=1` reste l'échappatoire locale. Preuves : `SION_DENY_WARNINGS=1 bash build-scripts/run-gpui.sh --release --check` → **0 avertissement `sion-gpui`, `sion-matrix`, `sion-video`** (seuls CUDA, connu, et `proc-macro-error2`, tiers) ; `--check` debug → 0 ; `cargo check -p sion-client --lib` vert (ses 5 avertissements préexistants hors périmètre). **Badge téléphone** : Tauri décide par appareil, `sion_platform` du `call.member` (`android`/`ios` → mobile, `plateforme.ts:18-20`), puis n'affiche le téléphone que si **tous** les appareils de l'utilisateur sont mobiles (`mobileOnly &= mobile`, `useMatrixStore.ts:303-337`) ; `ChannelItem.tsx:596` et `:666` peignent `PhoneIcon` avec `u.mobile ?? u.mobileOnly`. GPUI lit la même source dans `sion-matrix/src/appels.rs:336` et agrège de la même façon (`:355`), `UtilisateurVocal.mobile_only` est peint en 11 px avant couronne/bouclier (`navigation.rs:427-437`). La fixture `parity-voice-roster` marque Lou `mobile_only` (`preview.rs:623-639`) ; `check-gpui-chat.py` est vert et la capture `parity-voice-roster.png` a été regardée : couronne sur Camille, bouclier sur Alex, téléphone + AFK sur Lou, aucun chevauchement ni rognage. Tests : `run-gpui.sh --test -- --test-threads=1` → **295 passed, 0 failed, 5 ignored** (les deux tests de requêtes de join) ; `sion-matrix --lib` → **202 passed** ; traductions → **1167 clés**.

**Join fédéré : « Rejoindre la sélection » transporte le `via` des liens `m.space.child` — 17 novembre.** Tauri boucle sur la sélection et adhère salon par salon avec ses serveurs de routage (`ParcourirSalonsEspace.tsx:64-79` : `rejoindreAvecVia(r.room_id, r.via)`, erreurs préfixées par le nom, échecs conservés dans `restants`, fermeture seulement si tout passe) ; `espacesService.ts:147-153` appelle `matrix_rejoindre_avec_via`, donc `CoeurMatrix::rejoindre_avec_via` (`sion-matrix/src/espaces.rs:15-21`, déjà utilisé par `SpaceJoin`). GPUI filtrait bien les liens sans `via` dans `choose_rooms`, mais jetait la valeur : « Rejoindre la sélection » ouvrait un formulaire `JoinRoom` par salon (un seul survivait) et `Mutation::Join` appelait le moteur avec `vec![]`, donc un salon fédéré échouait ou n'était pas routé. `ChooseRoom` porte maintenant `via` (serveurs non vides, ordre du lien) ; la fonction pure `selected_join_requests` construit les demandes en écartant sous-espaces, salons déjà rejoints et entrées sans serveur ; nouvelle mutation `Mutation::JoinSelection` : le payload `rooms: [{room, name, via}]` est exécuté **séquentiellement** dans le backend, chaque adhésion passant par `rejoindre_avec_via`, et le résultat rend `{joined, failures:[{room, name, error}]}` — aucune primitive moteur ajoutée, Tauri inchangé. Côté fenêtre, un seul envoi remplace la boucle de formulaires ; les lignes et le bouton sont inertes pendant l'opération, les échecs restent sélectionnés, un bloc `choose-join-error` affiche une ligne « Nom : message » par salon (clé existante, aucun texte nouveau), `space_joined_rooms` fait dire « Déjà rejoint » sans attendre la synchro, et la hiérarchie est relue après un succès partiel ; tout réussir ferme la fenêtre comme Tauri. L'aperçu écrit `preview-choose-join.json` avec le payload complet. Les autres joins depuis un lien d'espace étaient déjà corrects et le restent : bouton « Rejoindre » de Gérer l'Espace (`spaces.rs:1506-1513`) et invitation d'espace (`:2828-2835`) passent `json!({"via": via})` ; un sous-espace s'explore, il ne se rejoint pas depuis le parcours (Tauri fait de même, `ParcourirSalonsEspace.tsx:108-110`). Preuves : deux tests purs (`les_requetes_de_join_transmettent_le_via_du_lien_parent`, `la_selection_ne_rejoint_ni_un_salon_deja_rejoint_ni_un_sous_espace`) ; `check-gpui-spaces.py` FR **et** EN étendus — clic sur `!preview-nouveau`, `preview-choose-join.json` vaut exactement `{"space":"!preview-space:sion.test","rooms":[{"room":"!preview-nouveau:sion.test","name":"Nouveau salon","via":["sion.test"]}]}`, puis la fenêtre se ferme ; les deux passes sortent `OK espaces…`.

**Avertissements de compilation : zéro dans nos crates, chaque `never used` classé, garde en `--check` et en CI — 17 novembre.** La sortie de `run-gpui.sh --check` portait **28 avertissements `sion-gpui`, 1 `sion-matrix`, 1 `webrtc-sys` (vendoré par nous), 2 `gpui` (vendoré par nous)**, plus CUDA (connu, inoffensif) et `proc-macro-error2` (tiers). Chaque élément a été lu dans le code et confronté au client Tauri avant d'être supprimé, gardé ou câblé ; `docs/parite-gpui.md` n'a pas bougé (aucun changement de comportement hors les trois câblages ci-dessous).

| élément | catégorie | action | preuve |
|---|---|---|---|
| `layout_settings.rs` import `default_size` | (a) reste | supprimé de l'import (le test garde le sien) | `ui/mod.rs:3714` appelle `crate::layout::default_size` |
| `preview.rs:506/563` `mut` | (a) reste | `mut` retirés | le compilateur les signalait inutiles |
| `spaces.rs` param `space` de `render_space_tabs` | (a) reste | paramètre et argument retirés | l'onglet agit sur `self.space_dialog` (`space_select_tab`), jamais sur un id passé |
| `Query::Members` | (a) reste | variante et bras supprimés | remplacé par `Query::RoomSettings` (`details_salon_complet` y est déjà lu) |
| `Query::Versions` | (a) reste | variante et bras supprimés | versions lues par `RoomSettings` et `Query::Participant` (`tokio::join!`) |
| `Mutation::RenameRoom/RoomTopic/RoomAccess` | (a) reste | variantes et bras supprimés | remplacés au lot Paramètres du salon par `RoomEdit` et `RoomJoinRule` (`room_overrides`) |
| `Mutation::BoardInitialize` | (a) reste | variante et bras supprimés | la commande Tauri `createOrSyncSoundboardRoom` n'est appelée nulle part dans `src/` ; GPUI crée la bibliothèque par `SpaceLibraryCreate` |
| `Mutation::SpaceAttach/SpaceDetach` | (a) reste | variantes et bras supprimés | remplacés par `SpaceLink`/`SpaceUnlink` (`space_link_room`, `space_unlink_room`, via + suggested) |
| `Backend::espace_hierarchie` | (a) reste | méthode supprimée | doublon de `Query::SpaceHierarchy` (pagination `next_batch` dans le bras) |
| `Gif.width/height` | (a) reste | champs, parsing et assertion de test retirés | Tauri peint une grille 2 colonnes de lignes fixes 100 px avec `objectFit: cover` (`ChatInput.tsx:889-911`) : aucun ratio n'est lu, GPUI fait pareil (`h(px(104.))`, `ObjectFit::Cover`) |
| `PreviewSourceSetting::as_str` | (a) reste | supprimé | `parse` suffit (valeur d'action → enum) ; la persistance passe par serde `snake_case` |
| `FormKind::ProfileName` | (a) reste | variante, titre, champs et bras de mutation supprimés | le nom se change par le champ inline `SaveAccountName` ; son titre était même `soundboard.label` |
| `FormKind::Power` | (a) reste | variante, titre, champ « niveau » et validation supprimés | les rôles passent par `MemberAction::Role` → `Mutation::Power` ; Tauri n'a pas de fenêtre « droits du membre » (clé native inventée) |
| `UiAction::SidebarFull` | (a) reste | variante et bras supprimés | remplacé par `LayoutOption("sidebar-mode", …)` |
| `UiAction::More` | (a) reste | variante et bras supprimés | l'historique se charge au défilement (`chat.rs:518`) et à la sélection (`mod.rs:2751`) via `Action::More` |
| `UiAction::Volume(f32)` | (a) reste | variante et bras supprimés | le volume du salon se règle par le curseur `BoardVolume` ; aucun bouton ± ne subsiste |
| `UiAction::BoardFavorites(bool)` + champ `board_favorites` | (a) reste | variante, champ, initialisation et clause de filtre supprimés | Tauri a retiré la vue « Favoris » et la migre vers « Top » (`useSettingsStore.ts:55-60`, `SoundboardPanel.test.tsx:77`) |
| `UiAction::OpenImage` | (a) reste | variante et bras supprimés | remplacé par `Preview`/`open_image_url` |
| `UiAction::RefreshBoards` | (a) reste | variante et bras supprimés | Tauri rafraîchit par intervalle de 2 s et sur la timeline (`SoundboardPanel.tsx:178`), sans bouton ; GPUI recharge au changement de portée et sur événement de tableau |
| `UiAction::CloseRoomDialog/RoomTab/CloseRoomMenu/RoomInviteChoice` | (a) reste | variantes et bras supprimés | la fenêtre appelle directement `close_room_dialog`, `close_room_menu`, `room_select_tab`, et pose `dialog.invite_choice` dans le rendu (`room_settings.rs:2796`) |
| `SionApp::danger_button` | (a) reste | supprimé ; `danger_control` reste | les boutons rouges (« Quitter », corbeille, confirmation) sont bâtis sur `danger_control` avec leur propre contenu ; la variante à libellé n'a jamais été adoptée |
| `IconName::PanelLeft` | (a) reste | variante et mapping supprimés | Tauri bascule la barre avec le zigzag `ExpandSidebar` (`RailServeurs.tsx:52-56`) ; `PanelLeft` n'y sert nulle part |
| `Unread::total` | (a) reste | méthode et assertion de test supprimées | Tauri n'a pas de total global (`useNonLusNavigation` rend `unreadDMs`/`unreadChannels`/`unreadEspaces`) ; **reste hors lot** : GPUI n'affiche ni la pastille de l'onglet MP ni celle des « salons hors espace » |
| `ViewerClick.name` | (a) reste | champ, émission et motif retirés | le ripple du survol Tauri est coloré par `identity` (`cursor_overlay.rs:378`, `ClickEntry`), jamais par le nom |
| `FormKind::Kick` | **(b) bug** | câblé : entrée « Expulser le membre » dans le menu d'un membre (même garde que Bannir) | Tauri offre `contextMenu.kickRoom` sur l'auteur d'un message (`Message.tsx:1186`) ; GPUI avait `Mutation::Kick`, le formulaire, la clé FR/EN et **aucun point d'entrée** |
| `clean_dm_rule` | **(b) bug** | règle déplacée dans `backend.rs` et utilisée par le chemin réel **et** l'aperçu | le backend réimplémentait la règle et l'aperçu filtrait sans elle (une conversation où quelqu'un est encore présent aurait été proposée) ; Tauri exige `membres.length === 1 && membres[0].userId === myUserId` (`NavigationEspaces.tsx:88-99`) |
| `Crown`/`Phone` | **(b) bug** | câblés dans la liste vocale déployée : couronne/bouclier du rôle après le nom, téléphone pour un participant mobile | `ChannelItem.tsx:592-604` peint `roleIcon` et `PhoneIcon` dans les mêmes lignes ; GPUI n'avait que la couleur du nom. Rôle lu dans `details` (paliers 100/50/0), test pur `le_role_vocal_suit_les_paliers_de_tauri` |
| `probe_video` (+ `media::info`) | (c) partagé | conservés, `#[allow(dead_code)]` local sur `probe_video` avec commentaire | `meme_overlay.rs:161` (fichier partagé par `#[path]`) appelle `crate::probe_video` depuis `lire`, fonction morte dans GPUI et vivante dans Tauri : supprimer le shim casse la compilation du fichier partagé |
| `screenshare_options`, `link_preview_fetch`, `cursor_overlay`, `meme_overlay` (fonctions Tauri) | (c) partagé | `#[allow(dead_code)]` sur la déclaration `mod` de `main.rs`, avec le nom des entrées Tauri | une seule copie de source pour les deux binaires ; garde SSRF vérifiée : GPUI appelle `fetch_link_preview_allowing_private` avec `allow_private = cfg!(debug_assertions) && SION_GPUI_PREVIEW_LINK_FIXTURE`, donc jamais vrai en release (`backend.rs:1240-1246`), et `validate_preview_url` non utilisé n'est pas un trou |
| `sion-matrix::rtc::identite_decomposee` | (c) doublon | exporté (`pub use rtc::{CleMedia, identite_decomposee}`), règle resserrée (un id sans partie serveur vaut `None`) et **réexporté** par `call_witness`, qui perd sa copie | même fonction, deux implémentations ; la version du cœur acceptait `@a:APPAREIL`, pas celle du port |
| `vendor/gpui` `taffy.rs:312` | vendor | `0.0_f32` / `1.0_f32` | littéraux qui deviendront une erreur dure (`float_literal_f32_fallback`) |
| `vendor/webrtc-sys` `lib.rs:65` | vendor | commentaire de bloc `extern` en `//` | rustdoc ne documente pas un bloc `extern` |

**Garde** : nouveau `build-scripts/check-gpui-warnings.py` relit la sortie cargo et échoue si un `warning` est attribuable à `sion-gpui`, `sion-matrix` ou `sion-video` (chemins `src/`, `src-tauri/sion-matrix/`, `crates/sion-video/` ; `vendor/` et build scripts ignorés). `run-gpui.sh` l'applique en `--check` et `--test` ; `SION_DENY_WARNINGS=1` l'étend à n'importe quel mode, et **le build de développement et le lancement restent permissifs** pour qu'un `unused` transitoire pendant une édition ne casse rien ; `SION_ALLOW_WARNINGS=1` rétablit le mode permissif en validation. CI : l'étape `sion-matrix` de `test-rust` relaie sa sortie au script, et le job `gpui-linux-video` gagne une étape `run-gpui.sh --check` (`SION_VIDEO_FFMPEG=lite`, après la construction du FFmpeg lite) qui couvre `sion-gpui` **et** `sion-video` (`yaml.safe_load` valide le fichier). Preuve du garde : rejoué sur la sortie d'avant (cargo rejouant ses avertissements), le script liste les 28 blocs et sort 1 ; après, il imprime `OK aucun avertissement dans sion-gpui, sion-matrix ou sion-video`. Une sonde volontaire (`use std::fmt as __probe_fmt;` dans `ui/unread.rs`, retirée aussitôt) fait échouer `--check` avec `[sion-gpui] warning: unused import … src/ui/unread.rs:7:5`. **Hors garde, mesuré** : le build **release** (`--release --build-only`) émet **32 avertissements `sion-gpui`** (mesurés par la garde : `dead_code` et `unused variable: cx` des aides d'aperçu, qui n'existent qu'en release) — les aides d'aperçu (`*_fixture`, `*_action_name`, `observed_portal_milestones`, variantes `Notifications`/`Popout`, `single_use`, paramètre `cx` des blocs d'aperçu…) ne sont appelées que sous `cfg(debug_assertions)`. Dette payée au lot suivant : chaque aide d'aperçu est sous `cfg(debug_assertions)` (ou `cfg(any(debug_assertions, test))` quand un test l'utilise), et la garde couvre désormais tout build release (voir le point « dette release payée » ci-dessus). **Reste aussi hors lot** : pastille de l'onglet MP (`unreadDMs`) et des « salons hors espace » (`unreadChannels`), absentes de GPUI (`Unread` ne porte que par salon et par espace).

**Comptes** : `run-gpui.sh --check` → **0 avertissement `sion-gpui`, 0 `sion-matrix`, 0 `webrtc-sys`, 0 `gpui`** (contre 28 + 1 + 1 + 2), seuls restent CUDA (`CUDA_HOME` sans en-têtes, connu) et `proc-macro-error2` (tiers). `cargo check -p sion-matrix --lib --tests` → 0 ; `crates/sion-video` `cargo check --lib --tests` → 0 ; `cargo check -p sion-client --lib` → vert (ses 5 avertissements préexistants — `voice_engine.rs:42` `AudioEncoding`, `encodage_av1.rs`, `process_output.rs`, `meme_overlay.rs:110` — sont hors périmètre et n'ont pas été touchés). Tests : `run-gpui.sh --test -- --test-threads=1` → **293 passed, 0 failed, 5 ignored** (le nouveau test de rôle) ; `sion-matrix --lib` → **202 passed** ; `sion-video --lib` → **38 passed, 1 ignored** ; traductions → **1167 clés** (trois clés natives mortes retirées : `gpui.ui.member_permissions`, `permission_level_0_member_50_moderator_100_administrator`, `the_level_must_be_a_non_negative_integer`). Build de développement : voir le binaire en fin de paragraphe.

**Import URL : un reel Instagram VP9 passe par une vraie copie de flux, sans encodeur — 17 novembre.** L'échec « Native media: Video codec unavailable » venait de `crates/sion-video/src/remux.rs` : `CopyReader::open` cherchait un **encodeur** pour le codec d'entrée (`ffmpeg::encoder::find(parameters.id())`) avant `output.add_stream`. Une copie de flux n'encode rien, et le build FFmpeg **lite** n'a ni encodeur VP9 ni encodeur HEVC (vérifié par `avcodec_find_encoder` : VP9/HEVC/VP8 absents, AV1/H.264/AAC/Opus présents) : le reel 1080x1920 VP9 d'Instagram ne pouvait donc pas être assemblé. Le flux de sortie est maintenant créé **sans codec** (`avformat_new_stream(ctx, NULL)` via `add_stream(None::<Codec>)`), ses `codecpar` sont copiés avec `codec_tag = 0`, et la compatibilité conteneur est lue par `avformat_query_codec` (MP4 accepte H.264/HEVC/AV1/VP9 + AAC/Opus, sinon MKV) au lieu d'une table couplée aux encodeurs. `encode.rs`, `meme.rs` et `audio.rs` ne présentent pas le même défaut : leur `encoder::find_by_name` sert à encoder réellement. Cinq fixtures de 80 Ko au total (`fixture-video-vp9-opus.mkv`, `vp9-aac.mp4`, `av1-opus.mkv`, `hevc-aac.mp4`, `h264-aac.mp4`) couvrent VP9+Opus, VP9+AAC, AV1+Opus, HEVC+AAC et H.264+AAC vers MP4 **et** MKV : `copies_platform_codecs_into_mp4_and_mkv_without_encoders` vérifie codec vidéo copié, audio AAC imposé en MP4, audio d'origine en MKV, 96x54 et 2,000 s ±100 ms ; `mp4_muxer_accepts_platform_video_and_audio_codecs` vérifie `avformat_query_codec`. Résultats : `cargo test --lib` de `sion-video` → **38 passed, 0 failed, 1 ignored** contre le FFmpeg système **et** contre le lite (`ldd` : `libavcodec` lite, `libvpx`/`libSvtAv1Enc` lite). Preuve réseau réelle, test ignoré `real_instagram_vp9_reel_is_remuxed_without_ffmpeg` lancé une fois sur `https://www.instagram.com/reel/Df0CSfGAJev/` avec un `PATH` réduit à un dossier ne contenant que `yt-dlp` (ni ffmpeg ni ffprobe) : yt-dlp sert une vidéo **VP9 seule 1080x1920** (`-f b[height<=1920]/bv*[height<=1920]`) et une piste m4a séparée ; remux MP4 → **63,066 s, 1080x1920, audio=1, 10 326 789 o (9,8 MiB)**, relu par `sion_video_info_v1` ; sous la limite de 20 Mio, donc la conversion AV1 du lot 5 n'a pas été déclenchée. Même preuve manuelle contre le module lite : `remux status 0`, `duration_ms 63066`, `1080x1920`, `audio 1`, `10 326 789 o`. **Durée affichée** : Instagram renvoie `duration: null` dans le JSON yt-dlp (Tauri lit `%(duration)s` et affiche « ? ») ; GPUI affichait `0:00` car `ui/chat_video.rs::duration` formatit zéro. Elle rend désormais « ? » pour une durée absente/nulle (test `unknown_duration_is_not_advertised_as_zero`), et la taille reste « inconnue » faute de durée pour l'estimation `tbr × durée`. `check-gpui-video-import.py` utilise maintenant une fixture d'import **VP9** (`silent-256x128-4s-vp9.mkv`, 38 Ko) : vert après **une** relance sur le clic `video-url` déjà connu comme intermittent (`OK import vidéo`, `parity-video-import` FR et EN, 1170 clés). Suite GPUI : `run-gpui.sh --test -- --test-threads=1` → **292 passed, 0 failed, 5 ignored** (dont le test Instagram ignoré, relancé seul : 1 passed). Binaire : **10:28:58** ; module `libsion_video.so` : **10:31:07**.

**Choisir des salons : les recommandations MSC2946 viennent du `children_state` du parent — 17 novembre.** La fenêtre lisait `room.suggested` sur chaque salon de la réponse `/hierarchy` ; en MSC2946 ce champ n'existe que dans le `content` du lien `m.space.child` du parent (`state_key` = id de l'enfant), d'où une liste toujours alphabétique, sans « Recommandé » ni salons recommandés en tête. `desktop.rs::choose_rooms` (fonction pure) construit maintenant la liste depuis les liens du nœud racine, ignore un enfant sans lien ou sans `via` (filtre de `espacesService.ts:113-131`), lit `content.suggested == true`, et trie comme `ParcourirSalonsEspace.tsx:59-62` : sous-espaces, puis recommandés, puis nom (collation insensible à la casse et aux accents). Badge « Recommandé » (clé existante `gpui.ui.recommended`) sur un salon non rejoint recommandé, « Déjà rejoint » sinon ; un enfant ne compte comme rejoint que si son adhésion n'est pas une invitation. Le sujet est rendu entier avec l'ellipse de peinture au lieu d'être coupé à 60 caractères, et la recherche porte sur le nom et le sujet complets. `Query::SpaceHierarchy` suit désormais `next_batch` (`backend.rs::fusionner_hierarchie`, dédoublonné, plafonné) au lieu de s'arrêter à la première page. Le bouton « Parcourir les salons » de Gérer l'Espace ouvre le parcours **à la place** de la gestion comme Tauri (`GestionEspaces.tsx:45`), au lieu de le laisser dessous, et la recherche de la fenêtre prend son texte d'aide de `spaces.searchRoomsPlaceholder` (FR/EN) au lieu d'une chaîne française en dur. Preuves : nouveau bloc du `check-gpui-spaces.py` sur `parity-spaces` FR et EN — fixture `space_browse_fixture` avec liens recommandés/non recommandés, sous-espace, enfant sans `via` et salon non lié → ordre **Sous-espace, Annonces (Déjà rejoint), Nouveau salon (Recommandé), Archive, Développement (Déjà rejoint)**, les deux intrus absents, badges assertés présents/absents, ouverture par `compact-browse` puis par l'onglet Salons (fenêtre de gestion absente) ; captures `browse.png`, `browse-en.png` et `browse-manage.png` regardées (sujet long « Community Space: … | Foru… » tronqué par l'ellipse, placeholder EN « Name or description… »). Tests purs : 7 dans `ui::desktop::tests` (lien du parent contre champ du salon enfant, `via` vide, ordre, casse/accents, recherche et sujet > 60 caractères, hiérarchie absente, fixture) + 1 dans `backend::tests` (fusion de pages, racine et doublons). `run-gpui.sh --check` vert ; `--test -- --test-threads=1` → **291 passed, 0 failed, 4 ignored** ; `verify-gpui-chat-appearance.sh --spaces-only` vert FR+EN ; `check-gpui-translations.py` → **1170 clés**. Binaire : `10:10:05`, aucun `.rs` plus récent. Non couvert : tests sur un vrai serveur fédéré (la pagination n'est prouvée que par la fonction de fusion), navigation dans un sous-espace (la fenêtre ne descend pas encore dedans, comme avant ce lot).

**Chat : flèche ronde « aller tout en bas » (chevron), point rouge et preuves FR/EN — 17 novembre.** `MessageList.tsx:936-975` n'avait jamais été porté (aucune trace dans `chat.rs`/`mod.rs` ni dans l'historique git). Le bouton reprend les valeurs Tauri : 36 px, `rounded_full`, fond `surface-container-high` (`p.high`), libellé `on-surface` (`p.text`), ombre `0 2 8` à 30 %, chevron 18 px trait 3 (`sion/chevron-down.svg`, bras `assets.rs`), à 12 px du bas et 24 px de la droite de la vue des messages. Il est **frère absolu** de la liste virtualisée dans son conteneur `relative()`, jamais enfant de la zone défilante. Visibilité dérivée de la géométrie du `ListState` : `logical_scroll_top().item_ix >= item_count` = collé au bas ; sinon la borne peinte de la dernière ligne **mesurée** (`bounds_for_item`) donne la distance au bas, plancher 0, même seuil que Tauri (50 px). Clic = `UiAction::ScrollChatToBottom` : `scroll_to(item_count)`, `mark_room_read`, extinction du point. Le point rouge de `nonLusEnDessous` est porté : il s'allume quand un message d'un autre arrive dans le salon ouvert alors que la vue est remontée — la vue, elle, ne bouge pas (l'ancre de `receive` la replace) — et s'éteint au retour en bas ou au clic ; son infobulle réutilise `chat.unreadBelow`, celle du bouton la clé native neuve `gpui.ui.scroll_to_bottom` (« Aller tout en bas » / « Go to the bottom ») ajoutée aux deux catalogues. **Piège corrigé** : le rappel de `set_scroll_handler` tourne pendant que `ListState` tient son `RefCell` emprunté, donc `item_count()`/`bounds_for_item()` y paniquent (`RefCell already mutably borrowed`, `vendor/gpui/src/elements/list.rs:259`) et tuent l'application (`check-gpui-albums.py` : `xdotool` sur une fenêtre morte) ; l'état « en bas » s'y lit dans `ListScrollEvent::visible_range`, la mesure au pixel restant au rendu. Preuves `build-scripts/check-gpui-scroll-down.py` (nouveau, `--scroll-down-only`) sur `parity-history-scroll` et `parity-history-scroll-en` (nouveau scénario, 80 messages) : bouton absent au chargement (6 lectures, `distance_from_bottom = 0`), présent après 6 crans de molette, contenu dans la vue des messages, marges droite 24 px / basse 12 px ±2, au-dessus de `composer`, disque plein à 0,79-0,85 de son cadre (un carré vaudrait ~1,0) et chevron peint ; infobulle FR/EN relue par sonde et **regardée** sur les captures ; message entrant (`F8`, expéditeur Camille) : ancre de lecture immobile ±3 px, point rouge dans le coin du bouton, nouveau message hors de la vue ; clic : `distance_from_bottom == 0`, dernier message au bas à ±1 px de sa position de chargement, bouton et point absents (absence prouvée sur 6 lectures). Captures regardées : `sion-gpui/artifacts/scroll-down/{scroll-down-hidden,scroll-down,scroll-down-tooltip,scroll-down-new,scroll-down-clicked}-{fr,en}.png`. Non-régression : `check-gpui-chat.py`, `check-gpui-chat-media.py parity-chat-documents parity-history-scroll` (relancé une fois sur son `assert rows` intermittent connu), `check-gpui-large-room.py parity-chat-attachments`, `check-gpui-albums.py` (d'abord tué par le `[panic]` ci-dessus, puis vert, zéro `[panic]` dans son journal), `check-gpui-pins.py`, `run-gpui.sh --check` vert, `--build-only` final vert, `--test -- --test-threads=1` → **291 passed, 0 failed, 4 ignored**, traductions **1170 clés**. **Reste hors de ce lot** : le bandeau « N nouveaux messages » (`chat.unreadCount`, l.845) et le séparateur de non-lus qu'il vise ne sont pas portés — GPUI n'a pas d'ancre de dernier message lu par salon (le repère du salon ouvert avance à chaque arrivée), donc le bandeau n'aurait pas de cible ; à traiter avec le lot « séparateur de non-lus ». Reste aussi la preuve sur le compte réel (thème, longueur réelle du fil). Binaire : `10:03:06`.

**Lot 11 « un seul FFmpeg » : le paquet Linux passe au FFmpeg lite, plus aucun programme ffmpeg dans les tests — archive 100,8 MiB (contre 152,1), suite 283 passed sans ffmpeg, Avancé 3 passes vertes — 17 novembre.** `build-ffmpeg-lite.sh` active explicitement les seuls composants de `sion-video` avec `--disable-autodetect`, copie les huit `.so` tiers sous leur SONAME dans son préfixe, écrit `FFMPEG-LITE.txt`, estampille sa ligne de configure (une liste modifiée force une reconfiguration propre) et **échoue** si un `NEEDED` sort du préfixe hors glibc/libm/libpthread/libdl/librt/libgcc_s/libstdc++. Le décodeur **FFV1**, absent de la première liste, a été ajouté après l'échec des deux tests de fond animé (`fixture-short-loop.mkv` est en FFV1) ; mesuré **12 820 688 o (12,2 MiB)** de `libav*` + **25 868 840 o (24,7 MiB)** de tiers (`libaom.so.3`, `libdav1d.so.7`, `libopenh264.so.8`, `libopus.so.0`, `libsharpyuv.so.0`, `libSvtAv1Enc.so.4`, `libvpx.so.12`, `libwebp.so.7`) = **38 689 528 o (36,9 MiB)**. `build-gpui-video.sh --lite` (ou `SION_VIDEO_FFMPEG=lite`) copie les sept SONAMEs et les tiers dans `sion-gpui-libs/` ; `package-gpui.sh --ffmpeg lite|btbn` (défaut `lite` dès que le préfixe existe) refuse un paquet dont la fermeture `NEEDED` manque ; `check-gpui-package.py` vérifie les sept SONAMEs, la fermeture de **chaque** bibliothèque livrée, les tiers exigés quand `FFMPEG-BUILD.txt` dit `lite`, les chemins `ldd` (tous sous `sion-gpui-libs`, aucun `/usr/lib`) et décode une fixture H.264. **Paquet final** : archive `dist/gpui/sion-gpui-linux-x86_64.tar.gz` **105 648 631 o (100,8 MiB)**, SHA-256 `e612a3d0a5393460129f968d9eec56f0a5cf0eb4c4b0f1f38d5d1335ccf3e4a5` ; installée **254 698 431 o (242,9 MiB)** ; binaire strippé 182 364 928 o ; module 973 840 o. Soit **−51,3 MiB (−33,7 %) contre le paquet BtbN du lot 10a** (152,1 MiB) mais **+18,3 MiB contre l'archive du 9 novembre** (82,5 MiB, sans FFmpeg embarqué) : l'objectif « nettement sous 82,5 MiB » n'est pas atteint, le plancher étant le binaire GPUI lui-même. Preuves sous **bwrap** (48 fichiers `libav*`/`libsw*` réels masqués par `--ro-bind /dev/null`, PATH `/usr/bin:/bin`, `LD_LIBRARY_PATH` vide) : `ffmpeg` → « Permission non accordée », `check-gpui-package.py --no-gui` sort 0, tous les chemins `ldd` sous le dossier extrait ; preuve `ctypes` sur le module release extrait : `check_v1=0`, versions 63.1.102, encodeurs `av1`/`h264`/`mpeg4` + `aac`/`opus`, décodage, **AV1 40 669 o**, **H.264 24 188 o**, **Opus 64 848 o** (96 000 échantillons relus), **mème GIF 1 002 o** + vignette **WebP**, caméra `HD Pro Webcam C920`. **Fixtures et outils** : six fichiers commités (`build-scripts/fixtures/media`, 700 Ko) remplacent les générations `ffmpeg -f lavfi` de `check-gpui-video-import.py` (qui lit durée/flux par `sion_video_info_v1`, plus `ffprobe`), `check-gpui-memes.py`, `check-gpui-pins.py`, `check-gpui-composer.py` et `check-gpui-inline-video.py` ; `prepare-gpui-sounds.py` décode les MP3 par `sion_audio_decode_v1` ; `measure-gpui-video.py` prend `--fixture`. Il ne reste que deux outils de développement hors exécution qui invoquent ffmpeg : `check-gpui-native-video.py` (référence pixel/PCM) et `preparer-identite.sh` (identité visuelle), ni livrés ni lancés par la CI. **Garde** : `sion-gpui/src/no_external_ffmpeg.rs` relit les sources et refuse `Command::new("ffmpeg"|"ffprobe")`, `hidden_command("…")`, `tools::resolve("…")`, `which("…")` ; `run-gpui.sh --test` construit d'office un `PATH` de liens sans `ffmpeg`/`ffprobe`/`ffplay` (tous les autres outils conservés, `SION_TEST_WITH_FFMPEG=1` pour diagnostiquer) → **283 passed, 0 failed, 4 ignored** ; `sion-video` lié au lite → **36 passed, 0 failed, 1 ignored** ; traductions **1167 clés**. **Check Avancé stabilisé** : cause trouvée — `preview-layout.json` conserve les clés des contrôles déjà rendus, donc sa seule présence ne prouve pas qu'une confirmation est ouverte ; le parcours lit désormais `flags["purge-confirm"]`, réessaie les clics d'action, scrolle au milieu du panneau (le bas est une barre fixe qui absorbait la molette) et attend la disparition réelle du fichier. **3 passes vertes consécutives**. Contrôles graphiques verts : inline-video, chat-media (5 scénarios), video-import (remux local, plage 5→20 s), mèmes `--require-native` (4 cas), caméra, Réglages FR/EN, contrôles (relancé une fois sur son double-clic de volume déjà connu) ; aucun `[panic]`. **CI** : job `gpui-linux-video` (cache du source/build lite, build, paquet, `check-gpui-package.py --no-gui` sous PATH sans ffmpeg, archive en artefact) validé par `yaml.safe_load`, non poussé. **Reste hors de cette machine** : validation Windows réelle (checklist du lot 9) et portabilité glibc — le binaire GPUI construit sur Manjaro exige `GLIBC_2.43`/`GLIBC_2.44` (`atan2f`, `log10f`, `acosf`, `cosh`, `sinh`…) et `libxkbcommon-x11.so.0` ; les `libav*` lite construits ici exigent aussi 2.43. Piste non implémentée : construire dans un conteneur à glibc ancienne (Debian 12 / `manylinux_2_28`, `cargo-zigbuild`) et livrer/déclarer `libxkbcommon-x11` ; le job CI Ubuntu 24.04 abaisse déjà le plancher des bibliothèques lite (glibc 2.39). Binaire debug final : `06:18:34`.

**Lot 10 « un seul FFmpeg » : distribution Linux autonome — archive 152,1 MiB, paquet vérifié sans ffmpeg, 10b mesuré à 36,7 MiB — 17 novembre.** `build-gpui-video.sh` a maintenant deux modes : `--system` (défaut dev, pkg-config, aucun téléchargement) et `--btbn` (archive : téléchargement `ffmpeg-n9.0-latest-linux64-lgpl-shared-9.0.tar.xz`, SHA-256 `a1cfccbb…404a` vérifié, `FFMPEG_DIR` + `PKG_CONFIG_PATH`, `--features ffmpeg-next/device`, `patchelf --set-rpath '$ORIGIN'`, copie du module et des sept `.so` dans `sion-gpui-libs/`). `run-gpui.sh` reste lié au FFmpeg système en dev (`SION_VIDEO_FFMPEG=btbn` pour basculer) et un `FFMPEG_DIR` hérité d'un autre lot (Windows constaté) est rejeté. `package-gpui.sh` force BtbN, **échoue** si `libsion_video.so` ou une des sept bibliothèques manque, refuse tout programme `ffmpeg`/`ffprobe`/`ffplay`, et `lancer.sh` pose `LD_LIBRARY_PATH="$here/sion-gpui-libs"` en filet. `check-gpui-package.py --no-gui` exige les sept SONAMEs et leurs `NEEDED`, vérifie que chaque `libav*`/`libsw*` de `ldd` se résout **dans** `sion-gpui-libs/` (aucune dans `/usr/lib`), puis décode réellement une fixture H.264 par `info_v1`/`play_v1` (options neuves `--fixture`, `--extract-dir`). Tailles : archive **159 456 382 o (152,1 MiB)**, SHA-256 `8ff68adc…7640` ; installée **382 680 308 o (365,0 MiB)** ; binaire strippé 182 364 928 o ; module 973 840 o ; FFmpeg 166 666 592 o (158,9 MiB). Preuves sans ffmpeg : (1) **bwrap** masquant les 51 fichiers `libav*`/`libsw*` réels de `/usr/lib` et `/usr/bin/ffmpeg` (`--ro-bind /dev/null`, PATH `/usr/bin:/bin`, `ffmpeg` → « Permission non accordée ») → `check-gpui-package.py --no-gui` sort 0, sept chemins `ldd` sous l'archive, décodage 6 000 ms 320×180 ; (2) **Docker Debian 13** (`--tmpfs /usr/local/bin`, `command -v ffmpeg` vide, `ldconfig -p | grep -c libavcodec` = **0**) → `check_v1=0`, décodage 320×180, sept libs chargées depuis `/pkg/out/sion-gpui/sion-gpui-libs` ; (3) **LD_DEBUG=libs** sur le scénario → les sept `calling init:` et `libsion_video.so` pointent vers `…/sion-gpui-libs/`, aucun `/usr/lib`. Scénario `parity-inline-video` depuis l'archive : le binaire **release** refuse `--preview` (réservé au dev), donc joué en headless avec le binaire GPUI **debug** et le dossier `sion-gpui-libs/` **extrait de l'archive**, sous Xvfb + Lavapipe et sous le masque bwrap ; deuxième passe verte (`OK in-message playback, frame changes, pause/seek, hover preview, volume/mute, fullscreen, mini, channel change and close`), la première ayant manqué le clic synthétique de mute (défaut connu). Corrections de chemins : la compilation **release** échouait déjà sur `preview_share_started/applied` (`share_options.rs`) — appels d'aperçu non compilés en release ; corrigé comme les autres hooks (`#[cfg(debug_assertions)] if self.preview_mode`) sinon aucune archive n'était produisible. **Lot 10b** : `build-ffmpeg-lite.sh` construit FFmpeg 9.0.2 `--enable-shared --disable-everything` LGPL avec la liste exacte des décodeurs/encodeurs/démuxeurs/muxeurs/filtres/BSF de `sion-video` (dav1d, vpx, opus, webp, SVT-AV1, aom, OpenH264 liés dynamiquement) ; mesuré **12,1 MiB** (12 734 672 o) + **24,5 MiB** de `.so` tiers = **36,7 MiB**, sous le critère de 40 Mo ; la suite `sion-video` liée à ce build passe **36 passed, 0 failed, 1 ignored**, les six encodeurs s'ouvrent. **Non intégré au paquet** (reste à copier les huit `.so` tiers, étendre le contrôle de paquet à leur résolution et à leurs versions, build CI) : 10a est le paquet livré, 10b la source de release. Non-régression : `--check` vert ; `--test -- --test-threads=1` → **282 passed, 0 failed, 4 ignored** ; `sion-video` système → **36 passed, 0 failed, 1 ignored** ; binaire `04:46:59`, module `04:46:32`. Limites : la release n'a pas de harnais de scénario (le preview est dev-only) ; la portabilité de l'archive n'est prouvée que pour glibc ≥ 2.28 côté module — le binaire GPUI, lui, exige la glibc de la machine de build (Debian 13 du conteneur refuse `GLIBC_2.43/2.44` et `libxkbcommon-x11`), point à traiter pour une release distribuable.

**Lot 9 « un seul FFmpeg » : Windows — module compilé, chargé et éprouvé sous Wine ; validation sur machine Windows réelle à faire — 17 novembre.** `sion_video.dll` (≈ 997 Ko) se cross-compile depuis Linux en `x86_64-pc-windows-gnu` contre le lot BtbN `win64-lgpl-shared` (SHA-256 `80b2e241…c059` revérifié) : `FFMPEG_DIR` + `BINDGEN_EXTRA_CLANG_ARGS_x86_64_pc_windows_gnu="--target=x86_64-w64-mingw32 -I…/win-stubs -I/usr/x86_64-w64-mingw32/include"`. Deux obstacles corrigés : bindgen/mingw parsait `windows.h`/AVX-512 (`__tile1024i_str`, E0587/E0080) parce que les en-têtes d3d de mingw incluent `windows.h` avant leur garde — cinq stubs d3d vides les neutralisent (créés par `build-scripts/build-gpui-video-win.sh`) ; `cargo build --example` ne construit pas une cdylib, d'où `--lib --example smoke`. `video_loader.rs` charge `sion_video.dll` sous Windows avec `LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS` (les sept DLL voisines sont trouvées) et cherche le module à côté de l'exe puis dans `sion-gpui-libs/` ; Linux inchangé (`RTLD_DEEPBIND`, même chemin). L'exécution Wine 11.19 a révélé deux défauts corrigés : `GetProcAddress` ne cherche pas dans les dépendances, donc `Decoder::libraries()` rendait `null` → nouvelle entrée `sion_video_versions_v1` (optionnelle, repli après `dlsym`) ; `avdevice_list_input_sources` sur dshow renvoyait six micros avec la C920 → filtre `media_types` puis GUID `CLSID_VideoInputDeviceCategory`, liste Wine = une caméra. Test de fumée `crates/sion-video/examples/smoke.rs` sous Wine sur la fixture H.264 : check 0, versions 63.1.102 ×3, info 6000 ms 320×180, play 1 image 640×360 (921 600 o), encodeurs `libsvtav1`/`libaom-av1`/`libopenh264`/`mpeg4` + `aac`/`libopus`, encode AV1 38 336 o puis H.264 OpenH264 29 223 o, chaque sortie relue par info/play, `cameras` = C920 seule ; `video-loader-check.exe` (module `video_loader` isolé) trouve le module aux deux emplacements et rend `ok:true`. Le binaire GPUI complet ne cross-compile pas : `webrtc-sys` 0.3.49 passe `/std:c++20` `/EHsc` à `x86_64-w64-mingw32-g++` (`linker input file not found`), limite amont sans rapport avec le module ; le job CI `gpui-windows-video` (`windows-latest`, BtbN SHA-256, build MSVC, smoke AV1+H.264, PATH sans ffmpeg, contrôle des sept DLL) est écrit et validé par `yaml.safe_load` mais pas poussé ni exécuté. `build-scripts/build-gpui-video.ps1` et `package-gpui.ps1` (archive sans `ffmpeg.exe`, refus si une DLL manque, `dumpbin` si présent) sont écrits ; `build-gpui-video-win.sh --smoke` a produit le staging (148,4 MiB) et rejoué le test sous Wine de bout en bout. Non-régression Linux : `--check` vert, `--test -- --test-threads=1` → **282 passed, 0 failed, 4 ignored**, `sion-video` → **36 passed, 0 failed, 1 ignored**, binaire `04:05:25`. Reste la checklist Windows réelle (hash, build, `where.exe ffmpeg` vide, AV1+H.264, webcam, mème, `dumpbin`) au § 8 du plan : le critère du lot n'est pas « validé Windows ».

**Lot 8 « un seul FFmpeg » : l'outil ffmpeg disparaît, le module vidéo s'affiche — 17 novembre.** `tools` ne résout plus qu'un programme : `PATHS` est un tableau à une entrée, `configure` ne lit que `ytdlp_path`, `index("ffmpeg")` n'existe plus et `tools::status()` ne teste que `yt-dlp --version` (test `tools::tests::status_reports_the_only_external_tool` : une seule clé JSON). `Preferences` perd `ffmpeg_path` ; serde ignorant les clés inconnues, un profil qui la porte encore se charge **entier** (thème, serveur, brouillons, `ytdlp_path`…), et le premier enregistrement réécrit le fichier sans elle — prouvé par `config::tests::legacy_profile_with_an_ffmpeg_path_still_loads_every_other_setting` sur un JSON réel (et `ffmpeg_path` absente du fichier réenregistré). La carte ffmpeg des Réglages avancés est remplacée par une carte **lecture seule « Module vidéo intégré »** (`advanced_settings::render_video_module_card`) : état `sion_video_check_v1` (vert « Module chargé — lecture, audio, conversion et caméra disponibles », rouge avec le message du module sinon), versions FFmpeg **réellement liées** `avcodec 63.1.102 · avformat 63.1.100 · avdevice 63.0.100` (lues par `dlsym` sur le handle du module, `Decoder::libraries()`, donc celles que `check_v1` a validées), et encodeurs utilisables `AV1 · MPEG-4 · AAC · Opus` rendus par `sion_video_encoders_v1` sous forme de codecs (un seul libellé par codec, H.264 apparaîtra sur le build BtbN où OpenH264 est présent). Aucun champ, aucun bouton Parcourir, aucun bouton de mise à jour ; le statut est calculé une fois par processus (`video_loader::status()`, `OnceLock`) et joint à `Query::Models` par `settings_backend` sous `video_module`. L'inventaire de la page À propos (dialogs.rs) ne porte plus que le champ yt-dlp ; `Event::ToolPath` et `settings-tool-*` ne connaissent plus que `yt-dlp`. Les clés natives `settings.ffmpegPath`/`ffmpegHint` sont supprimées et remplacées par huit clés `settings.videoModule*` FR/EN. `sion_video_encoders_v1` sonde désormais aussi `libopus` avec le format qu'il accepte (`s16` packed, pas `fltp`) : Opus apparaît dans la carte ; l'encodage de conversion garde sa liste d'encodeurs `f32` planaire (AAC seul), donc aucune entrée d'encodage n'est élargie. `probe_video` (mort, signé `_ffmpeg`) disparaît de `main.rs` ; le test réseau ignoré de `chat_video` ne fabrique plus de faux chemin ffmpeg. Preuves : `grep -rn '"ffmpeg"\|"ffprobe"' sion-gpui/src` **vide** ; `run-gpui.sh --check` vert ; `--test -- --test-threads=1` → **282 passed, 0 failed, 4 ignored** (dont la suite complète avec un `PATH` de liens symboliques **sans `ffmpeg` ni `ffprobe`** : 282 passed) ; `cargo test --lib` de `sion-video` → **36 passed, 0 failed, 1 ignored** (dont `lists_only_encoders_that_actually_open_here`, qui exige `libopus`) ; traductions **1167 clés** FR/EN ; `check-gpui-settings.py` FR et EN verts (carte du module contenue dans sa carte et dans le panneau 280 px, `tools == {yt-dlp}`, aucun `advanced-path-ffmpeg` ni `settings-pick-ffmpeg` tracé, aucune saisie de chemin ffmpeg) ; captures `sion-gpui/artifacts/settings-nov8/settings-advanced-module.png` et `artifacts/settings-nov8/en/advanced-module-en.png` regardées (état vert, trois versions, quatre encodeurs, texte replié sans débordement) ; `check-gpui-video-import.py`, `check-gpui-memes.py --require-native` (x11-video 3 323 ms, x11-cancel 1 235 ms, x11-gif 1 040 ms, x11-slow 1 720 ms), `check-gpui-chat-media.py` (une relance sur son `assert rows` intermittent connu) et `check-gpui-ui.py camera` verts ; aucun `[panic]`. Limite : `check-gpui-advanced.py` a été adapté (ordre des cartes, état du module, absence de champ ffmpeg) et a validé ces points, mais son parcours de purge reste instable sous Lavapipe (« Cache non vidé », puis saisie yt-dlp non reproductible d'une passe à l'autre), sans rapport avec ce lot. Restent hors exécution : `prepare-gpui-sounds.py`, fixtures et checks (lot 11).

**Lot 7 « un seul FFmpeg » : les caméras passent par le module natif — 17 novembre.** `sion_video_cameras_v1` (liste JSON `[{id,label,front}]`) et `sion_video_camera_v1` (device + options JSON + rappel de trames I420 contiguës + `cancel`) sont exportées par `crates/sion-video/src/camera.rs` (types `CamerasFn`/`CameraFn`/`CameraFrame` dans `abi.rs`, chargement optionnel dans `video_loader.rs`) ; la feature `ffmpeg-next/device` est désormais permanente dans `crates/sion-video/Cargo.toml`, donc `libavdevice.so.63` apparaît dans les `NEEDED` et `sion_video_check_v1` compare aussi `avdevice`. Linux garde l'énumération sysfs + `VIDIOC_QUERYCAP` de l'ancien chemin (le nœud de métadonnées UVC est écarté : la C920 n'apparaît qu'en `/dev/video0`, pas `video1`/`media0`) ; Windows liste le dshow par `avdevice_list_input_sources` (code derrière `cfg(windows)`, non compilé ni exécuté ici). La capture ouvre v4l2/dshow avec `input_format`/`video_size`/`framerate` issus de `sion_camera_effects::linux_camera::mode()`, décode, applique **exactement** la chaîne de l'ancien processus (`scale=…:force_original_aspect_ratio=decrease,pad,fps=30,format=yuv420p`) et rend une trame 1280×720 I420 (1 382 400 octets) par rappel. `sion-gpui/src/camera.rs` remplace l'inclusion `#[path]` de `src-tauri/src/camera_capture.rs` (jamais modifié) : mêmes types `CameraDevice`/`CameraCapture`, `Latest` + effets + `deliver_i420` inchangés, trois sites de `voice.rs` rebranchés (`Enumerate`, `toggle_camera`, arrêt). Preuves réelles sur la C920 : liste = une seule caméra (`HD Pro Webcam C920`, `/dev/video0`) ; capture de 3 s → **92 images en 3,141 s** (PTS 30,0 im/s ; la pièce sombre fait livrer ~15 im/s uniques, le filtre `fps` duplique), toutes 1280×720/1 382 400 o, plans Y/U/V 921 600/230 400/230 400 et non constants, PNG de la première image regardé (image noire valide) ; **CPU natif 0,320 s / 10,0 %** d'un cœur contre **0,34 s / 10,8 %** pour l'ancien processus `ffmpeg` sur la même fenêtre de 3 s (0,376 s/12,0 % en recopiant chaque image côté Python) ; `/dev/video99` → `-1` et 58 octets `Open camera /dev/video99: No such file or directory`, sans panique ; `fuser /dev/video0` vide après chaque arrêt et réouverture immédiate réussie. Tests : 5 tests `crate::camera` (filtre des nœuds de capture, copie I420 avec lignes rembourrées, options bornées, nœud absent, liste sans doublon) — `sion-video` **36 passed, 0 failed, 1 ignored** ; GPUI `video_loader::camera_tests` (ABI réelle, liste + erreur courte) et test ignoré `camera::tests::real_camera_reaches_the_video_source_and_releases_the_device` (module → `Latest` → effets → `NativeVideoSource`, `Drop` puis réouverture ; lancé à la main : 1 passed en 1,73 s). `run-gpui.sh --test -- --test-threads=1` → **278 passed, 0 failed, 4 ignored**, y compris sous un `PATH` de liens symboliques **sans `ffmpeg` ni `ffprobe`** (les deux tests de parsing dshow/avfoundation de `camera_capture.rs` disparaissent avec l'inclusion, remplacés par le test de filtre du module) ; `--check` vert ; `check-gpui-translations.py` **1161 clés** (aucune ajoutée) ; `check-gpui-ui.py camera` vert (capture `artifacts/camera.png` regardée, section Caméra entière). Appels `ffmpeg` restants : **lot 8 seulement** (`tools.rs` `status()` et `resolve("ffmpeg")`, `config.rs`, `settings_backend.rs`, `ui/advanced_settings.rs`, `ui/dialogs.rs`, `ui/mod.rs`), plus l'outillage hors exécution (`prepare-gpui-sounds.py`, fixtures et checks). Limites : Windows non exécuté ; débranchement réel non provoqué (nœud inexistant) ; aperçu en appel réel non couvert par les harnais ; binaire **02:30:31**, module `libsion_video.so` **02:32:42** (`--build-only` final, même source). Plan : lot 7 coché dans `docs/plan-ffmpeg-unique.md` (§ 4.4, § 7, § 8, C.7).

**Lot 6 « un seul FFmpeg » : les mèmes passent par le module natif — 17 novembre.** `sion_video_meme_v1` est exportée par `crates/sion-video/src/meme.rs` (type `MemeFn` dans `abi.rs`, chargement optionnel dans `video_loader.rs`) et `imports.rs` n'appelle plus ni `sion-inference::meme_prepare` ni `tools::resolve("ffmpeg")`. Le module sonde la source, borne le début (`total − 100 ms`) et la durée (300 ms…limite), puis prépare : **GIF** par `scale/split/palettegen(reserve_transparent=1,stats_mode=diff)/paletteuse(dither=bayer,alpha_threshold=128)` avec `format=pal8`, encodeur `gif` sur les trames `pal8` — l'alpha binaire est conservé et chaque paquet porte sa durée en centisecondes, donc un GIF à 5 im/s reste animé à 5 im/s (quantiseur fixe 6×6×6 documenté si `libavfilter` n'a pas les filtres palette) ; **vidéo** par les passes du produit via `sion_video_encode_v1` : `libopenh264` 1800/900 kbit/s puis `mpeg4` 1200/600 kbit/s à 480/360 px, `yuv420p`, AAC 96 kbit/s, MP4 `+faststart` (`libx264` absent du build LGPL, AV1 hors politique ; OpenH264 absent du FFmpeg **système** d'essai, d'où MPEG-4 ici) ; **vignette** WebP fixe `libwebp` qualité 55, ≤ 220 px, repli JPEG `mjpeg` `-q:v 4`. Le JSON de sortie est **identique au contrat `PreparedMeme`** (`video`, `mime`, `apercu`, `apercu_mime`, `largeur`, `hauteur`, `duree_ms`, `taille`) ; les bornes (`MEME_MAX_BYTES`/`MEME_MAX_DURATION_MS`/`MEME_MAX_SIDE`) vivent dans `abi.rs` et sont passées en JSON d'options (`start_ms`, `duration_ms`, `max_side`, `max_bytes`, `max_duration_ms`). Les fichiers sont créés en 0600 (`meme_<ts>_<pid>_<série>.gif|mp4` + `_apercu.webp|jpg`) et supprimés si une passe échoue ou si l'appel est annulé ; `imports.rs` transmet `MediaJob::cancellation()` (accesseur additif ; `meme_prepare` reste **intact** pour Tauri). `backend.rs` et `imports.rs` ne lisent plus `meme_prepare::MAX_BYTES`. **Bannière SVT-AV1** : `decode::initialize()` pose `SVT_LOG=1` (si absent) avant toute ouverture d'encodeur — mesuré 44 lignes de configuration → 0, les `Svt[error]` restent. Preuves : 9 tests `crate::meme` (GIF transparent, 60 im/s et dernière image, durée courte, source préservée octet pour octet, ≤ 3 Mio, ≤ 480 px, GIF 5 im/s animé, quantiseur, vignettes WebP alpha/JPEG, bornes/JSON) ; test GPUI d'ABI réelle `video_loader::meme_tests` (GIF transparent relu alpha [0,255], vidéo 10 s 480×270 bornée, 6 images relues). Tableau avant/après sur les fixtures du scratch `sion-lot6` (mêmes plages, mesures `ffprobe` une fois dans le scratch) : GIF transparent 1 459 → 1 411 o (64×64, 10 im/s, 10 images, 1 000 ms, alpha 0/255 des deux côtés) ; GIF 5 im/s 2 013 → 1 965 o (10 images, 2 000 ms) ; vidéo 12 s → 10 s 6 221 → 37 541 o (480×270, 12 im/s, 120 images, 10 000 ms ; x264 CRF 26 avant, MPEG-4 1200 kbit/s après) ; extrait 500 ms 2 896 → 9 698 o (6 images, 500 ms) ; 60 im/s 3 427 → 1 837 o (32×32, 60 im/s, 76 images, 1 266/1 267 ms, dernière image bleue). Vignettes : WebP animée 2 596/4 768/28 770 o avant, WebP fixe 222/122/796 o après (GPUI ne joue pas les WebP animés ; contrat inchangé). `sion-video` **31 passed, 0 failed, 1 ignored** ; suite GPUI **279 passed, 0 failed, 3 ignored**, y compris sous un `PATH` de liens symboliques **sans `ffmpeg` ni `ffprobe`** ; `--check` vert ; traductions **1161 clés** (aucune ajoutée). Non-régression Xvfb + Lavapipe : `check-gpui-memes.py --require-native` vert (x11-video 3 317 ms, x11-cancel 1 201 ms, x11-gif 1 049 ms, x11-slow 1 731 ms, aucun enfant ffmpeg/ffprobe), `check-gpui-imports.py` vert (memeboard et soundboard), `check-gpui-video-import.py` vert après une relance sur le clic instable `video-url` déjà connu, `check-gpui-images.py` (memeboard 1600 entrées) vert ; aucun `[panic]`. Restent : caméras (lot 7), outil/réglages `ffmpeg` (lot 8), fixtures/outillage (lot 11). Limites : vignette fixe, encodage MPEG-4 effectif ici (OpenH264 absent du système), passes MPEG-4 pilotées au débit au lieu de `-q:v 6/12`, aucun essai Windows. Binaire : **01:54:29** ; module `libsion_video.so` : **01:53:37** (`--build-only` final, même source).

**Lot 5 « un seul FFmpeg » : la conversion vidéo passe par le module natif — 17 novembre.** `sion_video_encoders_v1` et `sion_video_encode_v1` sont exportées par `crates/sion-video/src/encode.rs` (types `EncodersFn`/`EncodeFn` dans `abi.rs`, chargées en option par `video_loader.rs`). `encoders` **ouvre** chaque encodeur de la politique (256×256, `yuv420p`, 300 kbit/s) au lieu de lire `ffmpeg -encoders` et rend `{"video":[{name,codec,usable,error}],"audio":[…],"hardware":{"supported":false}}` ; `encode` décode, met à l'échelle (`swscale`, plus grand côté borné, dimensions paires, jamais d'agrandissement), plafonne la cadence (trames jetées, jamais dupliquées), convertit en `yuv420p`, encode, muxe et publie par fichier temporaire + `rename` 0600. Progression `done_us/total_us` toutes les 100 ms de média (601 rapports sur 60 s), `cancel` pollé à chaque paquet et toutes les dix images ; une annulation ne laisse ni sortie ni `.part`. Le conteneur suit l'extension (MP4 `+faststart`, MKV/WebM sinon) — la signature de §7 est conservée sans paramètre de conteneur. `chat_video.rs` garde la **politique** (budget `limite × 8 × 0,86 / durée − audio` clampé par `debit_selon_resolution`, audio 96/32 kbit/s, essais `budget` puis `budget × 2/3`, taille réelle vérifiée) et perd les **essais processus** : `ffmpeg -encoders`, l'essai `-f lavfi … -f null -`, `tools::resolve("ffmpeg")`. L'ordre effectif est `libsvtav1` → `libaom-av1` → `libopenh264` → `mpeg4`, filtré par `usable`. **Découpe MKV exacte** : quand la copie de flux ne rentre pas dans MP4, le repli assemble sans couper puis `sion_video_encode_v1` coupe et borne en une passe ; si l'encodage échoue, la coupe sur image clé du lot 4 est rejouée. Preuves sur un reel `testsrc2` 1920×1080 30 im/s 60 s + sinus AAC généré **une fois** avec le `ffmpeg` système dans `~/.hermes/cache/scratch/sion-lot5` (jamais utilisé par les tests) : 222 331 378 o (212,0 Mio) → **17 350 211 o (16,55 Mio)** en **18,6 s** avec AV1 (`libsvtav1` preset 8, `lp=4` ; 125,7 s CPU ≈ 6,7 cœurs sous `nice 15`) ou 17 300 271 o en **11,6 s** avec MPEG-4, pour une limite d'envoi de 20 Mio ; débits 2 313 et 2 306 kbit/s pour 2 291 visés (+1,0 % / +0,7 %), durée 60,01 s, et les deux fichiers sont relus par le module (1920×1080, audio=1, 720 images décodées à 12 im/s). **OpenH264 est absent** du FFmpeg système lié ici (Arch ne le compile pas) : le repli mesuré est MPEG-4, alors que le build BtbN le fournit. Tests : `sion-video` **22 passed** (8 pour `encode` : encodeurs réellement ouvrables, fichier 2 s 320×240 relu par la sonde, MPEG-4 à ±15 % du débit, 160×120 à 12 im/s, MKV, annulation sans `.part`, entrées invalides refusées, bornes de taille) ; GPUI `video_loader::encode_tests` (ABI réelle, 6 images relues) et `chat_video::tests::oversized_video_is_encoded_to_a_valid_bounded_file_using_its_actual_duration` (source 1,5 Mio produite par le module, convertie sous 700 Kio). `run-gpui.sh --test -- --test-threads=1` → **278 passed, 0 failed, 3 ignored** ; la suite complète passe aussi avec un `PATH` sans `ffmpeg` ni `ffprobe` (liens vers `python3`, `sh`, `env`, outils de base seulement), et `--check` est vert. Xvfb + Lavapipe : `check-gpui-video-import.py` vert (formats, remux local, plage longue, annulations), `check-gpui-composer.py` vert, `check-gpui-chat-media.py` vert sur ses 5 scénarios après une relance sur son `assert rows` déjà connu comme intermittent, `check-gpui-inline-video.py --backend native` vert ; aucun `[panic]`. Traductions **1161 clés** (aucune clé ajoutée). Binaire : **01:13:57** ; module `libsion_video.so` : **01:17:59** (`--build-only` final, même source). Bruit connu : SVT-AV1 v3 imprime sa configuration sur `stderr` (~30 lignes) à chaque ouverture, y compris avec `log-level=0` ; cela finit dans le journal. Appels `ffmpeg` restants par lot : 6 (`imports.rs`, `meme_prepare`), 7 (`voice.rs` caméras via le fichier partagé), 8 (`tools.rs`, `config.rs`, `settings_backend.rs`, `ui/advanced_settings.rs`, `ui/dialogs.rs`, `ui/mod.rs`) ; hors exécution, `prepare-gpui-sounds.py`, fixtures de contrôles et `check-gpui-video-import.py`. **Lot 5b (matériel) : rien n'a été fait** — `ffmpeg-next` 9 n'expose pas `hwcontext`, `encoders()` rend `hardware.supported=false` ; la décision (FFI brut vs worker jetable `sion-gpui --media-worker`) reste à prendre. Limites : Windows non exercé ; la conversion reste logicielle (pas de VAAPI/NVENC/QSV) ; un AV1 sous ~400 kbit/s ne tient pas sa cible sur un clip synthétique 320×180 (plancher de QP, mesuré identique avec le `ffmpeg` système).

**Lot 4 « un seul FFmpeg » : remux natif et `yt-dlp` sans option ffmpeg — 17 novembre.** `sion_video_remux_v1` (type `RemuxFn` dans `abi.rs`, chargée en option par `video_loader.rs`) est exportée par `crates/sion-video/src/remux.rs` : copie de flux vidéo+audio, découpe sur l'image clé précédente, MP4 (`+faststart`) ou MKV, écriture temporaire + `rename` 0600, annulation pollée à chaque paquet, progression `done_us/total_us` et dernière notification à `total_us`. MP4 accepte H.264/HEVC/AV1/VP9/MPEG-4 et copie l'audio AAC ; tout autre audio y est réencodé AAC 96 kbit/s (comme Tauri) ; une vidéo incompatible MP4 échoue explicitement et `chat_video` réessaie en MKV. MP4 garde le préroll en timestamps négatifs et l'expose en edit list, donc la durée demandée est exacte ; Matroska n'a pas d'edit list et démarre à l'image clé (jusqu'à un GOP de plus) — compromis de copie de flux documenté dans l'en-tête du module, et les plages visibles passent par MP4. Côté réseau, `sion-gpui/src/ytdlp.rs` remplace toutes les invocations : format combiné d'abord (`-f "b[height<=H]/bv*[height<=H]"`), sinon deuxième invocation `ba/b` ; les fichiers sont **découverts sur le disque** (`.part` ignoré), jamais d'après le code de sortie ni `after_move` (piège C.5), puis assemblés/découpés par le module. `--download-sections`, `--force-keyframes-at-cuts`, `--merge-output-format`, `--ffmpeg-location`, `--postprocessor-args` et `--downloader-args` ont disparu ; `--hls-prefer-native` est ajouté. L'import vidéo affiche `extVideo.fullDownload` (taille estimée) dès qu'une plage est demandée, l'import de board `gpui.ui.url_import_downloads_the_whole_media`. Preuves : 6 tests unitaires `remux` (MKV/MP4, 1,5 s → 4 s sur GOP 500 ms = 2,5 s ±100 ms dans les deux conteneurs, MP4 non aligné 2,5 s / MKV 3,0 s, Opus→AAC, audio interne, annulation sans `.part` partiel) ; test GPUI `remux_joins_and_cuts_through_the_native_module` (ABI réel, progression jusqu'à 2 500 000 µs) ; faux yt-dlp de `chat_video` : deux téléchargements + un cas combiné, aucun argument ffmpeg ; test `imports` URL audio (téléchargement entier puis coupe Opus) ; test réseau **réel** ignoré par défaut `real_short_youtube_download_is_joined_and_cut_without_ffmpeg`, lancé sur `https://www.youtube.com/watch?v=jNQXAC9IVRw` avec un `PATH` ne contenant que `yt-dlp`, `python3`, `node`, `deno`, `bun` et `tools::set("ffmpeg", "/nonexistent/ffmpeg")` → deux flux, MP4 6,000 s ±100 ms avec audio, 4,8 s. `run-gpui.sh --test -- --test-threads=1` → **277 passed, 0 failed, 3 ignored** ; `--check` vert ; traductions **1161 clés**. Xvfb + Lavapipe : `check-gpui-video-import.py` vert (remux natif 4 s avec audio ; plage 5→20 s découpée à 15 s ; aucun `--download-sections` ; annulations, portées et descendance intacts), `check-gpui-chat-media.py` et `check-gpui-composer.py` verts après une relance chacun sur leurs assertions intermittentes déjà connues ; aucun `[panic]`. Appels `ffmpeg` restants par lot : 5 (`chat_video.rs` conversion et essais), 6 (`imports.rs` `meme_prepare`), 7 (`voice.rs` caméras via le fichier partagé), 8 (`tools.rs`, `config.rs`, `settings_backend.rs`, `ui/advanced_settings.rs`, `ui/dialogs.rs`, `ui/mod.rs`) ; hors exécution, `prepare-gpui-sounds.py`, les fixtures de contrôles et `check-gpui-video-import.py`. Binaire : **00:45:17** ; module `libsion_video.so` : **00:46:36** (`--build-only` final, même source). Limites : Matroska ne peut pas rendre une plage exacte sans réencodage vidéo (lot 5) ; le réseau réel n'a été exercé que sur l'URL courte du lot 0 ; Windows non exercé.

**Lot 3 « un seul FFmpeg » : l'audio passe par le module natif — 16 novembre.** `sion_audio_decode_v1` (PCM `s16` entrelacé borné, 1/2 canaux, 48 kHz) et `sion_audio_encode_v1` (coupe `start`/`durée`, Ogg/Opus 48 kHz 64 kbit/s, 1 à 8 canaux, fichier temporaire + `rename` 0600) sont exportées par `crates/sion-video/src/audio.rs` (types dans `abi.rs`, chargement optionnel dans `video_loader.rs`). `libopus` refusant `fltp`, tout passe par `swresample` en `s16` : le downmix stéréo→mono (0,5/0,5) et les sources 5.1 reproduisent `ffmpeg`. Les quatre sites sont remplacés — `media.rs::play_clip` (son d'interface, 20 s stéréo), `settings_backend.rs::install_cue` (cue 5 s mono), `inference.rs::tts-publish` (WAV → Ogg 20 s), `imports.rs` (extrait audio d'import). Preuves : sur les fixtures du scratch, les quatre PCM décodés sont **identiques octet pour octet** à la sortie de `ffmpeg` (mêmes 576 000/3 840 000/288 000/480 000 octets, mêmes sha256, mêmes RMS et crêtes) ; les Ogg « après » sont `opus`/`ogg`, 48 kHz, mono/stéréo/5.1, 20,0065 s et 4,0065 s comme avant (TTS +5 o, extrait VBR −9 %, niveaux à 0,02 dB) ; `ffprobe` système n'a servi qu'une fois dans le scratch pour ce contrôle. 8 tests unitaires dans `sion-video` (44,1 → 48 kHz, mono, troncature, encodage relu par la sonde native, début/durée, 5.1, refus, annulation sans `.part`) ; nouveau test GPUI `video_loader::audio_tests::bounded_pcm_and_opus_use_the_native_module_only` et `imports::tests::converts_an_excerpt_without_changing_the_original` dé-ignoré (aller-retour `media_import` complet, permissions 0600). Avec un `PATH` sans `ffmpeg` ni `ffprobe`, ces trois tests passent ; `run-gpui.sh --test -- --test-threads=1` → **275 passed, 0 failed, 2 ignored** ; `--check` vert ; traductions **1159 clés**. Non-régression Xvfb + Lavapipe : `check-gpui-controls.py` (5 scénarios, dont éditeurs de son et de mème), `check-gpui-ui.py audio import-sound parity-soundboard`, `check-gpui-chat-media.py` (5 scénarios) et `check-gpui-inline-video.py --backend native` verts, aucun `[panic]`. Binaire : **00:06:13**, module `libsion_video.so` **00:05:19** (`--build-only` final, même source). Restent des appels `ffmpeg` hors audio, par lot : 4 (`yt-dlp`), 5 (conversion), 6 (mèmes), 7 (caméras), 8 (outil et réglages) ; `prepare-gpui-sounds.py` et la fixture de `check-gpui-video-import.py` sont de l'outillage hors exécution. Limites : le TTS complet (moteur + envoi Matrix) et un cue réel en session ne sont pas déclenchés par les harnais ; leurs primitives sont couvertes.

**Lot 2 « un seul FFmpeg » : le lecteur natif devient obligatoire — 16 novembre.** `Player::command`, le champ `children`, les branches processus audio et vidéo et les quatre clés locales associées sont supprimés ; `Player` porte un `Arc<Decoder>` obligatoire et `preview_frame` n'a plus de repli ni de paramètre `MediaInfo`. `memes.rs` (lecture et aperçu) renvoie `gpui.ui.native_video_module_required` par `Event::Failed` et dans le JSON de `--check-meme-overlay` au lieu d'appeler `Requete::lire` ; la préparation/encodage des mèmes reste intacte (lot 6). `backgrounds.rs` journalise l'échec du fond animé au lieu de l'avaler. `SION_GPUI_VIDEO_BACKEND` disparaît, `check-gpui-inline-video.py` n'accepte plus que `--backend native` et `measure-gpui-video.py` ne mesure plus que le natif. Preuves avec un `PATH` de liens symboliques **sans `ffmpeg` ni `ffprobe`** (Xvfb + Lavapipe) sur le binaire final : `check-gpui-inline-video.py --backend native` vert (lecture en message, images qui changent, pause/recherche, aperçu au survol, volume, plein écran, mini, erreurs et fermeture) ; `check-gpui-chat-media.py` vert sur ses 5 scénarios (documents, historique, trois visionneuses) après une relance sur l'assertion `assert rows` déjà connue comme intermittente ; `check-gpui-albums.py` vert (2 scénarios) ; `check-gpui-feedback.py background` vert ; `check-gpui-memes.py --require-native` vert sur les quatre cas X11 (vidéo, annulation 1,2 s, GIF transparent, GIF lent), aucun enfant `ffmpeg`/`ffprobe` observé ; `check-gpui-images.py` (memeboard, 1600 entrées) vert. Nouveau test `native_player_and_thumbnail_open_mp4_mkv_webm_and_av1` : `Player` rend une première image puis `preview_frame` une vignette pour H.264/MP4, HEVC/MKV, VP9/WebM et AV1/MKV sous le même `PATH` sans ffmpeg ; `--test -- --test-threads=1` → **273 passed, 0 failed, 3 ignored** ; `--check` vert ; traductions **1159 clés** (les quatre clés du chemin processus retirées). Module retiré (copie du binaire avec un `sion-gpui-libs/` sans `libsion_video.so`, module de l'utilisateur intact) : le lecteur en message affiche « Le module vidéo intégré est nécessaire pour lire les médias » (`player_id: null`, aucune image) et `--check-meme-overlay` rend `native:false` avec la même erreur, aucun `[panic]` dans les journaux. Restent des appels `ffmpeg` hors lecture, par lot : 3 (son d'interface, cue, TTS, extrait audio), 4 (`yt-dlp`), 5 (conversion), 6 (mèmes), 7 (caméras), 8 (outil et réglages). Binaire : **23:35:54** ; aucun `.rs` plus récent. Limite : Wayland réel et Windows non exercés ; le repli processus n'existe plus, donc un module absent bloque toute lecture vidéo (message explicite, pas de panne).

**Lot 1 « un seul FFmpeg » : `ffprobe` supprimé du client GPUI — et vérification d'ensemble des quatre lots — 16 novembre.** (A) Sur l'état final des quatre lots parallèles (tokens d'inscription à limite exclusive, voile commun des modales, avatar des messages groupés, débordements des Paramètres), `run-gpui.sh --check` est vert, `--test -- --test-threads=1` rend **269 passed, 0 failed, 3 ignored**, `check-gpui-translations.py` **1163 clés**, `check-gpui-modals.py` vert sur ses 5 scénarios (Paramètres du salon, visionneuse, Espace, options de partage, QR/recadreur ; aucun `[panic]`), `verify-gpui-admin.sh` vert de bout en bout (6 comptes, 1512 comptes, EN, reste admin/membre, vidéo en ligne, tests, traductions) et les contrôles graphiques Paramètres FR/EN, réglages de partage, chat, suites de messages, albums, chat-media (documents, historique, trois visionneuses), grand salon, aperçus de liens, boutons colorés, Paramètres du salon FR/EN, recadreur, Compte FR/EN, espaces FR/EN, options et flux de partage, contrôles, panneaux FR/EN, épinglés, layout ×4, disposition, autocomplétion, composeur, sondage et vidéo en ligne sont OK. Deux relances uniques : espaces EN (le clic synthétique sur `space-link-menu` s'est perdu, `space-link-option-0` absent) et layout `share-floating` (« Taille du partage » : le glisser a manqué la poignée), verts à la seconde passe ; aucun échec reproductible. (B) Lot 1 de `docs/plan-ffmpeg-unique.md` : les quatre `ffprobe` (lecteur `media.rs`, extrait `imports.rs`, conversion `chat_video.rs`, brouillon `composer_backend.rs`) passent par `video_loader::info()` / `sion_video_info_v1`, la résolution spéciale de `tools.rs` et les clés `ffprobe_*` disparaissent, l'absence de module rend la nouvelle erreur `gpui.ui.native_video_module_required`. Bornes conservées (durée > 0 là où elle l'était, dimensions ≤ 16384 ; `decode::info()` accepte 16384 px, le décodage garde 8192) ; aucune entrée `v2` nécessaire, le codec, le fps et la rotation n'étant consommés nulle part. `grep -rn '"ffprobe"' sion-gpui/src` ne rend **aucune ligne**. Trois tests purs de conversion ajoutés ; `--test -- --test-threads=1` → **272 passed, 0 failed, 3 ignored** (les tests chargent désormais le module natif depuis `target/debug/sion-gpui-libs`, plus aucun `ffprobe` en test) ; traductions 1163. Tableau avant/après sur 10 fixtures (MP4 H.264, MKV HEVC/AV1/FFV1, WebM VP9, GIF, OGG Opus, WAV PCM, rotations 90/270) : durées et dimensions identiques (OGG 1,5065 s → 1506 ms, troncature ms), sorties brutes dans `~/.hermes/cache/scratch/sion-lot1/fixtures/`. Non-régression sur le binaire du lot : chat-media (5 scénarios), vidéo en ligne natif, import vidéo, albums et composeur verts. Binaire : **22:52:37** (module `libsion_video.so` même build, sha256 `24a6a05a…`), aucun `.rs` plus récent. Limite : le mode `SION_GPUI_VIDEO_BACKEND=process` ne fournit plus de métadonnées (le lot 2 le supprime) ; aucune vérification sur un vrai GPU ni sur le compte réel.

**Select de partage corrigé, suite graphique complète repassée sur l'état consolidé des quatre lots — 16 novembre.** Le select « Encodage vidéo » de la fenêtre d'options de partage avait le défaut déjà corrigé dans Paramètres : libellé posé par `Button::label`, donc dans un `flex_none` centré, et « Automatique — le meilleur pour tous (matériel d'abord) » sortait des deux côtés du champ dans la fenêtre de 360 px. `share_options_select` et `settings_select` passent maintenant par un seul helper, `components.rs::panel_select` (largeur de libellé en paramètre : 172 px dans le panneau de 280, 238 px dans la fenêtre de 360) : champ `w_full` dans sa carte, libellé aligné à gauche dans une boîte de largeur connue, `text_ellipsis()` réel avant le chevron, menu à la largeur de ses items ; `labeled_menu` n'est pas touché. `check-gpui-share-options.py` relève `share-options-codec-label`, vérifie FR et EN son containment dans le champ avec la marge laissée au chevron, et mesure sur le PNG que les 7 px de carte de part et d'autre du champ restent unis (aucun glyphe peint dehors) ; capture `share-options-codec-menu.png` (les cinq libellés entiers dans la liste) regardée, ainsi que `share-options-codec.png` FR/EN et `settings-nov8/{,en/}audit-channel-share.png` (le rendu des Paramètres est inchangé par la factorisation). **Vérification d'ensemble** sur l'état final des quatre lots parallèles (tokens admin, voile des modales, avatars groupés, débordements Paramètres) : `run-gpui.sh --check` vert ; `--test -- --test-threads=1` → **269 passed, 0 failed, 3 ignored** ; `check-gpui-translations.py` → **1163 clés**. `verify-gpui-admin.sh` décomposé en ses étapes (build, `check-gpui-admin.py`, `check-gpui-remainder.py admin member`, `check-gpui-inline-video.py --backend native`, tests, traductions) : toutes vertes. Contrôles graphiques OK : modales ; suites de messages ; chat ; albums ; chat-media (documents/historique puis trois visionneuses) ; grand salon (pièces jointes et effectif) ; aperçus de liens ; boutons colorés ; Paramètres FR/EN (audit des cinq onglets) ; réglages de partage ; options de partage FR/EN ; partage en flux ; Paramètres du salon FR/EN ; recadreur (6 scénarios) ; contrôles ; Compte FR/EN ; panneaux FR/EN ; épinglés FR/EN ; disposition ; layout (workspace, layout-many, share-floating, layout-stack) ; espaces FR/EN ; autocomplétion ; composeur ; sondage ; vidéo en ligne (natif) ; import vidéo ; retour Compte/rail ; `check-gpui-ui.py rail parity-rail`. Quatre contrôles ont demandé une relance unique (chat-media documents sur `assert rows`, boutons colorés sur `crop-confirm`, Compte sur l'état « téléphone connecté », import vidéo sur `video-url`), verts à la seconde passe et sans échec reproductible ; aucun `[panic]` dans les journaux des scénarios. Binaire : `18:38:06` (reconstruit pour un commentaire reformulé ; `check-gpui-share-options.py` rejoué sur ce binaire : FR/EN vertes), aucun `.rs` plus récent.

**Paramètres 280 px : sélecteur « Encodage vidéo », segments « Affichage du partage » et audit des cinq onglets — 16 novembre (retours utilisateur).** (1) **Select** : `labeled_menu` (helper partagé) pose son libellé dans un `flex_none` centré, donc « Automatique — le meilleur pour tous (matériel d'abord) » débordait des deux côtés du champ dans la carte. `settings_select` a désormais son propre rendu local (`settings_parity.rs`) : libellé dans une boîte de 172 px, `text_ellipsis()` à largeur connue (vraie ellipse avant le chevron), champ `w_full` dans la carte ; la liste déroulante s'élargit à son contenu (max 500 px) et montre les libellés entiers. `labeled_menu` reste inchangé pour ses autres appelants ; le même défaut dans `share_options_select` (libellé `flex_none` de la fenêtre de 360 px) est corrigé par le helper commun `panel_select`, décrit dans le point du 16 novembre ci-dessus, et vérifié FR/EN. (2) **Affichage du partage** : les deux segments sortaient de la carte à droite ; ils sont empilés en pleine largeur (`flex_col` + `w_full`), marquage `.selected()` identique aux autres segments du panneau ; clés de trace `share-display-inline/floating` ajoutées à côté de `share-dock-*`. (3) **Audit** : cartes instrumentées (`settings-*-card`) dans `settings_parity.rs`, `settings.rs`, `appearance.rs`, `layout_settings.rs` ; `check-gpui-settings.py` défile chaque onglet de haut en bas et vérifie, pour chaque contrôle enregistré de la table carte→contrôles, containment dans sa carte et dans la bande `[panneau.x+16, panneau.droite−16]`, FR et EN. L'audit EN a trouvé un vrai débordement hors capture : la rangée « Barre latérale gauche/droite » de Général (boutons 121 px) sortait de la carte — passée en `flex_wrap`. Boutons − / + de la taille du texte instrumentés ; le bouton « Caméra » de l'onglet Audio, hors carte par construction (comme Tauri), est vérifié contre le panneau. Le `choose` des deux checks réessaie un clic sélecteur raté sous Lavapipe (3 essais bornés, état mémorisé exigé) et les clics sur interrupteurs/boutons attendent l'état attendu. Preuves : `check-gpui-settings.py` FR+EN → `OK audit : tous les contrôles des cinq onglets tiennent dans leur carte`, puis `OK paramètres` et `OK paramètres EN` ; `check-gpui-share-settings.py` FR/EN → `OK réglages de partage : défauts, mode personnalisé, plafonds conditionnels, codec…` (cartes, codec contenu/tronqué, segments empilés de largeur égale) ; `run-gpui.sh --test -- --test-threads=1` → **269 passed, 0 failed, 3 ignored** ; `check-gpui-translations.py` → **1163 clés** ; non-régression `check-gpui-disposition.py`, `check-gpui-layout.py layout-stack`, `check-gpui-controls.py` OK ; captures regardées : `settings-nov8/settings-channel-top.png`, `share-settings-nov14/parity-settings{,-en}/share-settings-{auto,custom,dock}.png`, `settings-audit/*/audit-*-{top,bottom}.png`. Binaire : `17:39:55`.

**Fenêtres modales : le voile possède la fenêtre — 16 novembre (retour utilisateur).** Constat réel : les Paramètres du salon et la visionneuse laissaient la souris (survol/clic) et la molette atteindre le fil derrière. Cause : un `absolute().inset_0()` ne bloque rien en GPUI — seules les hitboxes décident, et celles du contenu peint dessous restaient actives ; `.occlude()` (`HitboxBehavior::BlockMouse`) est la seule façon de les exclure, et il n'agit que sur les hitboxes insérées avant lui, donc la modale doit être peinte en dernier. Helper `modal_backdrop(id, teinte, on_close, cx)` dans `components.rs` : plein écran, `.occlude()`, `.on_scroll_wheel(stop_propagation)`, clic sur le fond = fermeture quand demandé ; le panneau interne garde ses `on_mouse_down`/`on_scroll_wheel(stop)` pour ne pas se refermer et laisser ses zones défiler. Converties : Paramètres du salon, nettoyage des MP, visionneuse (dialogue générique `dialog-backdrop`, donc aussi QR, formulaires, pages et lecteur), Gérer l'Espace, Choisir des salons, options de partage, éditeur de recadrage, import/édition de board, import vidéo, sondage et aperçu de message. Admin inchangé (déjà corrigé). Nouveau `check-gpui-modals.py` (+ `--modals-only`) : pour chaque modale, molette au-dessus du panneau et du fond (offset du fil et de la liste Compte inchangés via `scroll.chat_*` / `scroll.account`, contenu interne via les sondes `scroll-max/offset-*` peintes), survol d'une ligne de salon derrière (capture identique avant/après, témoin positif modale fermée), clic derrière (salon/espace actif inchangé, modale refermée) et contenu interne défilable (Paramètres, Espace, QR, zoom visionneuse). Preuves : `--modals-only` vert (5 scénarios, captures regardées : salon, visionneuse, espace, partage, QR/recadreur) ; non-régression `check-gpui-room-settings.py` FR/EN, `check-gpui-chat-media.py` (documents + 3 visionneuses, zoom/glisser), `check-gpui-albums.py` (relancé une fois : échec initial sur un clic synthétique manqué), `check-gpui-spaces.py` FR/EN (le check referme maintenant la fenêtre ouverte au démarrage avant de tester le menu contextuel : le voile bloque désormais le clic droit qui le traversait auparavant), `check-gpui-share-options.py` FR/EN, `check-gpui-image-cropper.py` (6 scénarios), `check-gpui-account.py` FR/EN, `check-gpui-controls.py`, `check-gpui-chat.py` ; `run-gpui.sh --check` vert ; `--test -- --test-threads=1` → **269 passed, 0 failed, 3 ignored** ; `check-gpui-translations.py` → 1163 clés FR/EN. Contre-preuve : `.occlude()` retiré du helper, `parity-room-settings` échoue bien sur « la ligne derrière réagit au survol à travers le voile » (le `stop_propagation` du voile suffit à bloquer la molette, l'occlusion est ce qui bloque survol et clic) ; helper restauré, build recompilé et suite verte. Binaire : `17:11:25`.

**Tokens d'inscription : un seul mode d'expiration, choisi explicitement — 16 novembre.** Constat sur le vrai serveur : « Nombre d'utilisations = 1 » + « Expiration = 30m » donnait « utilisé 0 / illimité · expire le 2026-11-16 16:38 », parce que le formulaire envoyait `--max-age 30m` seul (la durée primait en silence). Vérifié dans la source **Continuwuity v26.9.1** (`src/admin/token/mod.rs`, étiquette `v26.9.1`) : `TokenExpires` porte `#[group(required = true, multiple = false)]` et exactement quatre options — `--max-uses <u64>`, `--max-age <durée>` (`30s`, `5m`, `7d`), `--once` (« A shortcut for `--max-uses 1` ») et `--immortal` ; **aucune combinaison n'est possible**, clap refuse deux options et `commands.rs` en exige une. Le formulaire devient donc un choix segmenté « Expire après » à quatre modes exclusifs (`N utilisations` / `Usage unique` / `Une durée` / `Jamais`), dont seul le champ du mode est rendu (aucun champ pour usage unique et jamais), avec la phrase « Le serveur n'accepte qu'une seule limite par token. », un avertissement court pour « Jamais » et un résumé avant « Créer » (« Le token sera valable pour 3 inscriptions. », « … pendant 30 min, sans limite d'utilisations. », « … pour une seule inscription. », « … n'expirera jamais… »). `token_issue_command` prend `TokenMode` et ne lit que le champ du mode : `--max-uses N`, `--once`, `--max-age <durée>` ou `--immortal`, plus de priorité implicite. La ligne d'un token garde la vérité du serveur mais en unités insécables (éléments `nowrap` qui ne se coupent qu'entre eux) — « Utilisations : 0 · sans limite », « 0/1 · usage unique », « Expire le 16/11 à 16:38 » (date et heure locales, FR/EN) ou « N'expire pas » — le « 0/illimité » coupé en deux disparaît. Les clés `admin-token-*` sont purgées à chaque frame comme les autres surfaces volatiles, donc un champ démonté ne laisse pas de rectangle fantôme. Preuves : tests purs (`registration_token_commands_match_the_server_syntax` pour les quatre modes et les bornes 1–100 000, `token_form_summary_says_exactly_what_will_be_created`, `duration_labels_cover_simple_units_only`, `registration_token_detail_is_split_into_unbreakable_units`) ; `check-gpui-admin.py` crée dans chacun des quatre modes et compare la commande exacte (`--max-uses 3`, `--once`, `--max-age 30m`, `--immortal`), vérifie qu'un seul champ est peint par mode, le résumé, puis trois jetons réels (usage unique, sans limite, expiration datée) dont chaque unité tient sur une ligne ; captures `token-form-uses/once/duration/immortal`, `token-lines`, `token-lines-top`, `en-token-form` regardées. Limite : aucune création réelle sur le serveur depuis le harnais.

**Avatar et nom au premier message d'une suite, mes messages compris — 16 novembre.** La ligne de message de `chat.rs` remplaçait l'avatar par un espace de 36 px pour les messages groupés des autres, mais `mine` dessinait `avatar_tile` sans tenir compte de `grouped` : mon avatar et mon nom se répétaient à chaque message d'une suite alors que Tauri ne les peint qu'avec `showHeader` (`MessageList.tsx`, `Message.tsx`), pour tous les auteurs. Un helper `chat_avatar_slot` décide maintenant pareil pour les deux colonnes (avatar au premier message, espace de 36 px ensuite) et sert aussi à `chat_albums.rs`, où la même asymétrie existait pour un album groupé. Sondes d'aperçu `avatar-{id}` / `author-{id}` / `slot-avatar-{id}`. Preuve : `parity-chat-grouping` (trois messages de moi dont un aperçu de lien, puis deux de Camille) → un seul avatar et un seul nom par suite (ensembles `avatar-grouping-0/3`, `author-grouping-0/3`), places d'avatar de 36 px, bords droits des trois bulles identiques à 73 px du bord (capture `suites.png` regardée) ; `parity-chat-albums-grouped` (album de deux images derrière mon message) → un seul avatar et un seul nom, mosaïque alignée (capture `album-groupe.png` regardée). Nouveau `check-gpui-chat-grouping.py` (+ `--chat-grouping-only`). Non-régression : `check-gpui-chat.py`, `check-gpui-albums.py`, `check-gpui-chat-media.py parity-chat-documents parity-history-scroll`, `check-gpui-large-room.py parity-chat-attachments`, `check-gpui-link-preview.py` verts ; `run-gpui.sh --test -- --test-threads=1` → **269 passed, 0 failed, 3 ignored**. Binaire : `16:41:44`.

**Regroupement par jour, infobulle des lecteurs, rail compact et aperçus chiffrés côté appareil — vérification finale du 16 novembre.** (1) **Regroupement des messages** : `chat.rs` et `chat_albums.rs` ne regroupent plus dans une fenêtre de 5 minutes ; même auteur + même jour, comme `MessageList.tsx` (`showHeader` — un message envoyé une heure plus tard par la même personne reste dans son groupe). Aucun check n'attendait l'ancien en-tête répété après 5 min : les fixtures (2 min d'écart, même jour) passent sans changer d'assertion. (2) **Lecteurs** : le groupe `readers-stack-{id}` porte l'infobulle `chat.seenBy` (« Vu par … ») sur les avatars **et** le « +N » ; `readers-more-{id}` est tracé en mode aperçu et le constructeur d'infobulle écrit `preview-tooltip.json` (sonde `cfg(debug_assertions)` + `preview_mode`). `check-gpui-large-room.py parity-large-members` survole le `+1496` et vérifie l'identifiant du message et le texte « Vu par … Lecteur 1499 ». (3) **Rail compact** : un salon sans logo reçoit une pastille arrondie de 22 px à l'initiale (emoji et ponctuation ignorés), couleur stable FNV-1a de l'identifiant, initiale blanche en gras ; un salon vocal ajoute un badge haut-parleur de 14 px en coin, avec ou sans logo. Couvert par `initial_tests` (`room_initial`, `initial_color`). Capture `parity-rail.png` regardée : G/A/D textuels colorés, L/J vocaux avec badge, aucun chevauchement — le badge reste petit (14 px) mais lisible. (4) **Aperçus en salon chiffré** : `links::preview_source` renvoie **toujours** `PreviewPlan::Client` quand le salon est chiffré et les aperçus autorisés — l'URL ne part jamais au serveur, quel que soit « Source des aperçus » (`server`, `client` ou serveur puis appareil) ; test `preview_source_respects_the_main_switch_and_encrypted_rooms`. L'aide du réglage le dit maintenant en FR/EN (« Dans un salon chiffré, seul l'appareil visite le lien, jamais le serveur. » / « In an encrypted room, only the device visits the link, never the server. »), vérifiée sur `settings-channel-top.png` et une capture `parity-settings-en`.

Trois checks corrigés au passage, pas l'application. `check-gpui-albums.py` attend désormais que le filtre des shortcodes soit appliqué (`picker.matches < 10`) avant de cliquer `emoji-item-7` : la grille non filtrée contient déjà cette clé, donc l'ancienne attente pouvait cliquer sur sa case d'avant le filtre (échec « Réaction non transmise », reproduit deux fois). `check-gpui-large-room.py` attend une frame complète (deux lignes `message-attachmentcase-`) au lieu d'un instantané pris entre la purge des clés volatiles et leur `record_bounds` (un échec isolé, relancé vert). `check-gpui-chat-media.py` (`fitted`) attend une frame à la fois complète (`viewer-frame`, `viewer-picture`, `dialog`) et ajustée avant de mesurer : le retour de zoom était lu dans un instantané sans `dialog` (`KeyError`, deux passes), alors que la capture montre le lecteur ouvert et ajusté.

Preuves : `run-gpui.sh --check` vert ; `--test -- --test-threads=1` → **267 passed, 0 failed, 3 ignored** ; `sion-matrix --lib --test-threads=1` → **202 passed** ; `cargo check -p sion-client --lib` vert et `cargo test -p sion-client --lib link_preview` → 6 passed ; `check-gpui-translations.py` → **1146 clés** FR/EN ; `check-gpui-settings.py` (défauts et trois contrôles d'aperçu, aide FR) ; `check-gpui-chat.py`, `check-gpui-albums.py` (relancé après correctif, y compris la galerie asynchrone), `check-gpui-chat-media.py parity-chat-documents parity-history-scroll parity-viewer-portrait parity-viewer-landscape parity-viewer-small`, `check-gpui-large-room.py parity-chat-attachments` et `parity-large-members` (infobulle +N), `check-gpui-link-preview.py` (carte OG locale, salon chiffré sans carte ni requête), `check-gpui-colored-buttons.py` (Quitter/confirmation 3,79:1, corbeille 7,20:1, Utiliser 3,76:1, Démarrer 3,76:1), `check-gpui-room-settings.py` FR/EN, `check-gpui-image-cropper.py` (6 scénarios), `check-gpui-controls.py`, `check-gpui-account.py` FR/EN, `verify-gpui-admin.sh` puis `check-gpui-admin.py` (6 puis 1512 comptes, tokens création/copie/révocation) et `check-gpui-remainder.py admin member`, `check-gpui-panels.py` FR/EN, `check-gpui-pins.py parity-pins parity-pins-en`, `check-gpui-layout.py workspace layout-many share-floating layout-stack`, `check-gpui-disposition.py` FR/EN, `check-gpui-spaces.py` FR/EN, `check-gpui-share-stream.py`, `check-gpui-share-options.py` FR/EN, `check-gpui-share-settings.py` FR/EN, `check-gpui-autocomplete.py` FR/EN, `check-gpui-composer.py`, `check-gpui-poll.py`, `check-gpui-inline-video.py --backend native`, `check-gpui-feedback.py account-rail`, `check-gpui-ui.py rail parity-rail`, `check-gpui-emoji.py parity-emoji-reaction`. Binaire : `15:17:03` ; aucun `.rs` plus récent.

**Aperçus de liens : serveur d'abord, client en secours — et boutons colorés lisibles au survol — 16 novembre.** (1) **Cause des cartes absentes** : GPUI n'interrogeait que `client.media().get_media_preview()` (`/_matrix/client/v1/media/preview_url`) et peignait `None` quand le serveur ne sert pas d'aperçu — c'est le cas de sionchat.fr (Continuwuity), alors que Tauri télécharge la page côté client (`fetch_link_preview`, OpenGraph/oEmbed). Décision utilisateur (il administre le serveur) : **serveur puis client**. `Action::LinkPreview` essaie donc l'endpoint Matrix (délai 10 s conservé) ; erreur, réponse vide ou JSON sans titre/description/image mxc exploitable → repli sur `src-tauri/src/link_preview_fetch.rs`, module partagé sans dépendance Tauri inclus par `#[path]` dans GPUI (comme `screenshare_options.rs`) et utilisé par la commande Tauri, même signature et même JSON (`image` y reste convertie en data URI pour la WebView). Un refus explicite (403/404, `M_FORBIDDEN`, `M_UNRECOGNIZED`) condamne le serveur **pour la session** (une seule ligne `[Sion][liens] aperçus serveur disponibles=false`, réarmée à `Restore`/`Login`/`Logout`) ; une réponse vide ne concerne que son URL. La capability MSC4452 n'est pas exposée par matrix-sdk 0.19.1 (le `/capabilities` typé n'a pas `preview_url`), donc la détection passe par l'erreur. Garde SSRF du module partagé : http(s) seulement, localhost/.local, IPv4 privées/boucle/lien-local, IPv6 — les littéraux entre crochets (`[::1]`) passaient la garde d'origine, corrigé — redirections revalidées, HTML 512 Kio, image 2 Mio. L'image d'un aperçu serveur est un `mxc://` chargée par le chargeur média existant ; celle d'un aperçu client est http(s) chargée par `Backend::media`. (2) **Confidentialité E2EE, ajout volontaire vs Tauri** : le réglage `link_previews` reste l'interrupteur principal ; s'y ajoutent « Source des aperçus » (`server_then_client` par défaut, `server`, `client`) et « Aperçus dans les salons chiffrés » (**désactivé par défaut**, comme Element). Décision pure `links::preview_source(prefs, room_encrypted)` : interdit → `None` (aucune requête, ni serveur ni appareil) ; sinon la source choisie. Le chiffrement se lit dans `DetailsSalon.encryption` (`m.room.encryption`), chargé avec les détails du salon ; détails absents = pas d'aperçu (prudent). Les liens restent cliquables sans carte. (3) **Boutons gris au survol** : cause générique confirmée — `control()` pose `hover → p.high`, donc un bouton rempli (accent/erreur) au libellé `on_accent` (bleu foncé) devenait illisible sur le gris. `components.rs` gagne `hover_fill` (même teinte, l−0,08), `filled_control` (remplace le corps de `filled_button`), `danger_control`/`danger_button` et `switch_control` (piste d'interrupteur). Converti : `room_settings.rs:3122,3232,3253,3399,3418` (chiffrement, Quitter, confirmation, MP), `chat.rs:1453` (envoyer) + `214/243` (caméra/partage), `boards.rs:27/270/621/643` (filtre, +, éditer, supprimer), `settings_parity.rs:119/169` (interrupteurs, choix de partage), `advanced_settings.rs:413` (diagnostic), `appearance.rs:126` (pastilles d'accent), `account.rs:197` (carte téléphone), `navigation.rs:1031/1041/1067` (micro/casque/raccrocher), `share_options.rs:249` (écran sélectionné). Site admin **non modifié** (hors périmètre parallèle) : `admin_menu.rs:2910` (pastilles approuver/désapprouver, fond accent/error_container + libellé on_accent/error) — à convertir avec les mêmes helpers. Preuves : `run-gpui.sh --check` vert, `--test -- --test-threads=1` → **267 passed; 0 failed; 3 ignored**, `cargo check -p sion-client --lib` vert, `cargo test -p sion-client --lib link_preview` → 6 passed (garde SSRF, OG/oEmbed), traductions **1146 clés** FR/EN, `check-gpui-room-settings.py`, `--share-options` FR/EN, `--account` FR/EN, `--cropper`, `--settings` (défauts et trois contrôles d'aperçu), `--chat`, `--chat-media documents/history`, `--controls`, `--albums` (relancé une fois), `--large-room attachments` (relancé une fois), `check-gpui-link-preview.py` (serveur OG local : carte « Tabulus × Bâtiments × Annohead », domaine, image 80×80 réellement peinte, requêtes `['/page','/image.png']` ; salon chiffré : aucune carte, **aucune requête**), `check-gpui-colored-buttons.py` (contrastes au survol : Quitter 3,79:1, confirmation 3,79:1, corbeille d'appareil 7,20:1, « Utiliser » 3,76:1, « Démarrer » 3,76:1 ; un premier passage a manqué un survol, relancé). Captures regardées : carte d'aperçu et survols des trois fenêtres.

**Paramètres du salon et menu : copie, logo d'en-tête, Enregistrer explicite, état après mutation, occupation, adresse publiée — 16 novembre (retours utilisateur).** (1) **Copie** : « Copier le lien » écrit bien le lien `matrix.to` du salon (même `space_link` que les espaces) et affiche « Copié » ; preuve sous Xvfb par relecture du presse-papiers par l'application puis par un client X indépendant (Tk), pas seulement par le hook. Cause Wayland identifiée dans GPUI 0.2.2 : `write_to_clipboard` envoyait `wl_data_device.set_selection` avec la **série du clavier uniquement** ; une copie déclenchée par un clic de menu n'a pas de série clavier (0 ou vieille), que le compositeur peut refuser — le presse-papiers reste vide alors que le toast s'affiche. Le backend vendu utilise maintenant la série la plus récente, tous types d'entrée confondus (`SerialTracker::latest`). Non reproduit sur la session Wayland de l'utilisateur : correctif **préventif** côté protocole. `RoomCopyLink` journalise désormais le lien copié pour trier le prochain retour. (2) **Logo** : la ligne logo + « Changer l'image » quitte l'onglet Général ; la vignette 36 px de l'en-tête devient le contrôle (`room-avatar`), avec badge crayon 14 px, infobulle localisée et curseur main quand le compte peut renommer ; sans droits elle reste inerte et sans badge. `check-gpui-image-cropper.py` vérifie la vignette carrée dans `roomdlg-header` + badge, puis l'ouverture de l'éditeur. (3) **Enregistrer** : libellé « Enregistrer le nom et le sujet » (FR/EN), placé sous le Sujet, grisé tant que nom/sujet égalent les valeurs chargées et pendant l'envoi ; au succès les valeurs chargées sont mises à jour (bouton regrisé). Les champs du salon sont abonnés pour redessiner le bouton à la frappe. (4) **Identifiant** : le bouton dit « Copier l'identifiant » et copie l'ID brut (`!…`) ; le lien reste dans Accès et le partage. (5) **Type** : lecture seule + aide « Fixé à la création du salon, non modifiable ». (6) **Cause du statut « enregistré » sans effet** : la relecture de `Query::RoomSettings` lit le **magasin local** de matrix-sdk (`get_state_events`), pas le serveur ; l'événement d'état n'y entre qu'à la synchro suivante, donc la relecture immédiate renvoyait l'ancienne valeur et réaffichait l'ancienne sélection. Correctif commun à toutes les mutations : la valeur envoyée est appliquée à l'aperçu au succès et conservée dans `RoomDialog.overrides` tant qu'une relecture ne la confirme pas ; une synchro (`Event::Rooms`) relit l'aperçu (au plus une fois toutes les deux secondes), la confirmation libère l'override. Couvre nom/sujet, règle d'accès (`allow` comprise), historique, seuils et niveaux de membre, chiffrement, alias ; `Mutation::Leave` renvoie désormais `{"left": true}` (la fenêtre ne se fermait pas en réel). (7) **Occupation** : pendant `busy`, le contenu modifiable est grisé et un voile (`roomdlg-busy-shield`) absorbe les clics ; onglets et Fermer restent actifs ; le contrôle cliqué affiche « … » (`room_busy_label`). Commande d'aperçu `busy`/`idle` pour éprouver l'état sans réseau + tests purs (`room_control_enabled`, `room_save_enabled`). (8) **Adresse publiée** : alias canonique expliqué (« adresse lisible pour rejoindre le salon à la place de son identifiant »), éditable avec le droit d'écrire `m.room.canonical_alias` : champ `# … :domaine`, Publier / Retirer. Le moteur savait créer un alias (`Client::create_room_alias` / `remove_room_alias`, matrix-sdk 0.19.1) mais `sion-matrix` ne l'exposait pas : primitive `publier_alias_salon` (`PUT`/`DELETE /directory/room/{alias}` puis `m.room.canonical_alias`) ; alias déjà pris → « Cette adresse est déjà utilisée par un autre salon », adresse invalide → message dédié. Preuves : `--check` vert ; `--test -- --test-threads=1` → **256 passed, 0 failed, 3 ignored** ; `check-gpui-translations.py` → 1139 clés ; `check-gpui-room-settings.py` FR et `--english` → `OK salon` / `OK salon EN` avec les assertions neuves (copie menu relue par Tk, copie de l'ID brut, logo d'en-tête carré + badge, Enregistrer grisé→actif→grisé, `history == invited` après une relecture qui renvoie `shared`, publication/retrait d'alias, voile + « … », onglets actifs pendant l'occupation, lecture seule sans badge ni édition d'adresse) ; captures `general`, `alias-published`, `busy`, `sans-droits-*`, `en-*` regardées. `check-gpui-image-cropper.py` : scénarios compte/espace verts, scénario salon mis à jour pour la vignette d'en-tête (une passe interrompue par la charge machine, à rejouer). Binaire : `10:03:13` (dernière retouche : champ d'alias 220 px).

Mis à jour le 15 novembre 2026 (lot précédent). Branche : `feat/gpui-interface`.

**Tokens d'inscription : le vrai format du robot, 16 novembre.** `!admin token list` de Continuwuity 26.9.1 écrit `Found N registration tokens:` puis ``- `jeton` --- <source>`` (`src/admin/token/commands.rs:82-98`, `ValidToken:37-40`) ; la source d'un jeton de base est `Token created by @créateur and used N times. <expiration>` avec `Expires after N uses`, `Expires in <durée> (<RFC3339>)`, `Expired at <RFC3339>` ou `Never expires.` (`src/service/registration_tokens/data.rs:49-86`), et le HTML du `notice_markdown` est `<ul><li><code>jeton</code> --- …</li></ul>`. L'ancien analyseur ne reconnaissait que `token: X` ou une ligne réduite au jeton, d'où zéro token et un bandeau « Inscription ouverte » mensonger. `parse_token_list` lit désormais le premier mot de chaque `<li>`/puce puis créateur, usages, plafond et expiration (anciens motifs conservés en repli) ; chaque jeton affiche sa valeur en mono, « utilisé N/max » (ou `illimité`, `usage unique` si max = 1) et sa date d'expiration. Le bandeau n'annonce « ouverte » que si la réponse dit explicitement `Found 0 registration tokens` ; illisible → « inconnu » + réponse brute repliable, jamais « ouverte ». Fixture = réponse réelle à deux jetons ; `check-gpui-admin.py` couvre limitée / vide / illisible et la création, `verify-gpui-admin.sh` repasse.

**Trois lots consolidés le 15 novembre : administration, menu/paramètres du salon, défilement et recadreur.** (1) **Administration** : `verify-gpui-admin.sh` repasse en entier (authorized, large, EN, remainders admin/membre, vidéo en ligne, tests, traductions) ; les captures `token-form/created/confirm/expiry`, `create`, `create-needs-space`, `permissions-flammemob` et `en-panel` ont été regardées — panneau anglais, dialog de permissions stable, `flammemob` promouvable, tokens et confirmations lisibles, rien de rogné. (2) **Menu et paramètres du salon** : clic droit réel vérifié sur le rail large, la tuile compacte et l'onglet MP (« ouvert par clic droit », pas par le hook) ; six onglets FR/EN, payloads `edit`, `join-rule`, `history`, `power`, `unban`, `invite`, `conservation-preview`, `encryption`, `leave`, garde-fous de niveau, lecture seule sans droits, MP et nettoyage des conversations vides. Deux corrections de fond au passage : la conservation d'un salon sans droits n'affiche plus case/champ/aperçu (elle ne montrait que la durée et la mention « administrateurs seulement ») ; fermer la fenêtre rend le focus à la fenêtre, donc Échap et les raccourcis revivent. Côté harnais : attentes positives remplacées par `f.wait`, absences lues huit fois, contenu d'onglet attendu avant capture EN (deux captures étaient identiques), boutons qui bougent cliqués sur leur borne relue. Documentation : `docs/parite-salon.md` (Tauri vs GPUI vs ajouts demandés ; aucun réglage de notifications par salon dans les deux). (3) **Défilement et recadreur** : causes et mesures du paragraphe suivant ; le harnais de disposition ne vise plus des contrôles déplacés par le changement de mode (relire la borne après `settle`, 320 crans de molette au lieu de 80) et l'ouverture d'un module donne le focus à sa croix immédiatement, sans attendre un rendu qui laissait la croix précédente focalisée. `check-gpui-inline-video.py` attend la ligne d'attachement avant de comparer sa hauteur après fermeture. `share-options` remet « Options de partage d'écran » en tête du menu ⋯ pendant un partage (l'ajout des réglages du salon l'avait repoussée en troisième position). Traduction : `gpui.ui.unreadable_image` → `gpui.ui.image_unreadable` (`backend.rs`) ; `check-gpui-translations.py` est vert, **1117 clés** FR/EN, aucune clé plurielle appelée sans `count`. Preuves finales : `--check` vert ; `run-gpui.sh --test -- --test-threads=1` → **245 passed, 0 failed, 3 ignored** ; moteur `sion-matrix --lib` → **202 passed** ; `cargo check -p sion-client --lib` vert ; suite graphique complète OK (compte, recadreur, panneaux FR/EN, pins, layout ×4, disposition FR/EN, contrôles, espaces FR/EN, partages stream/options/réglages, chat, autocomplétion, composeur, albums, sondage, vidéo en ligne, retour compte/rail, salon FR/EN, administration).

**Défilement borné partout, colonne de zone sans barre, recadrage fluide — 15 novembre (retours utilisateur).** (1) **Cause du « défilement infini »** : `with_scrollbar` posait sa barre (et sa sonde) en enfant absolu de la zone défilante, décalé de `top(-offset)` pour compenser la translation du contenu. GPUI mesure la hauteur défilable sur les bornes de mise en page des enfants **directs** (`vendor/gpui/src/elements/div.rs`, `content_size` puis `scroll_max`) : la barre ajoutait donc au contenu tout ce qui avait déjà été défilé, et le maximum suivait l'offset à chaque cran. Mesuré avant : 50 crans de molette dans la liste des appareils amenaient les lignes à y = −3236 px (pouce de 45 px, `max_offset` = offset courant). Corrigé à la cause : la barre et la sonde vivent maintenant dans une **boîte de taille nulle** ancrée à l'offset (`components.rs:with_scrollbar`), qui ne rallonge plus le contenu ; `decalage` est en plus borné à la course connue, sinon le prepaint bornait l'offset sans redessiner et la barre restait décalée d'un cran. Après : 50 crans → offset 41 px = course exacte (`device-row-MONTRE` à 12 px du bas de la fenêtre), 10 crans de plus ne bougent plus rien et la hauteur de contenu publiée reste 449 px. Sonde étendue : `scroll-view-`, `scroll-total-`, `scroll-max-`, `scroll-offset-<clé>` (hauteurs pures, insensibles à la translation).
(2) **Colonne de zone sans barre** : `panels.rs` défile la colonne de modules par `track_scroll` seul, sans élément `Scrollbar` — une colonne de disposition n'en peint aucune chez Tauri, et la sienne apparaissait sur du contenu qui tenait. Les grilles internes (soundboard, memeboard) gardent la leur, au survol et seulement si elles débordent.
(3) **Recadreur fluide** : l'aperçu n'est plus reconstruit par événement de souris (l'ancien chemin : découpe + réduction 1560 → 260 + masque rond, **61 ms par événement**, mesuré 20 fois ; 20 déplacements = 1,2 s de CPU, d'où la lenteur). L'image de travail est chargée **une fois** comme texture (deux résolutions : 520 px jusqu'à zoom 2, 1560 au-delà, sans mipmaps pour éviter le scintillement), et le glisser/la molette ne font que déplacer et mettre à l'échelle la boîte par le layout (`image_cropper.rs`) : **13 ns par événement, 0 découpe CPU** (`image_crop::square` compte ses appels, publié dans `preview-crop.json` champ `crops`). Le masque rond est peint par un `canvas` (quatre secteurs bornés par l'arc, `corner_mask`), GPUI ne rognant qu'au rectangle ; la bordure d'accent reste intacte. Le rectangle envoyé est inchangé (`assert_payload` compare toujours `expected_rect`, zoom ×1,1³ et offset (60, 30)). Textures libérées à la fermeture (`release_crop`).
Preuves : `--check` vert ; `run-gpui.sh --test -- --test-threads=1` → **245 passed; 0 failed; 3 ignored** ; `check-gpui-panels.py` (FR/EN) → `OK en-têtes…` avec deux assertions neuves (aucune barre de colonne, aucune sonde de défilement, les deux modules ne bougent pas après 20 crans) ; `check-gpui-account.py` → `OK Compte FR/EN`, borne vérifiée (offset = contenu − fenêtre, contenu stable, dernier appareil aligné au bas ±1 px) ; `check-gpui-image-cropper.py` → 6 scénarios OK, `crops == 0` après molette + glisser, image déplacée par le layout (511 px de large au zoom 1,331, +59 px au glisser de 60) ; `check-gpui-layout.py layout-stack` → `OK pile : 5e carte atteinte par défilement, colonne sans barre et bornée` ; `--disposition-only`, `check-gpui-pins.py`, `check-gpui-controls.py`, `check-gpui-chat.py`, `check-gpui-share-stream.py`, `check-gpui-spaces.py`, `verify-gpui-admin.sh`, `check-gpui-inline-video.py --backend native` OK.
Deux vérificateurs corrigeaient le défaut au lieu de le mesurer : `check-gpui-spaces.py` attendait une barre sur une bibliothèque de 4 lignes (elle n'apparaissait que par le défilement infini) — la fixture `space_library_fixture` porte maintenant 12 membres et l'assertion garde son sens ; `check-gpui-inline-video.py` ouvrait les membres à `header.right − 22`, désormais occupé par le menu ⋯ du salon — l'icône est visée par essais (40/56/72) et l'ouverture vérifiée. `check-gpui-admin.py` remonte au début en essayant trois hauteurs de panneau (le point à 75 % tombait sur la liste virtualisée, qui avale la molette maintenant que la géométrie est stable). `check-gpui-translations.py` est vert : la clé `gpui.ui.unreadable_image` de `backend.rs:2728` a été remplacée par `gpui.ui.image_unreadable`, présente en FR et EN ; aucune clé plurielle n'est appelée sans `count`.

**Administration : molette confinée, création complète, permissions stables, tokens — 15 novembre (retours utilisateur).** (1) **Défilement** : le panneau (`admin-panel-root`) et le fond des fenêtres modales (`admin-dialog-backdrop`) portent désormais `.occlude()` ; la molette dans « Créer un salon », « Gérer les permissions », « Espaces, salons et MP » ou le panneau ne déplace plus le fil derrière (preuve : `chat_top` et `admin_scroll` dans `preview-interactions.json`, molette dans chaque fenêtre FR/EN). (2) **Créer un canal** : plus de zone défilante donc plus de barre inutile ; champ **Sujet** (`fields.topic`, posé par `changer_sujet` après création) et **icône** (« Choisir une image », lue par `rfd`, prévisualisée 30 px, `avatar` base64 + `avatar_mime`, appliquée après création par `changer_avatar_salon`, sans éditeur de recadrage comme Tauri ; 8 Mio, PNG/JPEG/WebP/GIF). (3) **Gérer les permissions** : cause trouvée dans `sion-matrix/src/gestion.rs` — `commande_admin` prenait le dernier message du robot dans une fenêtre de 2 s, donc `list-users` pouvait lire la réponse d'`uptime` quand santé/comptes/tokens partaient ensemble ; les commandes sont sérialisées (mutex) et la réponse est lue **après l'ancre** du dernier `event_id` (`reponse_robot`), plus jamais par horodatage ; `admin.rs::account_ids` complète avec les membres locaux des salons rejoints (comme `loadPermUsers`), donc `flammemob` reste proposé même si la réponse du robot est vide ou volée. Tests purs dans les deux crates + fixture `@flammemob:sion.test` avec trois ordres d'arrivée. (4) **Tokens d'inscription** : bouton de création inline (utilisations `--max-uses`, expiration `--max-age`, `--immortal`), copie presse-papiers, suppression avec confirmation (`!admin token revoke`), explication toujours visible (un token actif rend l'inscription sans token impossible ; sans token, la config du serveur décide) ; commandes Continuwuity vérifiées dans `src/admin/token/mod.rs` (`issue` n'accepte qu'un mode d'expiration), valeur toujours générée par le serveur. Preuves : `check-gpui-admin.py` (3 scénarios) → `OK administration…` et `OK administration EN…`, captures `panel-scroll.png`, `create.png`, `token-form.png`, `token-created.png`, `token-confirm.png`, `token-expiry.png`, `permissions-flammemob.png`, `en-panel.png`, `en-rooms.png` ; `run-gpui.sh --test -- --test-threads=1` ; `verify-gpui-admin.sh` vert ; détail dans `docs/parite-administration.md` §4.

**Liste « Espaces, salons et MP » : lignes homogènes et filtre fédéré — 15 novembre.** Les lignes de la fenêtre de gestion des salons occupent toute la largeur de la liste, partagent la même hauteur (64 px : nom, type · Espace · origine, identifiant, tous ellipsés), portent un logo 36 px à gauche (`avatar_url` mxc converti par `Backend::media_url()`, logo du salon connu ou de la hiérarchie déjà interrogée, repli sur l'icône de type) et une colonne d'actions de largeur fixe : « Gérer et explorer l'Espace » puis « Supprimer » au même x sur toutes les lignes. La confirmation de suppression est une ligne distincte sous la salle concernée, donc les lignes de salon gardent toutes 64 px. Nouveau filtre **« Autres serveurs »** (FR/EN), compté et rendu en dernier groupe sous « Tous » : une salle est fédérée quand le créateur de `m.room.create` (`sender` en v12, `creator` avant) appartient à un autre domaine que le compte ; à défaut le domaine de l'identifiant décide, sinon la salle reste locale et son sous-titre dit « Origine inconnue » — jamais de fédéré par supposition. Le serveur ne renvoie que des identifiants (`/_continuwuity/admin/rooms/list`, vérifié dans la source Continuwuity), donc `admin_rooms` enrichit `creator` et `avatar_url` depuis l'état déjà synchronisé (8 lectures en parallèle, aucune requête réseau par ligne). La confirmation d'une salle fédérée précise qu'elle n'est retirée que de ce serveur. Preuves : `check-gpui-admin.py` (3 scénarios) vérifie largeur et hauteur des lignes, x unique des « Supprimer » et leur containment, logos réellement peints (PNG analysé), compteurs et groupe fédéré hors des groupes locaux, groupe dernier sous « Tous » ; `OK administration…` pour 5 et 1512 comptes, `OK administration EN : « Other servers » filter…` ; `check-gpui-remainder.py admin member` OK ; `run-gpui.sh --test -- --test-threads=1` → 234 passed ; captures regardées : `authorized/rooms-rows.png`, `rooms-federated.png`, `rooms-bottom.png`, `federated-confirm.png`, `en/en-rooms.png`, `en/en-federated-confirm.png`, `small.png`. Reste hors de portée de la fixture : le créateur d'une salle que le compte n'a jamais rejointe n'est pas lisible par l'état local — la salle est alors classée par le domaine de son identifiant, ou « origine inconnue ».

**Silence du salon d'administration.** Le salon admin élu par le cœur
(`admin_salon()`, sans condition de droits comme `findAdminRoom()`) ne produit
plus ni pastille de non-lus — ni sur sa ligne, ni reportée sur l'espace, l'onglet
MP ou le total — ni notification système, ni son de message ; les messages du
robot `conduit`/`conduwuit`/`continuwuity` et les salles où il répond sont muets
eux aussi (`isAdminBot`, `botDansLaSalle`). `unread.rs:compter` prend le salon
admin et filtre l'expéditeur robot ; `notifications.rs:should_alert`/`should_cue`
prennent un `MessageContext` (salon, salon admin, robot présent, expéditeur) et
`mod.rs` les appelle depuis `notify_new_message` et le cue de poke. Le panneau
d'administration garde ses pastilles d'admission. Preuves : `--check` vert,
`--test -- --test-threads=1` → `234 passed; 0 failed; 3 ignored` (dont
`the_admin_room_and_the_bot_never_count_as_unread`,
`the_admin_room_and_the_bot_never_alert_or_ring`,
`admin_bots_are_recognised_by_their_exact_local_part`),
`check-gpui-remainder.py admin member` → `OK admin…`, `OK non-admin…` ; binaire
`14:23:20`. Limite : aucune capture ne peut prouver l'absence de pastille — la
fiche `parity-admin-*` ne met aucun message dans le salon admin, donc la règle
n'est tenue que par les tests purs.

**Trois lots clos le 15 novembre : Compte, Administration, Disposition — et la
suite graphique complète repasse.** (1) **Compte** (lots 1-7 de
`docs/parite-compte.md`) : appareils lus en snake_case avec badge « Session
actuelle » et suppression protégée, avatar recadré 256 px JPEG avec badge ✎ et
état d'envoi, ajout d'un téléphone par QR de bout en bout (Entrée, étapes,
décompte, régénération, sonde 3 s, état connecté), bannière de vérification
persistante (QR, comparaison d'emojis, ouverture de la Sécurité, fermeture
mémorisée), confirmation de déconnexion. Preuves :
`verify-gpui-chat-appearance.sh --account-only` → `OK Compte FR…`,
`OK Compte EN…`, `OK parity-account(-en)` ; captures `artifacts/account/01…20` et
`en-01…06` regardées ; `check-gpui-feedback.py account-rail` vert.
(2) **Administration** (lots 1-6) : pastille d'admissions peinte hors panneau sur
`header-admin`/`rail-admin` (un avis simulé la fait monter sans ouvrir le
panneau), barres de défilement sur les deux listes, création rattachée à l'Espace
actif, noms de salons résolus par `Query::SpaceHierarchy` avec confirmation dans
la ligne, « Suspendre / Réactiver » dans le menu du membre, `force-demote` et
tokens d'inscription. Preuves : `verify-gpui-admin.sh` →
`OK administration: 5 accounts…` puis `OK administration: 1512 accounts, 9
rendered rows…`, `OK admin : deux boutons…`, `OK non-admin…` ; `--admin-only`
existe désormais ; captures `artifacts/admin-nov9/{authorized,large}/*`
régénérées et regardées. (3) **Disposition** : lot décrit ci-dessous, re-vérifié
après les deux autres (`--disposition-only`, `check-gpui-layout.py
layout-stack`).

Deux défauts de fond corrigés au passage. (a) Un `#[cfg(test)] mod tests` qui
faisait `use super::*;` dans un module déjà en `use super::*` (prélude `ui`)
bouclait sur lui-même : `error: recursion limit reached while expanding
#[test]`. Reproduit puis corrigé à la cause par un import nominatif
(`account_devices.rs:281-285`) — pas de `#![recursion_limit]` ajouté, le
`json!` géant de `preview-interactions` étant déjà au bord de la limite.
(b) Dans la visionneuse, le zoom au clic et le glissement étaient morts : le
`mouse_up`/`mouse_move` posés sur la racine n'atteignent pas un overlay peint,
donc `image_pan_release` ne voyait jamais l'appui. Les écouteurs sont maintenant
sur l'image elle-même (`image_viewer.rs:214-233`) et `check-gpui-albums.py`
repasse (`OK albums : … galerie/clavier/zoom …`).
(c) Le retrait d'une réponse de sondage semblait sans effet : l'action
`UiAction::PollAnswerRemove` était bien déclenchée et le champ bien retiré
(`overlay.fields` 5 → 4, vérifié par trace), mais la purge par frame de
`preview-layout.json` ignorait les clés du formulaire — `poll-emoji-N` et
`poll-remove-N` d'une ligne supprimée restaient dans le fichier, donc
`answers()` de `check-gpui-poll.py` comptait encore la ligne et lisait « Retrait
sans effet ». Les clés du formulaire (dialogue, question, champs, emojis,
retraits, ajout, cases, échéance, envoi) rejoignent la liste volatile de
`render()` (`mod.rs`), et la séquence du scénario `parity-poll-form` est
restaurée sans instrumentation (4e réponse, retrait de `poll-remove-3`, puis
`poll-remove-2` jusqu'au minimum de deux) : `OK formulaire de sondage : …
"remove_from_three": true, "minimum_two_answers": true, "payload_answers": 2`.

**Vérification finale du 15 novembre** — `--disposition-only` (OK) ;
`check-gpui-layout.py workspace layout-many share-floating` (OK) ;
`check-gpui-controls.py` tous scénarios (OK) ; `check-gpui-feedback.py
account-rail` (OK) ; `verify-gpui-admin.sh` (OK ; un premier passage est tombé
sur `KeyError: 'admin-server-room-0'`, une lecture de trace en pleine frame sans
panique, et le second est vert) ; `check-gpui-chat.py`,
`check-gpui-emoji.py parity-emoji-reaction`,
`check-gpui-inline-video.py --backend native`,
`check-gpui-large-room.py parity-chat-attachments`,
`check-gpui-chat-media.py parity-chat-documents parity-history-scroll` puis
`parity-viewer-portrait parity-viewer-landscape parity-viewer-small`,
`check-gpui-poll.py` — tous OK ; `run-gpui.sh --check` OK,
`--test -- --test-threads=1` → 224 passed / 0 failed / 3 ignored, traductions
1039 clés FR/EN, `--build-only` OK.

**Disposition : colonne défilante, menu, aperçu de glisser et clavier — 15 novembre.**
Le lot de `docs/parite-disposition.md` est livré. (1) **P0.1** : `panels.rs`
`render_zone` fait défiler la colonne de modules (`overflow_y_scroll` +
`with_scrollbar` sur `zone-cards-{zone}` ; idem en horizontal pour haut/bas), les
cartes gardent leurs planchers et leur défilement interne — cinq modules dans une
colonne de 800 px la débordent de 96 px et la cinquième carte redevient
atteignable. (2) Le titre de `Page::Layout` est le sien (`page_title` :
« Disposition » / « Layout »), plus « Réglages ». (3) `layout_menu` retrouve le
`<select>` Tauri : fond, rayon 6, chevron, coche de la zone courante, séparateur
et groupe « Ordre ». (4) L'aperçu de glisser atténue la source, peint la **place
finale du module** (`layout::placement_position`/`placement_rect`, part de zone
et gouttière 12) et une carte de 230 px avec destination et « Relâche pour
placer ». (5) Clavier/focus : flèches de 8 px, Origine/Fin et anneau de focus sur
les poignées, quatre flèches sur la barre des espaces, Échap ferme le module
focalisé, la croix prend le focus à l'ouverture et le rend à l'ouvreur. (6) Seuil
étroit à 1100 px (`layout::NARROW_WIDTH`) au lieu de 850, sans changer le mode
enregistré ; poignée masquée orientée selon le côté. (7) La page Disposition
devient un hub instrumenté : modules (zone, ordre, visibilité), tailles des
panneaux distinguées de la navigation, largeur du menu, retour à la taille par
défaut, lien vers les fonds, portée du reset écrite, libellé du raccourci.
*Preuves* : six tests purs ; `check-gpui-disposition.py` (FR + EN) clique chaque
contrôle et vérifie `preferences.json` ; `check-gpui-layout.py layout-stack`
prouve le défilement, la barre, la taille de l'aperçu et l'annulation par Échap ;
captures `artifacts/disposition/*` et `artifacts/layout/layout-stack-*.png`
regardées. *Reste* : le miroir complet de la disposition (D7) n'est pas porté —
le rectangle final du module en tient lieu, dit dans le document ; GPUI n'a pas
d'ARIA. Xvfb + Lavapipe ne valident ni le GPU réel ni Wayland.

**Témoin d'appel : faux témoin après une coupure réseau LOCALE — 15 novembre.**
Incident du 15/11 00:04–00:06 (journal `~/.local/share/sion-gpui/logs/sion-gpui.log`,
lignes 2744–2755) : notre réseau a sauté ; LiveKit nous a rendu narkow et
picsou « déconnectés » (écarts `fantomes=[narkow, picsou]` à 00:04:15), ils sont
revenus (témoins annulés à 00:04:21/23), puis picsou a de nouveau « disparu »
seul à 00:04:46. Aucun `ParticipantConnected` n'a suivi (reprise de session) :
l'attente ouverte est restée, et à 00:04:46 + 45 s = **00:05:31 un témoin a été
publié** contre sa déclaration (`origin_ts=1794695696673`, `left_ts=1794697486164`).
À 00:05:41 `écart … hors_matrix=[@picsou:sionchat.fr]` : il était dans LiveKit
(on l'entendait) mais sa déclaration était invalidée ; client Tauri, donc
masqué jusqu'à son renouvellement (~50 min) pour tous les clients GPUI.

*Causes (code).* (a) `voice.rs` ouvrait une attente de témoin sur tout
`ParticipantDisconnected` sans regarder si NOTRE session avait bougé
(`Reconnecting`/`Reconnected` n'étaient que des changements d'état, sans
horodatage) ; (b) `RoomEvent::Reconnected` ne resynchronisait pas
`participants` depuis `room.remote_participants()` et n'annulait pas les
attentes des pairs déjà présents — une reprise ne rejoue pas leurs
`ParticipantConnected` ; (c) la publication ne relisait pas la présence dans
le SFU ; (d) `voice_people` partait de `room.voice_users`, dont la déclaration
invalidée avait disparu, et `keep_connected` ne pouvait que filtrer, jamais
rajouter.

*Correctifs.* Garde de coupure locale dans `call_witness` (événement de
connexion local horodaté dans `[coupure − 10 s, fin de grâce]`, ou ≥ 2 pairs
partis à moins de 3 s → `AnnulerCoupureLocale` + `AttentesTemoin::vider`) ;
resynchronisation `participants` et annulation des attentes à `Reconnected` ;
relecture de `room.remote_participants()` juste avant publication ;
rétractation automatique (`retracter_temoins`, même élection que la
publication, contenu `{"retracted": true}` sans `left_ts`, une écriture par
`left_ts`, journal `[Sion][vocal] témoin rétracté pour …`) — elle répare aussi
le faux témoin existant sur `!YIT4BJsKqouM_3sUh7tWhEGznv9Iterqi4jWCVBJIQo`
au prochain lancement, si picsou est dans l'appel ; affichage dans l'appel :
`ajouter_pairs_livekit` complète `voice_people` depuis le SFU avec le
nom/avatar du membre du salon.

*Preuves.* Six tests purs ajoutés (`call_witness` :
`deux_pairs_partis_ensemble_signent_une_coupure_locale`,
`un_evenement_de_connexion_local_bloque_le_temoin`,
`scenario_du_15_novembre_ne_publie_aucun_temoin`,
`vidage_des_attentes_sur_coupure_locale`,
`retractation_seulement_si_present_et_temoin_encore_actif` ; `navigation` :
`participant_livekit_masque_par_un_temoin_reste_affiche`) et un test moteur
(`appels::tests::temoin_retracte_est_ignore`). Suite GPUI **208 réussis,
3 ignorés** (`--test-threads=1`) ; moteur **200 réussis** ; `--check`,
`cargo check -p sion-client --lib` et `--build-only` verts. Rien n'a été joué
contre un vrai serveur ni une vraie coupure réseau : la rétractation du témoin
existant sera la première preuve réelle.

**Autocomplétion du composeur : mentions du salon et smileys — 14 novembre.**
La zone de saisie propose maintenant la liste flottante de `ChatInput.tsx` :
`@` filtre les membres du salon actif (nom affiché **ou** identifiant, sans
casse, huit au plus) et `:texte` les shortcodes (préfixe d'abord, puis
contenu, huit au plus, deux caractères minimum). Nouveau module
`sion-gpui/src/ui/autocomplete.rs` : détection `@(\w*)$` / `:(\w{2,})$` sur
le texte **avant** le curseur, filtres purs, remplacement au curseur et rendu
de la liste (conteneur 320 px, lignes 12 px/8 px, avatar 24 px + nom + id,
glyphe 20 px + `:shortcode:`, ligne active sur `secondary_container`, 4 px
au-dessus de la carte de saisie). Les données de smileys ne sont pas une
seconde liste : `sion-gpui/assets/emoji-shortcodes.json` est généré du même
emojibase `github.json` que `EMOJI_DATA` (1 913 entrées, même ordre), donc
`:sm` propose exactement `small_airplane … smiley`.

*Touches.* Entrée, Tab, haut/bas et Échap sont liés par l'Input dans son
propre contexte (`KeyBinding` sur `enter`/`tab`/`up`/`down`/`escape`) : un
écouteur d'élément ne les voit jamais. La liste est donc lue par
`App::intercept_keystrokes` (enregistré une fois au premier `render`),
`stop_propagation` empêchant l'envoi du message ou l'insertion d'un saut de
ligne ; ↑/↓ tournent en boucle, Entrée **ou** Tab insèrent sans envoyer, Échap
ferme. Pas de `try` ni d'assertion désactivée dans le harnais.

*Envoi d'une mention : identique à Tauri, et fait par le moteur.* GPUI insère
le seul texte `@NomAffiché ` ; `envoyer_texte_transaction`
(`src-tauri/sion-matrix/src/emission.rs:57`) appelle `envoi::texte` →
`envoi::mentions` (`envoi.rs:21`), qui produit `formatted_body` avec les liens
`https://matrix.to/#/@id:serveur` et `m.mentions.user_ids` (MSC3952) en
retrouvant les noms rejoints dans le salon. Aucun client ne construit donc de
charge de mention : le texte suffit, et les deux clients émettent le même
événement.

*Liste, position et fraîcheur.* Elle est peinte en `gpui::deferred` au-dessus
de la carte, ancrée par un conteneur de hauteur nulle : la carte de
conversation est `overflow_hidden`, une liste simplement absolue y serait
rognée. `sync_autocomplete` réévalue la requête à chaque frame (le curseur
bouge sans événement `Change`), comme `handleChange` que Tauri rappelle depuis
`onSelect` ; Échap ferme et la frappe suivante rouvre, mais ramener le curseur
sur la même requête la rouvre aussi (comportement Tauri). Le bouton « @ » insère
le marqueur et ouvre la liste (Tauri : `inserer("@")`), et porte enfin une
infobulle `chat.mention`. Si le salon n'a pas encore ses détails, la requête
`Action::MemberDetails` existante est relancée : la portée reste **les membres
du salon actif**, comme Tauri, sans extension à l'espace.

*Preuves.* Quatre tests purs (`ui::autocomplete::tests`) : détection (mention,
smiley, curseur au milieu, deux caractères minimum), filtre/tri/limite huit,
priorité préfixe, remplacement et nouvelle position du curseur. Suite GPUI
**202 réussis, 3 ignorés** (`--test-threads=1`). Nouveau
`build-scripts/check-gpui-autocomplete.py` (branche `--autocomplete-only`), FR
et EN verts sur `parity-autocomplete[-en]` : « @a » → 4 membres filtrés, liste
au-dessus de la saisie (écart 4 px, largeur de la carte, hauteur ≤ 320 px),
↓ ↓ puis Entrée → `@Aperçu ` sans envoi, « :sm » → 8 shortcodes puis Tab →
🛩️, « :joy » → `joy`, `joy_cat`, `joystick` puis Tab → 😂, Échap ferme sans
toucher au texte, bouton « @ » ouvre puis clic sur une ligne insère. Captures
`autocomplete-mentions[-en].png` et `autocomplete-emoji[-en].png` regardées :
liste entière (non rognée), avatars/initiales, noms + identifiants complets,
glyphes couleur, ligne active surlignée. Traductions : 975 clés FR/EN.
Aucun `[panic]` dans les journaux de ces scénarios ; `--build-only` vert.
Reste : la liste défile sans barre visible au-delà de 320 px (huit lignes de
mention), le survol souris ne déplace pas la ligne active (Tauri non plus),
et rien n'est vérifié sur Windows/Wayland ni sur un vrai salon.



**Régressions des checks : épinglés vides, partage flottant et titre de module — 14 novembre.**

*Épinglés verticaux vides (`check-gpui-pins.py parity-pins`, « Liste absente »).*
L'en-tête affichait « 6 épinglés », `pins-body` mesurait 358 × 754, mais aucune
carte `pinned-*` n'était peinte. Mesure instrumentée : la `uniform_list` de
`sion-gpui/src/ui/pins.rs` recevait un viewport de **346 × 0 px** alors que son
contenu mesurait 346 × 432 px (6 × 72 px) ; la plage visible était donc vide.
Hunk fautif : dans `sion-gpui/src/ui/panels.rs`, le lot d'en-têtes a remplacé le
conteneur de cartes
`.when(!horizontal, |d| d.flex_col().overflow_y_scroll())` par
`.when(!horizontal, |d| d.flex_col().min_h_0())`. Le wrapper de la liste
(bloc simple) ne transmettait plus de hauteur définie à la liste virtualisée ;
avec le seul ancien hunk restauré dans le reste identique, la même liste mesure
346 × 748 et les 6 cartes se peignent (preuve par bascule). Correctif : le
wrapper de la liste verticale est devenu `flex().flex_col().flex_1().min_h_0()`
dans `pins.rs`, la liste possède le reste de la hauteur. Vérifié aussi :
`parity-pins-bottom` (branche horizontale) vert, 6 cartes.
Deux défauts trouvés en rejouant ce scénario : (1) l'offset du contenu d'aperçu
(`scroll_handle("message-preview-content")`) survivait d'un aperçu à l'autre :
rouvrir un message court après en avoir fait défiler un long l'affichait déjà
défilé, hors de sa boîte (le corps paraissait vide) — remis à zéro à
`open_message_preview`. (2) `check-gpui-pins.py` lisait `preview-layout.json`
au milieu d'une frame (purge des clés volatiles avant leur `record_bounds`) :
`bubble-old-text` n'était présent que **14 lectures sur 60** ; le script lit
maintenant des instantanés cohérents (`snapshot`, jamais pour constater une
absence). Aucune assertion retirée.

*Partage flottant : réintégration et redimensionnement (`check-gpui-layout.py
share-floating`, « Réintégration du partage » / « Taille du partage »).* Le lot
partage a ajouté des commandes dans la barre d'onglets (curseur, PiP) ; le
bouton de réancrage n'est plus le dernier. Mesure : `share-dock` occupe
`[1280, 117, 36, 40]`, la fenêtre se termine à x = 1353, et l'ancien clic
« bord droit − 35 » tombait à x = 1318, soit **dans `pip-<clé>`** (1317–1353) :
il ouvrait le PiP et le partage restait flottant. Le redimensionnement, lui,
échouait par intermittence parce que le rectangle dessiné était lu avant que la
peinture ne suive l'état persisté (le glisser suivant partait de l'ancien coin).
Correctif : `record_bounds("share-dock")` et `("share-pip")` en mode aperçu
(`shares.rs`), le harnais clique le rectangle du bouton (contenance dans la
fenêtre assertée) ; lectures stables sur deux frames identiques ; attente que
le rectangle dessiné suive `share_rect` après déplacement et redimensionnement.
Fonctionnalité du lot conservée (PiP, curseur). Verts : `workspace`,
`layout-many`, `share-floating` ; `share-stream` et `share-options` (FR/EN)
rejoués verts.

*En-têtes de modules : titre entier, compteur à droite.* Le titre n'est plus
ellipsé. GPUI 0.2.2 ne sait pas ellipser un texte `nowrap` : avec
`whitespace_normal` + `text_ellipsis()` un titre plus large que sa boîte passait
à la ligne suivante, cachée par la hauteur d'une ligne (« Messages épinglés »
n'affichait que « Messages ») ; avec `whitespace_nowrap` + `text_ellipsis()` il
ne peignait plus que « … ». Le titre est donc peint tel quel à sa largeur
naturelle (`min_w_0`, `overflow_hidden`, `whitespace_nowrap`) dans
`panels.rs` : soundboard/memeboard en colonne mesurent 75 / 74 px, sans perte
(« shortfall » 0). Pour leur rendre cette place, la pastille de compteur descend
à droite de la ligne de sous-titre `boards.voiceContext` (sous-titre à gauche
`flex_1` + `line_clamp(1)`, pastille `flex_shrink_0` + `whitespace_nowrap`) ;
pins, membres et disposition horizontale gardent la pastille dans l'en-tête,
après le ressort `flex_1` et avant le menu de disposition. En dessous des
largeurs minimales testées, le titre serait rogné au bord plutôt qu'ellipsé :
limite de GPUI 0.2.2, dite et assumée. Preuve : `check-gpui-panels.py` sur
`parity-boards-stack` **FR et EN** (`parity-boards-stack-en` ajouté) ; sonde
`panel-natural-*` hors flux (même texte/police) comparée au rectangle visible
(`|titre − naturel| ≤ 1 px`), pastille absente de l'en-tête, contenue dans la
ligne de sous-titre, à droite du texte, sans recouvrement ; menu 90 px et croix
26 px intacts ; captures `boards-stack.png` et `boards-stack-en.png` regardées.
Le panneau Épinglés (358 px) affiche « Messages épinglés » en entier puis
« 6 épinglés ».

Vérifié à la fin de ce lot : `--check` propre ; tests GPUI **198 réussis,
3 ignorés** (`--test-threads=1`) ; `check-gpui-pins.py` (`parity-pins`,
`parity-pins-bottom`), `check-gpui-layout.py` (3 scénarios),
`check-gpui-panels.py` (FR/EN), `check-gpui-share-stream.py`,
`check-gpui-share-options.py` (FR/EN) verts ; traductions OK (974 clés) ; aucun
`[panic]` dans les journaux de ces scénarios ; `--build-only` vert.

**Partage d'écran, lot 3 : fenêtre d'options et badge « Sans son » — 14 novembre.**
La fenêtre d'options de partage de Tauri (`ScreenShareOptionsModal.tsx`) est
portée dans `sion-gpui/src/ui/share_options.rs` (`share_options` sur `SionApp`,
clé `share-options-dialog`) et rendue à la racine de la fenêtre : scrim, clic
dehors qui ferme, clic dedans qui ne ferme pas, Échap qui ferme. Le bouton
partage de l'en-tête ne démarre plus directement : il ouvre la fenêtre
(`UiAction::Share` → `ShareOptions(false)`) ; pendant un partage il arrête, et
pendant un démarrage il annule comme avant. Blocs dans l'ordre du modal Tauri :
titre, écran à partager (Windows seulement : `share_monitor_picker` +
`cx.displays()`, index mémorisé dans `share_source_index`), carte « Qualité
automatique » + description dont la bascule en personnalisé déplie les
réglages avancés, encodage vidéo (select + aide du codec), « Réglages
avancés » repliable (résolution, cadence, `advancedHint`), son du partage,
curseurs des viewers + description, aide du bas, Annuler / Démarrer (ou
Appliquer). **Tauri écrit chaque contrôle immédiatement dans son store
Zustand** (`setScreenShare*` persistés) : le port reproduit exactement ce
modèle (les contrôles passent par `ToggleSetting`/`SettingValue`/`ShareMonitor`,
qui persistent), donc « Annuler » ferme sans revenir sur les valeurs et sans
démarrer, et la fenêtre ne garde en local que le mode édition et le repli.
**Appliquer** en cours de partage (`voice::apply_share`, fonction pure
`share_apply_decision`) : rien à faire / son à chaud (`set_share_audio_live`,
sans relance) / republication de la piste vidéo sur la **même**
`NativeVideoSource` (`republish_share_video` : nouvelle piste publiée puis
ancienne dépubliée, nouveaux plafonds transmis au fil de capture par
`ShareLimits` atomiques) sans rouvrir de sélecteur d'écran ; seul un changement
d'écran relance la capture (`ShareApply::Restart`). Tauri, lui, arrête puis
redémarre le partage. Badge « Sans son » : `VoiceSnapshot.share_audio_missing`
vrai quand le son était demandé mais que `start_share_audio` a échoué → pastille
`⚠ screenShare.noAudio` dans l'en-tête avec l'aide `screenShare.audioNotCaptured`
au survol, retirée dès que la piste audio repart. ⚙ dans l'en-tête et entrée
`screenShare.title` du menu ⋯ rouvrent la fenêtre en édition (« Appliquer »).
Vérifié : `run-gpui.sh --check` propre ; tests GPUI **196 réussis, 3 ignorés**
(nouveaux : `appliquer_decide_rien_sans_relance_ou_republication`,
`les_plafonds_vivants_suivent_appliquer_sans_rejouer_la_capture`,
`l_ecran_choisi_ne_s_applique_que_sur_windows`,
`le_choix_de_l_ecran_n_existe_que_sur_windows`,
`l_ecran_principal_est_celui_a_l_origine`,
`le_bouton_principal_dit_demarrer_ou_appliquer`) ; nouveau
`check-gpui-share-options.py` vert en **FR et EN** (ouverture sans démarrer,
Annuler sans démarrage ni retour, personnalisé qui déplie les plafonds, codec
H.264 + 720p/30, Démarrer, badge « Sans son », ⚙ + Appliquer sans relance,
entrée du menu ⋯, Échap ; `share-options-{auto,advanced,badge,editing}.png`
dans `sion-gpui/artifacts/share-options-nov14/{parity-share-options,parity-share-options-en}/`) ;
`--share-settings-only` et `--share-stream-only` verts (non-régression) ;
traductions OK (974 clés) ; aucun `[panic]` dans les journaux de ces scénarios.
Non vérifiable sous Xvfb : la publication et la republication réelles (pas de
session LiveKit), le sélecteur d'écran Windows (code compilé, jamais exécuté),
et le badge avec un vrai échec de capture système — l'état de partage du
harnais est simulé et déclaré comme tel. À valider sur le binaire par
l'utilisateur : partage réel, changement de codec/résolution en cours de
partage, puis retour au son.

**Partage d'écran, lot 2 : réglages dans Paramètres → Canal, overlay et volumes — 14 novembre.**
Les réglages du modal Tauri `ScreenShareOptionsModal.tsx` vivent désormais dans
la carte « Partage d'écran » de Paramètres → Canal
(`render_share_settings` dans `sion-gpui/src/ui/settings_parity.rs`, clé
`share-settings-card`) : qualité automatique (plafond 1440p/30) ou
personnalisée, résolution et cadence affichées **uniquement** en mode
personnalisé, codec + texte d'aide (auto → h264 matériel, comme Tauri sans
capacités échangées), son du partage, curseurs des spectateurs. Défauts et
normalisation dans `sion-gpui/src/config.rs` (`share_system_audio: true`,
`share_quality_mode: "auto"`, `share_resolution: 1080`, `share_framerate: 15`,
`share_codec: "auto"`, `share_cursor_overlay: false`). Côté publication,
`include_cursor` reste vrai sur le chemin de capture
(`voice.rs` : `partage_capture_prefs` / `prepare_share_capture`), l'overlay
natif n'étant créé que si `overlay_visible(enabled, sharing)` est vrai : le
réglage se bascule en cours de partage, sans le relancer. Le volume du partage
(curseur 0-100 %, zéro coupe) est le même contrôle sur la tuile, la mosaïque et
le plein écran ; l'AFK est émis et reçu (`sion-afk`), et chaque (re)configuration
du traitement audio journalise ses paramètres.
Côté Tauri, après le déplacement de `cursor_overlay.rs` (inclus par `#[path]`
des deux côtés), les deux commandes du front sont des wrappers
`#[tauri::command]` dans `src-tauri/src/lib.rs` (`cursor_overlay_open` →
`bool`, `cursor_overlay_close`) enregistrés dans `generate_handler` ;
`src/services/cursorOverlayService.ts` appelle exactement ces deux noms avec la
même signature.
Vérifié : `cargo check -p sion-client --lib` propre ; tests `sion-client --lib`
`cursor_overlay` 7/7, `screenshare_options` 8/8, `voice_engine` 50/50 (1
ignoré) ; `run-gpui.sh --check` propre et **tests GPUI 190 réussis, 3 ignorés**
(dont `le_curseur_de_volume_coupe_a_zero_et_reactive_au_dessus`,
`overlay_des_curseurs_seulement_pendant_un_partage`,
`preferences_partage_auto_et_custom`) ; nouveau
`check-gpui-share-settings.py` vert en **FR et EN** (défauts, bascule
automatique/personnalisé, plafonds absents puis présents, codec H.264, son,
curseurs, `share-settings-{auto,custom,auto-retour}.png` dans
`sion-gpui/artifacts/share-settings-nov14/{parity-settings,parity-settings-en}/`) ;
`check-gpui-share-stream.py` vert (volume tuile/plein écran 0/25/50/75 %,
coupure, PiP, 120 images) ; `check-gpui-controls.py` vert sur ses 5 scénarios
(éditeurs, rail, menu de participant, raccourcis) ; traductions OK (965 clés) ;
aucun `[panic]` dans les journaux de ces scénarios ; `--build-only` vert
(`src-tauri/target/debug/sion-gpui`, 18:23:51).
Deux défauts corrigés en chemin : (1) les **quatre boutons de cadence
débordaient de 13 px** hors de la carte (largeur minimale 56 px × 4 + gouttières
> 216 px utiles) — `min_w(0)` et `px(4)` dans `share_choice`, la carte reste
contenue ; l'assertion de contenance du check l'a prouvé. (2) le harnais
`check-gpui-settings.py` échouait sur `default-channel` : `show()` rendait un
rectangle vieux d'une image après le dernier cran de molette (mesuré **63 px**
d'écart), le clic tombait à côté et le menu ne s'ouvrait pas. Ce n'est pas une
régression applicative — clic sur le rectangle frais : le salon
`!preview-3:sion.test` est bien mémorisé. `show()` attend maintenant que le
rectangle soit stable sur deux lectures, et `check-gpui-share-settings.py` lit
des instantanés cohérents (`snapshot`), la trace étant réécrite plusieurs fois
par image (la carte manquait 2 lectures sur 50). `--share-settings-only` et
`--share-stream-only` ajoutés à `verify-gpui-chat-appearance.sh`.
Non vérifiable sous Xvfb : la fenêtre d'overlay réelle (transparence,
click-through et capture par le compositeur), l'AFK avec un vrai pair, et le
sélecteur de source Windows, non porté (GPUI prend la première source
énumérée). À valider sur le binaire par l'utilisateur : partage réel avec
curseurs des spectateurs, volume dans la tuile et le plein écran, bascule
auto/personnalisé sans relancer le partage.

**WebRTC GPUI : collision Opus du BUNDLE et « Unable to set recording device » corrigées — 14 novembre (nuit).**
Deux erreurs n'existaient que dans GPUI, le puits `sion-gpui/src/webrtc_log.rs`
venant de rendre visibles tous les WARN/ERROR de libwebrtc.
(1) `sdp_offer_answer.cc:575 A BUNDLE group contains a codec collision ...`
entre un Opus `usedtx=1` et le même payload type 111 sans `usedtx` : le micro
GPUI publiait avec les défauts du SDK Rust (`dtx=true`, `red=true`) alors que le
son du partage publie `dtx=false`. `mic_publish_options` (source Microphone,
`dtx=false`, `red=false`, commentaire « Match JS microphone publish options »)
a été déplacé de `voice_engine` vers le fichier partagé
`src-tauri/src/screenshare_options.rs`, ré-exporté sous le même nom par
`voice_engine` et utilisé par les deux publications micro GPUI (jonction et
changement de qualité dans `voice_settings.rs`). Le son du partage et la caméra
étaient déjà alignés sur Tauri.
(2) `adm_helpers.cc:64 Unable to set recording device.` : WebRTC n'initialise
le moteur vocal qu'à la **première PeerConnection**
(`ConnectionContext::AddRefMediaEngine` -> `adm_helpers::Init` ->
`SetRecordingDevice(0)`), et l'ADM PulseAudio renvoie -1 quand
`_recIsInitialized` est déjà vrai (`SetRecordingDevice` dans
`audio_device_pulse_linux.cc`). GPUI démarrait la capture avant
`Room::connect` ; Tauri rejoint d'abord. `connect()` utilise désormais
`prepare_audio` (ADM + choix des périphériques, capture arrêtée, capture
résiduelle libérée) avant la salle, puis `activate_audio` après la création de
la PeerConnection (réapplique les périphériques que `adm_helpers::Init` vient
de remettre au défaut, puis `start_recording`) juste avant de publier le micro.
`initialize_audio` reste la variante « compteur des réglages » qui démarre la
capture hors appel.
Filtrage : `webrtc_log.rs` classe chaque message (fonction pure `classify`) —
ERROR toujours relayée mais dédupliquée par `fichier:ligne` (première
occurrence puis compteur toutes les 60 s), WARN relayé seulement pour
`desktop_capturer`, `screencast_portal`, `xdg_desktop_portal_utils`,
`shared_screencast_stream`, `base_capturer_pipewire`, `vaapi*` et
`screen_capture*` (sinon debug), messages bénins connus (latence PulseAudio,
feedback TWCC, candidats, DataChannel, STUN IPv6, SDP munging, histogrammes
APM, transport audio) abaissés en debug même en ERROR, jalons portail INFO
conservés. `SION_WEBRTC_LOG=all` réaffiche tout, sans déduplication.
Vérifié : `run-gpui.sh --check` propre ; tests GPUI 177 réussis, 3 ignorés
(nouveaux `prepare_audio_laisse_la_capture_arretee_pour_le_moteur_vocal`,
`l_adm_refuse_un_changement_de_micro_pendant_la_capture` et
`webrtc_log::tests::*`) ; tests `sion-client --lib` du module partagé 8/8
(dont `mic_publish_options_desactive_dtx_et_red`) et `voice_engine` 50/50 ;
`cargo check -p sion-client --lib` propre. À vérifier sur le binaire par
l'utilisateur : une jonction réelle ne doit plus afficher aucune des deux
lignes, et le micro sélectionné doit rester celui des réglages après la
jonction.

**Partage d'écran Wayland : portail ScreenCast réparé — 14 novembre (soir).**
Le partage démarrait puis n'envoyait aucune image (`0 images poussées`) sans
même ouvrir le sélecteur KDE. Cause prouvée : libwebrtc pose la première
moitié du portail sur un contexte GLib privé, mais la seconde (`SelectSources`,
`Start`, `OpenPipeWireRemote` et leurs abonnements) depuis un rappel de signal,
où GLib retombe sur le contexte **global par défaut**. Tauri fonctionne parce
que GTK itère ce contexte ; GPUI n'avait aucune boucle GLib. Correctif :
`sion-gpui/src/portal_glib.rs` itère le contexte par défaut sur un fil dédié,
démarré au premier partage avant `DesktopCapturer::new`. Ajout du puits de logs
WebRTC (`sion-gpui/src/webrtc_log.rs`, lignes `[webrtc]` dans le journal),
journal des erreurs temporaires avec délai de 120 s et message localisé
`gpui.ui.share_selector_never_answered`. Sonde `--check-portal-screencast`
(A/B sans/avec boucle : sans, arrêt sur `Requesting sources`, 0 image ; avec,
séquence complète et image PipeWire 5120x1440). Preuves, `dbus-monitor` et
reste à valider (dialogue KDE + image chez un pair) :
[`docs/incident-portail-partage-2026-11-14.md`](incident-portail-partage-2026-11-14.md).

**Correctif crash VAAPI du partage — 14 novembre (soir).**
Le partage GPUI abortait au premier `vaRenderPicture`
(`*** buffer overflow detected ***` dans radeonsi). Cause prouvée : décalage
`<< 32` indéfini dans `bitstream_put_ui` du wrapper VAAPI, replié sur zéro par
clang `-O1+`, d'où un SPS sans préfixe Annex-B et un `memcpy` de 4 octets dans
un buffer de 0 octet côté Mesa. Correctif dans
`src-tauri/vendor/webrtc-sys/src/vaapi/vaapi_h264_encoder_wrapper.cpp`
(mot complet explicite + refus des en-têtes empaquetés malformés), sonde
d'encodage en sous-processus `--probe-vaapi-encode=WxH` avec cache
(Mesa/noyau/taille), repli H264 logiciel + message localisé, et
`SION_SHARE_ENCODER=software|hardware`. Détail, pile et reproduction :
[`docs/incident-vaapi-partage-2026-11-14.md`](incident-vaapi-partage-2026-11-14.md).

**Partage d'écran, lots 1-3 : publication Tauri, démarrage non bloquant, cadence fixe — 14 novembre.**
`src-tauri/src/screenshare_options.rs` (nouveau, sans dépendance Tauri) regroupe
`screenshare_publish_options`, `ScreenShareConfig`, `screenshare_config` et
`fit_screenshare_dimensions` ; `voice_engine` les ré-exporte sous leurs anciens
noms et `sion-gpui` inclut le même fichier par `#[path]` — plus de copie
divergente. Le partage GPUI publie donc avec `screenshare_publish_options` :
simulcast coupé, h264/av1 en encodeur matériel, vp8/vp9 en automatique, débit
issu de la table Tauri (16 Mb/s en auto 1440p/30) et non plus de
`share_bitrate` — conservé en serde pour relire les profils, mais plus lu à la
publication. Nouvelles préférences `share_quality_mode` (`auto` par défaut,
plafond 1440p/30 comme `useAppStore.ts` ligne ~255) et `share_codec` (`auto` par
défaut = h264 matériel : le port n'échange pas encore `sion-media-caps`, et
Tauri lui-même replie sur h264 face à un pair inconnu ; un `av1` explicite
replie aussi tant que les capacités ne sont pas confirmées). Démarrage non
bloquant : `toggle_share` marque `share_starting` sous verrou bref, exécute
`DesktopCapturer::new` + `get_source_list` (portail Wayland, jusqu'à 60 s) dans
`spawn_blocking` hors session, puis ne reprend le verrou que pour publier, avec
un jeton `share_attempt` qui invalide un démarrage annulé (second clic) ou un
départ d'appel ; refus du portail = état remis à zéro et message localisé
(`gpui.ui.share_failed`, clés FR/EN). Le bouton de partage affiche l'état
« démarrage » (fond d'accent, tooltip « Démarrage du partage d'écran… »).
Capture sur horloge fixe (`prochaine_echeance`, échéances manquées sautées sans
rafale) et journal toutes les 10 s
`[Sion][partage] cadence demandée=… obtenue=…` avec les images réellement
poussées.

Vérifié : `run-gpui.sh --check` propre ; tests GPUI 163 réussis, 3 ignorés
(nouveaux `clic_partage_arrete_annule_ou_demarre`,
`echeancier_cadence_ne_derive_pas_et_ne_rattrape_pas_en_rafale`,
`preferences_partage_auto_et_custom`,
`screenshare_publish_options_marque_la_source`,
`screenshare_config_respecte_menu_et_ratio`,
`fit_screenshare_dimensions_arrondit_au_pair_sans_agrandir`,
`resolve_share_codec_replie_comme_tauri_sans_capacites`) ; tests
`sion-client --lib` 6 réussis sur le filtre partage (les deux tests déplacés y
passent) ; `cargo check -p sion-client --lib` propre ; `check-gpui-share-stream`
vert ; traductions OK (944 clés) ; `--build-only` vert
(`src-tauri/target/debug/sion-gpui`, 12:19). Au passage, la cible de test
`sion-client --lib` ne compilait plus à HEAD (test `meme_pop` sans import de
`image_depuis_rgba`) : import de test ajouté, sans effet sur le binaire.

À vérifier par l'utilisateur sur le binaire : le sélecteur Wayland réel (refus
et annulation au second clic), la ligne
`[Sion][partage] codec=… disponibles=…` pour confirmer l'encodeur matériel, et
la lisibilité chez un vrai spectateur. Non couvert : échange de capacités média
(`sion-media-caps`), donc pas encore de paliers de repli de codec ; interface
des réglages de partage (lot suivant).

**Préparé pour MSC4140 (départs différés) — 14 novembre.** Le serveur pourra
écrire lui-même notre départ d'appel : le moteur détecte
`unstable_features["org.matrix.msc4140"]` à l'ouverture de session (journal
`[Sion][vocal] MSC4140 disponible=<bool>`), puis, à chaque annonce, dépose un
état différé de MÊME type et MÊME clé que notre déclaration `call.member`,
contenu vide, délai 30 s — **avant** l'écriture de la déclaration, comme
Element Call — et le relance (`restart`) toutes les 10 s tant qu'on est dans
l'appel ; un départ propre l'annule (`cancel`) puis écrit `{}` comme avant. Un
`restart` en 404 (différé déjà envoyé) fait réécrire la déclaration et
redéposer un départ. Toute erreur est journalisée et retombe silencieusement
sur le modèle actuel : aucune jonction n'échoue à cause de MSC4140. Quand le
dépôt réussit, notre déclaration porte `com.sion.delayed_leave: true` ; les
autres clients GPUI ne publient alors **pas** de témoin `com.sion.call.left`
pour ce participant (décision pure `call_witness::doit_temoigner`, cache local
inchangé pour l'affichage immédiat). Deux formes de requêtes sont gérées et
départagées au premier 404 (`M_UNRECOGNIZED`), comme matrix-js-sdk : la MSC
fusionnée (`/rooms/{id}/delayed_event/{type}/{txn}` + `/delayed_events/{id}/
{action}`, PR Continuwuity #1840 non fusionnée) et la première itération
implémentée par Synapse/Element Call (`?org.matrix.msc4140.delay=` + `{action}`
dans le corps). Détails : `docs/protocole-temoin-appel.md`. Non testé sur un
serveur réel : Continuwuity 26.9.1 n'annonce pas MSC4140.

**Témoin de départ : plus de faux masquage après reconnexion — 14 novembre.**
Un participant brièvement déconnecté (coupure réseau de 20 s → timeout LiveKit)
puis reconnecté dans le même processus gardait le même `created_ts`. La règle
de lecture comparait `membership_ts` (ce `created_ts`, préservé aux
renouvellements) : le témoin publié pendant la coupure restait donc valable
jusqu'à l'expiration (~1 h), pire qu'un fantôme. Correctifs : (1) moteur
`appels::temoin_invalide` compare désormais `left_ts` du témoin à
l'`origin_server_ts` de la DERNIÈRE écriture de la déclaration (`ev.ts`) —
masquée ssi `ev.ts <= left_ts`, un `left_ts` absent étant ignoré ;
`membership_ts` reste dans le contenu mais devient informatif, et
`DeclarationAppel`/`AppareilVocal` exposent `origin_server_ts` ; (2) le
publieur prend `left_ts` à la réception de `ParticipantDisconnected`, avant la
lecture des déclarations, et `doit_publier` compare toujours `left_ts` ;
(3) auto-réparation GPUI : à chaque synchro du salon vocal connecté à LiveKit,
`call_witness::reparation_necessaire` (pure, dédupliquée par `left_ts`) détecte
un témoin à SA clé avec `left_ts >= origin_server_ts`, puis
`CoeurMatrix::annoncer_voix` réécrit l'appartenance par le chemin du
renouvellement périodique (`Etat::annoncer`, sans rotation de clé), depuis le
runtime Tokio du service — journal
`[Sion][vocal] témoin contre moi, déclaration réécrite` ; (4) cache local
`call_witness` : `est_fantome`/`purger_disparus` comparent `left_ts` à
`origin_server_ts` et purgent dès que la déclaration a été réécrite ;
(5) délai de grâce de 45 s avant TOUTE publication (`GRACE_TEMOIN`), l'élu
comme les autres (ces derniers + 10 s puis relecture), annulé si la même
identité LiveKit — même user **et** même appareil — réapparaît pendant la
grâce ou si la session vocale locale est quittée/remplacée (génération) :
décision pure `call_witness::suite_apres_grace` (`SuiteTemoin`) et registre
`call_witness::AttentesTemoin` (identité -> jeton d'annulation) ; `left_ts`
reste l'heure de la coupure. Une coupure réseau de 20 s d'un client Tauri (sans
auto-réparation) ne le masque plus pour les clients GPUI hors appel, au lieu
d'attendre son renouvellement périodique (~50 min).

Vérifié : `run-gpui.sh --check` propre ; tests GPUI 155 réussis, 3 ignorés
(dont les 15 tests `call_witness`, nouveaux `grace_ecoulee_publie_le_temoin`,
`reconnexion_pendant_la_grace_annule_la_publication`,
`sortie_de_l_appel_pendant_la_grace_annule_la_publication`,
`un_autre_appareil_du_meme_utilisateur_n_annule_pas_la_grace` et
`une_coupure_plus_recente_remplace_le_jeton_precedent`) ; tests
`sion-matrix --lib` 185 réussis (dont les 26 tests `appels`, nouveaux
`declaration_non_reecrite_apres_le_temoin_reste_masquee`,
`reconnexion_meme_jonction_declaration_reecrite_apres_le_temoin_est_visible`,
`temoin_sans_left_ts_est_ignore`) ; `cargo check -p sion-client --lib` propre ;
`--build-only` vert (`src-tauri/target/debug/sion-gpui`, 00:40). Limite
restante : un client Tauri/ancien reconnecté APRÈS la grâce de 45 s ne
s'auto-répare pas ; il reste masqué jusqu'à son prochain renouvellement
périodique (~50 min : validité 1 h moins `MARGE_RENOUVELLEMENT_MS` 10 min,
vérifiée toutes les 5 min). Une coupure plus courte que 45 s ne publie plus
aucun témoin. Non vérifié : vraie coupure réseau avec un vrai serveur.

**Témoin de départ d'appel (`com.sion.call.left`) — 13 novembre.** Le fantôme
d'un participant coupé brutalement restait affiché hors appel jusqu'à
l'expiration de sa déclaration `call.member` (~1 h), et personne ne peut écrire
sa clé. Nouveau protocole : un autre membre écrit un état `com.sion.call.left`
à la clé EXACTE de la déclaration, avec `user_id`, `device_id`,
`membership_ts`, `left_ts` (heure serveur) et `reason`
(`timeout`/`signal_close`/`media_failure`). Lecture dans `appels.rs` (règle
corrigée le 14/11 : `left_ts` face à l'`origin_server_ts` de la dernière
écriture) : la déclaration est écartée si le témoin vient d'un autre
utilisateur et d'un membre rejoint ; une déclaration réécrite après le témoin
réapparaît seule. Écriture GPUI sur `ParticipantDisconnected` (trois raisons subies
uniquement) : élection du plus petit user id Matrix, publication immédiate,
sinon attente de 10 s puis relecture, via le runtime Tokio du service vocal et
`CoeurMatrix::envoyer_etat` ; 403/réseau → cache local
`Preferences.call_witnesses`, effacé à la reconnexion LiveKit ou au changement
de déclaration, borné à 200. Journal dédupliqué des écarts
`fantomes`/`hors_matrix`. Droits ouverts à 0 à la création et par la migration
`niveaux_avec_version_ouverte` (appelée aussi par le port GPUI au démarrage de
session). Détail : `docs/protocole-temoin-appel.md`.

Vérifié : `run-gpui.sh --check` propre ; tests GPUI 148 réussis, 3 ignorés
(dont les 8 tests `call_witness`) ; tests `sion-matrix --lib` 182 réussis
(dont les 9 tests du témoin dans `appels`, l'aller-retour d'identité `rtc`, le
fantôme de `salons` et l'ouverture des niveaux de `sion`) ; `cargo check` du
crate Tauri `sion-client` propre ; `check-gpui-chat.py` (occupants Matrix avant
jonction), `check-gpui-controls.py parity-voice-roster` et
`check-gpui-ui.py parity-voice-roster` OK ; `--build-only` vert
(`src-tauri/target/debug/sion-gpui`, 23:59). Non vérifié : vrai appel avec
coupure réseau réelle, vrai serveur (droits réels, 403), et clients dont le
moteur n'est pas à jour (binaire Tauri installé, Element), qui affichent encore
le fantôme.

**Occupants vocaux : déconnexion LiveKit immédiate — 13 novembre.** flammemob
partageait l'écran puis a coupé son PC : le son « member timeout » est joué mais
il restait affiché dans la liste des occupants. Cause : `voice_people`
construisait la liste uniquement depuis `room.voice_users` (call.member Matrix,
valable jusqu'à ~1 h). Correctif : quand `self.voice.room` est ce salon et que la
session LiveKit est établie (`VoiceSnapshot.connected`), la liste est filtrée par
les identités de `self.voice.participants` (id Matrix réduit de son suffixe
d'appareil, l'utilisateur local toujours gardé) ; jonction en cours → liste
inchangée. `keep_connected` est pur et couvert par 5 tests (déconnecté retiré,
suffixe appareil, local gardé, `@a:hs` ≠ `@a:hs.fr`, non connecté inchangé).
Vérifié : `run-gpui.sh --check`, `--test` (140 réussis), `check-gpui-chat.py`
(occupants Matrix avant jonction) et `check-gpui-controls.py parity-voice-roster`
(rail, carte de survol). Non vérifié : vrai appel avec un pair qui coupe
brutalement (timeout LiveKit réel).

**Fenêtre « Gérer l'Espace » à six onglets — 13 novembre.** La page de boutons
`Page::Space` est remplacée par la fenêtre du client Tauri : Général, Salons,
Bibliothèque, Membres, Conservation, Accès. Elle s'ouvre par le menu contextuel
d'un espace (Partager l'invitation, Gérer l'Espace, Membres — cette dernière
absente pour une invitation), par l'en-tête de la barre latérale et par
l'administration. Le menu copie le lien `lienEspace` (`matrix.to` avec `via`)
et affiche `spaces.copied`. Côté backend, `Query::SpaceOverview` /
`Query::SpaceLibrary` et `Mutation::SpaceJoin/Unlink/Link/CreateRoom/Role/Invite/
Edit/SpaceLibraryCreate/SpaceLibraryInvite/SpaceLibraryModerate/SpaceLeave`
portent les orchestrations de `espacesService.ts`, `bibliothequeEspaceService.ts`
et `quitterEspace.ts` : rattachement avec `via`, rôles propagés aux salons
communs, invitations des membres, départ en deux temps. L'onglet Conservation
réutilise `Query::Conservation` / `Mutation::Conservation*` ; le formulaire
séparé ne sert plus qu'aux salons, et `FormKind::Space*` est retiré.

Vérifié : code écrit, `run-gpui.sh --check` propre, 10 tests unitaires des
fonctions pures (format du lien `matrix.to`, serveurs `via`, `children_state`,
salons candidats, paliers de rôle, invitations, plan de départ, noms d'action,
onglets, règle de salon commun), `check-gpui-translations.py` (aucune clé
native), scénario graphique `check-gpui-spaces.py` (`parity-spaces` et
`parity-spaces-en`) sous Xvfb : menu à trois entrées ouvert au clic droit réel,
absence de « Membres » pour l'invitation, six onglets capturés FR/EN, contrôles
admin présents pour l'espace administré et absents pour l'espace sans droits,
payloads `join` avec `via`, `create-room`, `link`, `unlink`, `role`, `invite`,
`library-moderate` (rétablir et expulser), `conservation-preview`, `copy`,
`leave`, et vue invitation Accepter/Refuser. Le premier passage de ce scénario
s'arrêtait à la Bibliothèque : `self.control(...)` posait déjà `.hover`, le
second `.hover` faisait paniquer GPUI en debug (`hover style already set`) ;
les quatre contrôles concernés passent par `bare_control` et le contournement
`record_bounds`/`preview_flush` a été retiré. Les captures (13 par langue) sont
dans `sion-gpui/artifacts/spaces` ; `grep '[panic]'` est vide sur les deux
passages. Non-régression : `check-gpui-admin.py` (8 et 1512 comptes),
`check-gpui-controls.py`, `check-gpui-feedback.py account-rail` et
`check-gpui-share-stream.py` passés. Non vérifié : vrai serveur Matrix
(droits réels, fédération `via`, téléversement du logo, conservation appliquée
par le serveur) et vrai GPU/Wayland.

**Incrustation système (PiP) alignée sur Tauri — 13 novembre.** La fenêtre
`WindowKind::PopUp` a maintenant la pastille du PiP natif : retour dans Sion
(maison, remet la fenêtre principale au premier plan puis ferme le PiP),
son du partage (même préférence `share_volumes` que la tuile), souris
partagée (bouton `Mouse`/`MouseOff`, coupée par défaut et à chaque changement
de flux focalisé), plein écran, et un séparateur entre les deux groupes.
Tooltips localisés (`gpui.ui.back_to_sion` ajouté aux catalogues FR/EN).
La souris est publiée sur la zone image (letterbox exclu, pas d'agrandissement)
avec un plafond de 30 envois/s, un `hide` à la sortie de tuile, après 5 s sans
mouvement, au double-clic et au retour ; le moteur n'est jamais sollicité depuis
le minuteur GPUI. Double-clic : agrandit 768×432 ou revient à la taille
mémorisée ; en mosaïque, il focalise la tuile visée. Position, taille normale
et état agrandi sont mémorisés dans `DesktopLayout` (`pip_origin`, `pip_size`,
`pip_large`) et restaurés avec aimantation aux coins (seuil 48 px). Le
détachement garde son unique bouton plein écran.

Vérifié : code écrit, `run-gpui.sh --check` propre, 5 tests unitaires
(normalisation centre/letterbox/pas d'agrandissement, aimantation des quatre
coins, focus par défaut hors caméra, son et souris masqués pour une caméra) et
scénario graphique `check-gpui-share-stream.py` passé sous Xvfb, capture
`pip-controls.png` à l'appui. Non vérifié : vrai GPU, session Wayland (la
position restaurée peut y être ignorée par le compositeur), et un vrai pair
recevant le pointeur — les fixtures ne prouvent que le chemin local. La fenêtre
garde la barre de titre du gestionnaire de fenêtres : pas de déplacement par
glisser sur l'image.

**Cible de publication : 2.1.0**, décision utilisateur du 11 novembre 2026.
La 2.0.3 reste réservée aux correctifs du client actuel, dont Android.

**Consigne de ressources actuelle : 4 cœurs maximum, 4 tâches Cargo**,
à la demande explicite de l'utilisateur après le redémarrage. Priorité
`nice 15`, mémoire `MemoryHigh=6G` / `MemoryMax=12G`, E/S `IOWeight=10`
conservées. Cette consigne remplace la limite d'un cœur des points historiques.

## Objectif demandé

**Crash graphique — diagnostic du 10 novembre.** Le seul arrêt franc tracé dans
les journaux est celui du 9 novembre à 09 h 45 : `blade-graphics` panique à
`vulkan/command.rs:441` sur `panic!("GPU has crashed, and no debug information
is available.")`, c'est-à-dire un `VK_ERROR_DEVICE_LOST` au moment du `submit`,
puis deux paniques de nettoyage (`vulkan/mod.rs:535`, mutex de file empoisonné)
et `SIGABRT`. Ce n'est pas une fuite : sur la session de 5 h 14 du 10 novembre,
la mémoire du processus reste entre 443 et 480 Mo (pic 528) et sa VRAM Vulkan
entre 128 et 134 Mo ; les deux sessions suivantes montent à 567 Mo puis restent
plates. Le redémarrage de 14 h 20 était un arrêt propre de la machine
(`systemd-shutdow`, SIGTERM), pas un plantage de l'application.

Blade ne crée ses marqueurs de crash (extension `VK_AMD_buffer_marker`, présente
sur ce GPU) que si `ContextDesc::validation` est vrai ; sinon une perte de
device reste muette. `blade_context.rs` (GPUI vendorisé) lit maintenant
`SION_GPU_VALIDATION` : lancer avec `SION_GPU_VALIDATION=1` active la validation
Vulkan et les marqueurs, et la prochaine perte de device inscrit « Last GPU
executed marker is … » plus l'historique dans le journal. Le chemin par défaut
est inchangé (validation off), vérifié par la même passe de captures dans les
deux modes.

Retrouver **le même design et la même modularité que le client Tauri** dans
une interface Rust GPUI, en conservant les moteurs Matrix, voix et médias.
Les modifications 2.0.3/Android présentes avant le chantier restent séparées
des commits GPUI. La production installée n'est pas remplacée.

Ce fichier est mis à jour à chaque étape importante, avec un point dans la
conversation. Une fonction écrite est distinguée d'une fonction compilée,
testée automatiquement ou essayée sur le compte réel.

## Où j'en suis

**Lot sondages et panneau de dépôt, 10 novembre.** Sondages MSC3381 raccordés
de bout en bout — création 2–12 réponses, choix multiple, votes masqués,
échéance, clôture, dépouillement par votant — et grand panneau de dépôt Tauri
repris. **110 tests GPUI réussis et 3 ignorés ; 2 parcours graphiques sondages
réussis ; 837 clés FR/EN contrôlées.** Le binaire dev est à jour ; aucune
nouvelle release. Aucun de mes builds ou contrôles ne reste actif, et
l’application réelle de l’utilisateur n’est pas arrêtée ou relancée.

Limites de ce lot : la clôture par l’auteur n’est pas exercée graphiquement
(seule son absence pour un non-modérateur et sur un écho local est vérifiée
sur pièce) ; le parcours anglais des sondages n’a pas de capture dédiée ; le
panneau de dépôt compile et suit `has_active_drag`, mais aucun glisser Xdnd
réel ne l’a fait apparaître — seul le dépôt lui-même est couvert par le lot
pièces jointes. Rien de ce lot n’a été essayé sur le compte réel.

Prochaine tâche à reprendre : essai sur compte réel des sondages, puis le lot
suivant désigné par [parite-gpui.md](parite-gpui.md). Les essais
serveur/sites, Windows/Wayland et GPU réels restent distincts de ces
validations privées.

**Lot sondages et dépôt — 10 novembre, après `de90e1c`.** Références Tauri
`PollCreateModal.tsx`, `PollMessage.tsx` et l’appel `canEnd` de `Message.tsx`
relues avec la source Rust. Défaut de fond corrigé : `Sondage::votes` est
indexé par **émetteur**, et la carte GPUI lisait `votes.get(&answer.id)`,
d’où « 0 vote » systématique. Le dépouillement vit maintenant dans
`ui/poll.rs` (`depouiller`), partagé par l’affichage et 7 tests unitaires :
total de votants, pourcentage par réponse, rétractation, choix multiple borné,
échéance passée, réponse inconnue. `Sondage` et `ReponseSondage` sont
ré-exportés par `sion-matrix`, la carte étant nommable comme le reste de
l’API.

Création : formulaire dédié de 420 px (même cadre que le client Tauri) avec
question et emoji, 2 à 12 réponses — ajout jusqu’à 12, retrait jamais sous 2 —
emoji par champ, cases « Autoriser plusieurs réponses » et « Masquer les votes
jusqu’à la clôture », échéance en sélecteur fermé (aucune, 1 h, 6 h, 24 h,
3 j, 7 j, personnalisée). Les champs portent le texte d’invite de la
référence — « Posez une question », « Option 1 »… — puisque, comme dans Tauri,
aucun libellé ne les surmonte ; la date libre, GPUI n'ayant pas de
`datetime-local`, est un champ `JJ/MM/AAAA HH:MM` validé comme strictement
future et localisé. Les deux options sont de vraies cases du thème
(`Checkbox`), pas un glyphe ☐, et l’échéance tient sur une ligne avec sa liste
dépliable, au lieu de sept puces qui débordaient sur trois lignes. Le même
défaut d’alignement touchait aussi le nom de compte, les champs d’import vidéo,
la recherche d’emoji et les éditeurs de mèmes et sons : un `Input` en
`appearance(false)` remplit son parent et cale son texte en haut, alors que le
placeholder, peint séparément, reste centré — d’où un curseur en haut et un
texte qui paraît faux. Le cadre ne fixe plus sa hauteur : il donne à l’`Input`
la hauteur de sa ligne plus 8 px de rembourrage (38 px au total, contre 36 dans
la référence). Le contrôle mesure désormais le centrage au pixel et exige
moins de 3 px d’écart entre les marges haute et basse. La liste d’échéance
s’ouvre au-dessus du sélecteur et passe par `deferred`, sinon le pied de la
fenêtre (Annuler/Créer) était peint par-dessus. Le
payload envoyé au cœur porte `answers[]`, `multiple`, `secret` et `ends_ts` ;
`max_selections` vaut le nombre de réponses si le choix multiple est coché,
sinon 1, et la borne 2–12 est vérifiée dans le formulaire comme côté cœur.

Vote : le clic envoie désormais la liste complète des réponses choisies
(`answers`), une liste vide valant rétractation — le cœur ne conserve qu’un
événement de réponse par votant. Carte : 420 px plafonnés et réduits à 240 px
minimum en fenêtre étroite pour ne jamais déborder, barre de remplissage en
pourcentage, indicateur rond ou carré selon le nombre de choix, pile de cinq
avatars puis pastille « +N », résultats visibles si le sondage est ouvert ou
clos, libellé d’attente sinon, date de fin localisée, bouton « Clôturer »
réservé à l’auteur ou à un membre de niveau ≥ 50 et jamais proposé sur un écho
local `~`. La fermeture automatique à `ends_ts` est planifiée **une fois par
identifiant d’événement** (ensemble purgé au changement de salon et à la
déconnexion), pas à chaque rendu. Le repli texte du cœur contient la question :
le corps Markdown est bloqué sur `msgtype == "m.poll"` pour ne pas l’afficher
deux fois.

Grand panneau de dépôt : `drag_over` ne fournissant aucun événement de sortie,
l’entrée/sortie est suivie par `on_drag_move::<ExternalPaths>` sur la racine,
comparée aux limites du module `chat`, et remise à faux par
`!cx.has_active_drag()`. Le cadre pointillé est un chemin `PathBuilder` avec
`dash_array`, GPUI 0.2.2 n’ayant pas de bordure pointillée ; l’overlay ne
prend pas `.occlude()` pour laisser passer le dépôt.

Validation : `parity-poll` (sondage ouvert à 4 réponses et échéance, sondage
clos et masqué à 100 % avec pastille « +1 », écho local) et `parity-poll-form`
prérempli. Mesures à 1440×900 : cartes de 418 px, quatre réponses contenues et
non superposées, largeur bornée à 950 et 800 px. Clics réels vérifiés : ajout
`["0","1"]`, rétractation `[]`, et **aucune** action sur un écho local ni de
bouton de clôture pour un non-modérateur. Formulaire : 420 px, 3 → 4 → 3 → 2
réponses, bouton de retrait masqué à deux, champ de date présent seulement sur
« personnalisée », soumission journalisée avec deux réponses, `multiple` vrai
et échéance à une heure. Captures : `sion-gpui/artifacts/polls-nov10`.

Deux défauts du harnais privé découverts et corrigés au passage :
`record_bounds` ne mesurait que ce qui est dessiné, une carte sortie du
viewport restait présente pour toujours — la purge du rendu couvre désormais
`poll-*` ; et GPUI coupe chaque hitbox par le `content_mask` de ses ancêtres
clippants, donc une carte visible au-dessus du viewport de la liste n’est plus
cliquable — les contrôles visent le viewport de `chat-message-list`, pas le
module `chat`. `build-scripts/run-gpui.sh` gagne un mode `--check`
(`cargo check --all-targets` sous les mêmes limites) pour valider une édition
en une trentaine de secondes au lieu d’un binaire complet.

**Rail et colonne compacte — 10 novembre.** Trois défauts signalés sur la
colonne des salons : le `+` « parcourir les salons » ouvrait la liste alors que
la référence le place après les salons, les tuiles d’icône portaient un carré
gris, et le badge de micro se faisait recouvrir. Le `+` ferme maintenant la
liste (`compact-browse` déplacé après la boucle), donc le bouclier du salon
d’admin — seule icône en forme de bouclier de l’interface, rendue par
`channel_icon` — passe au-dessus de lui ; capture : `layout-rail.png`, colonne
`G A D L A J +`. `avatar_tile` ne peint plus `bg(highest)` par défaut : une
nouvelle variante `bare_tile` sert aux icônes de salon et d’espace, les
avatars à initiales gardant leur fond. Enfin le badge micro/micro coupé passe
par `gpui::deferred`, sinon l’avatar suivant de la pile le recouvrait — même
mécanisme que le menu d’échéance du sondage.

Le salon d’admin est ensuite sorti de la liste : `compact_room` construit la
tuile, la colonne rend un en-tête fixe `[salon d’admin, « + »]` puis la liste
défilante des autres salons. C’est la position fixe demandée, au-dessus du
`+`, quel que soit le défilement.

**Non-lus et accusés de lecture — 10 novembre.** Les pastilles existent
maintenant aux trois endroits utiles : la tuile d’espace (chiffre, agrégé sur
les salons enfants), la ligne de salon de la barre latérale (chiffre, avant les
commandes) et la tuile de la colonne compacte (point). Le cœur ne publie
toujours aucun compteur : `ui/unread.rs` applique la règle du client Tauri
(messages reçus après le repère de lecture, hors messages propres et hors salon
actif). Le vrai défaut était l’absence de persistance — sans repère, chaque
relancement repartait de zéro et rien n'était jamais non lu. Les repères vivent
désormais dans `Preferences::read_markers`, avec `last_seen_at` comme repère des
salons jamais ouverts ; `mark_room_read` les avance à l'ouverture d'un salon et
à chaque message qui y arrive, et l'écriture est regroupée par le backend.
Captures : `layout-rail.png` (point sur la tuile de salon), et
`layout-navigation-left.png` (« # Annonces » avec la pastille « 2 », tuile
d'espace « LA » avec la même somme).

Les accusés de lecture ne sont plus une phrase : sous chaque message, une rangée
de quatre avatars (16 px, empilés) suivie de « +N », toujours alignée à droite
(`justify_end`), et masquée dans l'aperçu d'un message épinglé, comme dans le
client Tauri. Vérifié sur `parity-large-members` : quatre avatars puis
« +1496 ».

Les aperçus de liens, eux, ont déjà leur rendu (`ui/link_preview.rs`) et leur
cache, mais la récupération passe par le serveur Matrix
(`get_media_preview`, `backend.rs:1006`) ; sur un serveur qui n’implémente pas
l’aperçu d’URL, la requête échoue, le résultat reste `None` et rien ne
s’affiche. Tauri ne fait pas cela : `fetch_link_preview_inner` télécharge la
page et lit les balises OpenGraph avec `scraper` (oEmbed d’abord, garde SSRF,
image convertie en data URI). Porter ce récupérateur dans `sion-gpui` est la
vraie correction.

**Import vidéo — 10 novembre, après inspection du bouton et de la résolution
d’outils.** Deux défauts signalés à l’essai : le bouton « Importer » devenait
illisible au survol, et l’import échouait sur `No such file or directory
(os error 2)`. Le premier venait de `control()` : son survol pose `p.high`
sur un libellé `on_accent`, donc le bouton s’efface au lieu de s’éclaircir ;
les boutons pleins passent par un `filled_button` dédié qui fonce l’accent de
0,08 de luminance, et le même traitement est appliqué à « Créer » du
formulaire de sondage. Capture de contrôle : `poll-submit-hover`.

Le second n’a pas pu être reproduit : l’identifiant de statut lisible sur la
capture ne correspond à aucune vidéo publique, et la commande exacte, rejouée
ici sur un flux HLS, imprime bien `SION_FILE` avec un chemin existant. Le
message est en revanche un `io::Error` brut : `ChildTree::spawn` renvoie
`e.to_string()` quand le programme n’existe pas, ce qui donne exactement ce
texte. Deux corrections préventives ont été appliquées. D’une part
`tools::resolve` cherche désormais l’outil sur le disque quand aucun chemin
n’est configuré — `~/.local/bin`, `~/.cargo/bin`, `/usr/local/bin`,
`/usr/bin` — parce qu’un client lancé par un bureau peut recevoir un PATH qui
omet l’installation de l’utilisateur ; sur cette machine `yt-dlp` est dans
`/usr/bin` (donc l’analyse marche) tandis que `ffmpeg` n’est que dans
`~/.local/bin`. D’autre part les échecs de lancement nomment l’outil :
`yt-dlp : …` ou `ffmpeg : …` au lieu du message nu. Un nouvel essai dira donc
quel binaire manque ; le panneau Réglages → Avancé affiche aussi la
disponibilité des deux outils.

**Lot pièces jointes vérifié en dev le 10 novembre après `a8313ba`.**
Consigne initiale : poursuivre sans s’arrêter, l’utilisateur relançant lui-même
son dev ; remplacée ensuite par l’arrêt au terme du lot vidéo ci-dessus. Ne pas démarrer sa fenêtre réelle. Références Tauri `ChatInput`,
`FilePreview`, `DropZone`, gestion des fichiers et préparation vidéo relues.
File par salon et utilisateur, métadonnées/chemins persistés, aperçu image
borné, retrait, vérification après modification du fichier, légende sur le
premier fichier et reprise après erreur raccordés en source. Les octets ne
sont lus qu'au moment de l'envoi, un fichier à la fois ; transaction Matrix
stable par fichier pour éviter les doublons lors d'une reprise. Préparation
des métadonnées hors du fil UI et limitée à deux tâches. Cache de 40 petites
miniatures au maximum ; octets d'image collée stockés avant toute attente de
réseau/décodage. Déconnexion/fermeture annulent les lots en attente ; chaque
envoi vérifie le compte, l'original et sa taille sur le descripteur ouvert.

Compilation dev réussie ; les deux parcours graphiques FR/EN
passent. Sélection sans envoi, légende, reprises partielles, nouveaux textes/
fichiers saisis pendant l'attente, réponses périmées, source manquante,
dossier/taille, collage image et texte, trois MIME de fichiers KDE/GNOME
depuis une source X11 externe, dépôt via le vrai chemin d'événement GPUI,
lecture seule/fenêtre modale, changements de salon/compte, relecture des
brouillons persistés et 20 fichiers à 950/800 px contrôlés. Captures :
`sion-gpui/artifacts/composer-nov10`. Un débordement de la miniature sur le
nom a été corrigé après inspection. Windows CF_HDROP conserve maintenant
les chemins séparément dans les métadonnées, à vérifier sur Windows réel ;
la branche Wayland compile mais n'a pas été essayée sur le bureau réel.
Contrôle commun : **20 scénarios graphiques réussis, 92 tests Rust réussis
et 2 ignorés, 791 clés FR/EN vérifiées ; 171 tests du cœur Matrix réussis.**
Les métadonnées et l’affiche d’une vidéo locale sont aussi contrôlées. Le
test d’annulation a révélé une course à l’acquisition du créneau de lecture
d’un ancien message : contrôle ajouté avant l’I/O et avant publication,
test renforcé à 100 annulations. Dernier collage de 21 fichiers vérifié :
20 conservés, surplus signalé, aucun collage accidentel de leurs URI.
Limites actuelles : 20 fichiers par salon/utilisateur, 512 Mio maximum par
fichier (ou limite serveur si inférieure), pas de pourcentage d’envoi. Le
dépôt est signalé par le contour ; le grand panneau de dépôt Tauri reste à
reprendre. Aucun envoi réel ni essai Windows/Wayland réel effectué.
Quatre CPU et limites mémoire conservés. Binaire dev à jour, aucune release.
**Import vidéo par URL raccordé en dev le 10 novembre, après `c652f2f`.**
Fenêtre de 500 px au style `ExternalVideoImport`, résolutions/codecs/tailles,
qualité sélectionnée selon la limite, tailles inconnues conservées comme
inconnues, extrait exigé au-delà de cinq minutes et bornes vérifiées dans la
source. Aucun plafond de 10/20 secondes des boards appliqué. Le résultat
rejoint le brouillon avec une affiche native ; aucun envoi automatique.
Fichier conservé sans conversion s’il tient réellement ; sinon budget de
débit tiré de sa durée réelle et candidats d’encodage Tauri partagés. Essais
matériels bornés/annulables, repli logiciel à quatre travailleurs. Matériel
systématiquement exclu des tests privés. Téléchargement/conversion à délai
borné ; travail temporaire privé nettoyé même si le résultat arrive trop tard.
Une fermeture, nouvelle URL, perte de droits, changement de salon/compte ou
déconnexion écarte le résultat ; les opérations médias sont annulées avec
leurs descendants. Le petit contrôle de version est séparé du créneau
média et limité à cinq secondes. Installer yt-dlp utilise l’installeur privé
existant, sans modifier le binaire du système.

Les deux parcours FR/EN passent : trois tailles de fenêtre, résolution,
extrait de 35 secondes, erreur/reprise, changement d’URL pendant analyse,
fermeture pendant téléchargement, changement de salon/compte, descendants
arrêtés, fichiers supprimés et absence d’envoi. Octets d’une vidéo qui tient
comparés à l’original ; affiche native/dimensions vérifiées. Test réel de
compression d’une vidéo synthétique : fichier sous la limite, lisible, même
durée et mêmes dimensions. **103 tests GPUI réussis, 3 ignorés ; 28 tests du
moteur de processus réussis, 1 ignoré.** Captures/rapports :
`sion-gpui/artifacts/video-import-nov10`. **Les 22 parcours du contrôle
commun passent par groupes après correction du harnais ; les 103 tests GPUI
et les 819 clés FR/EN passent sur le code final.** Les dix premiers parcours
(images, albums, épinglés et composition) ont passé avant le dernier ajustement
de géométrie du test vidéo ; ses deux parcours ont été relancés avec succès,
puis les dix restants (historique/Markdown, lecteur, vocal simulé, visionneuse
et réactions). Les journaux et `verification-summary.json` conservent cette
séquence, y compris le premier échec du harnais. Commande commune :
`bash build-scripts/verify-gpui-chat-appearance.sh` ; variante
`--video-import-only` pour les deux nouveaux parcours seulement.
Le harnais graphique a été corrigé : attente de la géométrie publiée après
redessin ; contrôle des lignes effectivement peintes dans la zone visible
pour les épinglés, au lieu de supposer qu’un indice AST désigne un paragraphe.
Les captures des fenêtres vidéo et des épinglés longs ont été inspectées.

[Options yt-dlp officielles](https://github.com/yt-dlp/yt-dlp) consultées pour
les modèles de progression et les arguments FFmpeg du téléchargeur et des
post-traitements. Limites locales : téléchargement source plafonné à 2 Go ;
délais d’analyse 60 s, téléchargement et tentative d’encodage 30 min chacun.
Les sites réels, leur authentification, l’encodeur du GPU réel, l’installation
GitHub depuis cette fenêtre et Windows/Wayland réels restent à essayer.
Ne pas présenter les tests hors ligne comme une validation de ces parcours.

**Point de reprise demandé par l’utilisateur : finir ce lot, noter, puis
s’arrêter.** Ne pas commencer un autre lot. Prochain travail : panneau de
dépôt visuel Tauri (pointillés, arrondis et textes) ; les dépôts eux-mêmes
fonctionnent déjà. Ensuite sondages (2–12 réponses, emoji, choix multiples,
échéance et résultats), sélection/signalement, autres écarts de menus/édition
et comparaison sur le vrai thème. Pour les sondages, le rendu GPUI actuel
compte à tort `votes[answer_id]` alors que le cœur indexe les votes par
utilisateur ; il faudra corriger le calcul, la rétractation et les sélections
multiples avec le formulaire. Tous les autres points restent suivis dans
`docs/parite-gpui.md`. Binaire dev à jour ; aucune nouvelle release.

**Lot épinglés vérifié en dev le 9 novembre, après `d5c1411`.** Références
Tauri `PinnedListPanel`, `TextPanel.css`, `plainPreview`, `ApercuMessage` et
`allerAuMessage` relues. Dates FR/EN, auteur coloré, vignettes serveur,
extraits lisibles sur deux lignes et listes verticales/horizontales
virtualisées repris. Le Markdown de l'extrait est analysé une seule fois,
à la première apparition de la carte, sur une entrée bornée. La fixture de
512 épinglés crée 11 lignes à l'ouverture ; molette horizontale vérifiée.
Le clic retrouve le message chargé avec un surlignage temporaire, ou lit
directement l'ancien événement avec le cœur Matrix, sans remonter le fil.
Requêtes annulables et réponses filtrées par requête/salon/événement.
L'aperçu partage le rendu du chat : Markdown, images/galerie, vidéo intégrée,
réponse et édition de son propre message. Hauteur naturelle pour un texte
court, défilement pour un texte long, commandes accessibles. Les captures
ont révélé puis permis de corriger les paragraphes comprimés et le clic
droit reçu aussi par le menu d'un message sous-jacent. La citation conserve
un extrait lisible même si le message reste hors du fil chargé.

**Contrôle commun réussi : 18 scénarios graphiques privés, 87 tests Rust
réussis et 2 ignorés, 784 clés FR/EN contrôlées.** Les nouveaux parcours
contrôlent les noms longs, deux orientations, trois tailles de fenêtre,
erreur/reprise, absence d'événement, fermeture/changement de salon et
réponses tardives, citation/édition et arrêt du lecteur à la fermeture.
Un contrôle des pixels complète la géométrie pour les paragraphes longs.
Les tests backend confirment l'annulation avant lecture et le regroupement
de 100 actualisations en deux lectures, sans perdre une modification reçue
pendant la première. Régressions des images, albums, galerie asynchrone,
Markdown/fichiers, historique, lecteur, vocal simulé et réactions réussies.
Toujours 0 rendu pour 100 mises à jour d'un autre salon dans ce contrôle.

Captures et rapports : `sion-gpui/artifacts/pins-nov9`. Commande commune :
`bash build-scripts/verify-gpui-chat-appearance.sh` ; variante `--pins-only`
pour les cinq parcours d'épinglés seuls. Profil fictif, Vulkan logiciel,
aucun compte réel ni audio réel. Quatre CPU et limites mémoire conservés.
**Binaire dev à jour ; aucune nouvelle release.** Restent les affiches vidéo
quand le serveur n'a pas fourni de miniature et la comparaison sur le profil
réel. Ne pas annoncer la parité complète de la migration.

**Reprise après changement des permissions :** accès complet et politique
`never` effectifs dans la nouvelle session ; les commandes ne nécessitent
plus d'approbation manuelle. Le lot images/menus ci-dessous est enregistré
dans `aeb783c`, toujours sur `feat/gpui-interface`.

**Lot mosaïques et galerie vérifié en dev le 9 novembre.** Règles Tauri reprises : même auteur,
écarts de temps bornés, séparation des légendes/réponses/éditions/jours et
limite de dix images. Le fil garde chaque événement Matrix ; la liste native
utilise des rangées d'albums avec accès à un événement intérieur et ancrage
par identité. Disposition de une à trois images par rangée, actions/réactions
par image, galerie boutons/flèches avec limites et zoom raccordés.
Le contrôle commun complet réussit : **13 scénarios graphiques privés,
83 tests Rust réussis, 2 ignorés, 777 clés FR/EN vérifiées**. Les trois tests
de regroupement/disposition couvrent notamment 1 500 images. Les parcours
réels de l'interface contrôlent 1440×900, 950×650 et 800×650, la bonne cible du
menu/réaction, les limites et le zoom de la galerie, les ajouts/éditions/retraits,
la fermeture d'une image supprimée et l'ancrage après pagination.
Les essais ont corrigé un clic traversant des commandes de réaction vers
l'image sans bloquer la molette. Le test des vrais originaux a révélé que `thumbnail`
agrandissait une image 450×800 en 2304×4096 au décodage : correction dans
`media::decode_image` pour conserver les petits originaux et réduire seulement
les grandes images, avec un test PNG réussi. Dans ce cas le tampon de pixels
passe d'environ 36 Mio à 1,37 Mio ; le gain global du client réel reste à mesurer.
Un serveur HTTP local confirme le vrai décodage de l'original 450×800, le
changement pendant le chargement, le refus d'une réponse périmée et la fermeture
sans réouverture. Les originaux voisins ne sont pas préchargés par la galerie.
Régressions réussies : images différées, fichiers/Markdown, historique
(0 rendu pour 100 mises à jour d'un autre salon), vidéo intégrée, débordements,
participants vocaux simulés, trois formats de visionneuse et réaction ancrée.

Captures/rapports : `sion-gpui/artifacts/albums-nov9`. Commande de vérification :
`bash build-scripts/verify-gpui-chat-appearance.sh` (inclut les tests Rust),
ou `--albums-only` pour les deux parcours d'albums seuls. Une fermeture
inattendue d'une fixture historique avant dessin n'a produit ni coredump ni
dépassement de mémoire ; elle n'a pas été reproduite seule ou en série. Le
harnais affiche désormais le code de sortie et relâche Ctrl+Q sur son seul
Xvfb après fermeture ; la séquence complète finale passe. Cause initiale non
confirmée. Limites quatre CPU et priorité réduite conservées. Tous ces essais
utilisent un profil fictif et Vulkan logiciel, sans compte serveur réel ni
audio réel. **Binaire dev à jour ; pas de nouvelle release pour ce lot.**

**Lot images et menus du chat repris le 9 novembre après l'administration.**
Les images quittent les grandes cartes de fichier : vignettes directes bornées
à 300×200, petits originaux non agrandis, proportions déclarées conservées,
boîte stable si les dimensions Matrix manquent ou sont invalides. Arrondis
16 px et légendes sous le média. Le clic droit garde un seul menu, l'identité
du message et la pièce jointe exacte ; ouvrir/enregistrer l'image restent
accessibles. Les commandes existantes ont leurs icônes, séparateurs et une
suppression teintée d'erreur. Sélection multiple et signalement restent à
porter ; aucune entrée factice ne les remplace. Les albums et la galerie
ont depuis été repris dans le lot présenté en tête.

Compilation dev optimisée réussie (42,40 s pour la fixture ajoutée). Parcours
graphique privé réussi pour cinq cas (paysage, portrait, petit original,
dimensions absentes et invalides) à 1440×900 et 950×650 : dimensions,
non-chevauchement, légende et ouverture depuis le vrai menu contrôlés.
Régressions réussies : arrivée différée des images sans changement de hauteur,
défilement et entrée vocale simulée, fichiers/Markdown/réaction couleur,
ancrage d'historique et vidéo intégrée. Pour 100 mises à jour d'un autre salon,
0 rendu principal observé. 775 clés FR/EN vérifiées. Ce sont des profils
fictifs sous Xvfb/Vulkan logiciel, sans compte serveur ni audio réel.
Captures : `sion-gpui/artifacts/chat-images-nov9`. Contrôle reproductible :
`bash build-scripts/verify-gpui-chat-appearance.sh` ; variante `--images-only`
pour les seuls détails de rendu. Dernier ajustement des arrondis recompilé et
revérifié, captures du menu après son premier dessin et du rendu inspectées ;
pas de nouvelle release pour ce lot.

**Point de reprise :** administration enregistrée dans `2912944` sur
`feat/gpui-interface`, images/menus dans `aeb783c`, mosaïques/galerie dans
`d5c1411`, puis le lot épinglés vérifié ci-dessus. Les modifications Tauri/Android et les brouillons d'autres
travaux restent séparés. Aucun build ni contrôle graphique ne tourne à la
fin de cette étape ; le binaire dev `src-tauri/target/debug/sion-gpui` est à jour.
Suite conservée : composition des pièces jointes par brouillon/salon, aperçu,
retrait et reprises après erreur, puis collage/dépôt et yt-dlp ; sélection/
signalement, affiches vidéo sans miniature, sondages, choix des salons,
éditeurs/découpe et essais réels restent ouverts dans `parite-gpui.md`.

**Lot administration vérifié le 9 novembre après reprise.** Le panneau natif
de 280 px reprend les trois actions, les admissions et les cartes de statistiques
Tauri. Boutons gris alignés à gauche, groupes de salons dans l'ordre Tauri,
couleurs des actions destructrices et formulaires ajustés au contenu. Les choix
texte/vocal, public/invitation et clair/chiffré sont explicites et contrastés ;
le panneau reste sous les dialogues. Les réponses d'administration sont des
textes/statistiques lisibles et les chargements restent indépendants.

**79 tests GPUI réussis, 2 ignorés ; 774 clés FR/EN vérifiées.** Deux parcours
graphiques privés passent : 8 comptes et **1 512 comptes avec 9 lignes rendues**.
Création serveur (sans hériter du salon/espace), permission, recherche, MP
protégés, confirmation/annulation de blocage, redimensionnement, échec/reprise,
réponse périmée d'un espace et révocation des droits contrôlés. Régressions des
accès admin/non-admin, mode réduit et lecteur vidéo intégrés réussies aussi.
Captures et rapports : `sion-gpui/artifacts/admin-nov9`. Script commun :
`bash build-scripts/verify-gpui-admin.sh`, avec les mêmes limites de ressources.
Seuls des profils fictifs et du Vulkan logiciel sont utilisés ; aucun compte
réel ni mutation du serveur n'est employé pour ces contrôles. Les droits,
comptes/statistiques et actions du serveur réel restent à essayer.
**Disponible en dev optimisé, pas encore reconstruit en release pour ce lot.**

**Liste de l'utilisateur conservée :** le lot admin ne ferme pas le reste de
`parite-gpui.md` et des 16 comparaisons. Suite : présentation des médias et
menus du chat, composition des pièces jointes puis collage/dépôt et yt-dlp ;
édition/découpe des sons et mèmes, raccourcis individuels, sondages, épinglés,
choix des salons, modularité et essais réels vocal/performance restent ouverts.

**Reprise du 9 novembre après validation du dev : administration et suite de la migration.**
L'utilisateur indique que l'autre agent n'intervient plus sur l'administration ;
je reprends ce périmètre. Référence relue : `AdminPanel`, `AdminActions`,
`PendingUsers`, `AdminStats`, `GestionSalonsServeur` et leurs traductions Tauri.
Objectif du lot : panneau latéral 280 px, trois actions Sion, admissions et
statistiques lisibles ; dialogues création/permissions/gestion des salons,
recherche et listes virtualisées. Chargements indépendants, annulation des
lectures périmées et actualisation du bon espace. Le brouillon incompatible
est copié dans `/tmp/sion-admin-menu-other-agent-draft.rs` avant réécriture.
Le lot a depuis été vérifié en dev optimisé, voir le bilan en tête. Il n'est
pas reconstruit en release. Voir aussi le point de reprise détaillé dans
[reprise-admin-gpui-2026-11-09.md](reprise-admin-gpui-2026-11-09.md).
Pièces jointes,
collage/dépôt, yt-dlp et les autres écarts du tableau restent ensuite ouverts.

**Release demandée le 9 novembre vers 15 h 35 locale : reconstruite et vérifiée.**
Le lot applicatif `d6198e5` était compilé en développement, mais le binaire
optimisé et l'archive du dossier indiqué à l'utilisateur dataient encore de
la matinée. Construction `--release --build-only` réussie en **10 min 14**
sous quatre cœurs, sans ouvrir ni arrêter son application. Binaire mis à jour
vers **15 h 45 locale** : `sion-gpui/target-release/release/sion-gpui`.
Archive `dist/gpui/sion-gpui-linux-x86_64.tar.gz` régénérée vers **15 h 49** ;
empreinte, dépendances, ABI et démarrage/fermeture sur profil vide déplacé
réussis sous Xvfb/Vulkan logiciel. Même batterie codecs/pixels/PCM réussie
avec le module optimisé, y compris recherches à la dernière milliseconde.
Rapports dans `artifacts/release` et `artifacts/inline-video-nov9/release-module`.
L'utilisateur peut tester immédiatement le binaire de développement à jour :
`src-tauri/target/debug/sion-gpui`. Lui communiquer les deux chemins : le dev
sert aux retours fonctionnels rapides, la release aux mesures de fluidité et
mémoire. Aucune fermeture n'est nécessaire pendant la compilation ; fermer
puis relancer est nécessaire pour basculer l'instance vers le nouveau binaire.

**Mode dev utilisable demandé pendant cette compilation :** profil ajusté dans
`sion-gpui/Cargo.toml` : Sion au niveau d'optimisation 1 avec compilation
incrémentale, dépendances au niveau 2, audio natif conservé au niveau 3,
LTO explicitement désactivée (`"off"`). Le lanceur et le chemin dev
restent les mêmes. **Première construction réussie en 17 min 41**, après la
release et ses contrôles pour ne pas cumuler deux tâches lourdes. **Petite
reconstruction réelle réussie en 7,59 s** après ajout d'une ligne « mode
développement » au journal de démarrage, uniquement dans ce profil. Ce temps
couvre cette petite retouche, pas toutes les modifications possibles de
l'interface. **75 tests réussis, 2 ignorés**, binaire de test construit en
1 min 37 avec les dépendances en cache. Deux parcours graphiques isolés du
lecteur réussis à nouveau, moteur intégré et repli externe, sur le binaire
dev optimisé. Sa fluidité réelle sur le bureau de l'utilisateur reste à
confirmer. Logs de construction/validation :
`/tmp/sion-gpui-dev-optimized-build.log`, `/tmp/sion-gpui-dev-warm-build.log`,
`/tmp/sion-gpui-dev-optimized-validation.log`.

**Suite du 9 novembre : lecteur directement dans le message vérifié en développement.**
Vidéo réservée dans la bulle avant téléchargement, texture réutilisée, session
indépendante du popup, annulation du chargement et arrêt au changement de salon
ou retrait du fichier. Pause, déplacement validé à la fin du glissement,
aperçu silencieux au survol, volume/sourdine persistants, plein écran et
mini-lecteur 320×280 raccordés. Commandes compactes reprises sur la géométrie
du lecteur natif Tauri ; espaces et lettres restent disponibles dans la saisie.

Deux parcours Xvfb/Lavapipe passent, moteur intégré et repli externe : images
animées, hauteur fixe, absence de chevauchement, recherche en pause jusqu'à
la dernière image, fin/relecture, aperçu, volume, plein écran/Échap, petite
fenêtre/panneau étroit, mini et arrêt. Erreurs de chargement/décodage et réponses
tardives après fermeture vérifiées. Un lecteur périmé reste initialement
en pause et est libéré ; le volume initial est appliqué avant toute sortie.
**75 tests GPUI réussis, 2 ignorés**, et compilation sans fonctionnalités par
défaut réussie. Course entre annulation et réveil du cache corrigée en donnant
priorité à l'annulation. Comparaisons codecs/PCM conservées ; deux contrôles
supplémentaires couvrent la dernière milliseconde H.264 et une vidéo à 1 image/s.
Rapports/captures : `artifacts/inline-video-nov9` et `artifacts/video-native`.
Régressions après le changement de largeur du chat : documents/code/réactions,
ancre d'historique, messages longs aux trois tailles et participants du vocal
réussis. Le test de redimensionnement attend maintenant une mesure complète
et stable, plutôt qu'une pause fixe qui pouvait lire le prépaint intermédiaire.
L'atlas reste borné après trois nouvelles séries de 2 000 images : un transfert
de 3,52 Mio, puis zéro après suppression.
**Reconstruit en release `d6198e5` après ces contrôles**, voir le point de
reprise en tête. Son réel en appel et plein écran
Wayland/KDE restent à essayer. Les pièces jointes préparées et l'import
yt-dlp restent les lots suivants.

**Coédition admin :** à la demande de l'utilisateur, `navigation.rs` est réparé
après l'intégration partielle d'un autre agent. Les appels `AdminMenu` cassés
sont retirés ; le contrôle admin existant est restauré et la compilation passe.
Le brouillon `admin_menu.rs` de cet agent est préservé, sans raccordement :
il emploie encore des API absentes de GPUI 0.2.2 (`ViewContext`, `h3`, etc.).
Cela ne constituait pas la livraison du nouveau menu. L'utilisateur a depuis
retiré ce périmètre à l'autre agent ; la reprise est décrite en tête.

**Incident prioritaire du 9 novembre, 9 h 45 locale :** après presque douze
heures de release, Sion signale une perte du périphérique Vulkan ; le noyau
AMD indique un manque de mémoire pour soumettre des commandes et KWin perd
également son contexte graphique. Les avertissements Cargo ne sont pas la
cause. Un défaut d'accumulation des transferts vidéo est identifié dans notre
extension d'atlas : chaque mise à jour réserve du staging GPU immédiatement,
même si aucun dessin ne vient vider la file (fenêtre masquée/minimisée).
**Défaut reproduit, correction graphique vérifiée sur Xvfb/Vulkan logiciel :**
ancien atlas, 64 images sans dessin → 64 tampons / **225 Mio** ; corrigé,
trois séquences de 2 000 images → **un tampon / 3,52 Mio** chacune, puis zéro
transfert en attente après suppression. Nombre de textures et de clés constant,
derniers pixels affichés et reprise/fermeture normales contrôlés. Aucun client
réel relancé ni réglage KDE modifié. Le lien causal exclusif avec l'incident
nocturne n'est pas établi faute de mesures mémoire avant la panne, mais Sion
reste le suspect principal et cette accumulation est bien un bug de Sion.
Relevé RSS et compteurs DRM propres au processus ajouté chaque minute au fichier
privé rotatif, sans flot de console ; valeurs globales des cartes séparées.
**73 tests GPUI réussis, 2 ignorés**, dont l'analyse des compteurs mémoire.
**Release applicative `006e599` reconstruite en 12 min 38**, sous quatre cœurs.
Module optimisé : mêmes contrôles pixels/PCM, cadence originale et GIF variable
réussis dans l'hôte GPUI/LiveKit. Archive déplacée, dépendances/ABI/empreinte
vérifiées, ouverture/fermeture sur profil vide réussies en rendu logiciel privé.
Paquet `dist/gpui/sion-gpui-linux-x86_64.tar.gz` : **81,9 Mio**, sans dépendance
WebView ; module et entrée de cadence des mèmes présents. L'archive est préparée
avec son rapport d'incident. L'essai nocturne sur AMD réel reste à confirmer.
Voir [le rapport d'incident](incident-gpu-gpui-2026-11-09.md).
**Mèmes raccordés au moteur intégré et contrôlés en développement.** Quatre
cas X11 privés passent : vidéo avec PCM compté, annulation à 1,2 s, GIF transparent
et GIF lent (600/800 ms), cadre et clics traversants, animation/fondus/fermeture.
`native: true` et aucun processus FFmpeg/ffprobe enfant pour ces quatre cas.
Même série réussie en repli externe. Redimensionnement natif fait une seule fois,
cadence originale, file d'une image, annulation et limite de trois conservées.
Bibliothèque Tauri compilée avec le cadre partagé. Aucun essai de son réel ni
de Wayland sur le bureau utilisateur. À l'issue de ce lot mèmes, le lecteur
dans le canal restait ouvert ; ses contrôles suivants sont décrits en tête.
yt-dlp, collage/dépôt et le reste de l'inventaire restent ouverts.

**Point de départ du lot lecteur, réalisé en développement ci-dessus.** Référence relue sur le tag
`v2.0.2`, sans modifier le composant React 2.0.3 de l'utilisateur. Prévoir la
vignette et sa place avant téléchargement (hauteur stable de la liste virtuelle),
un propriétaire de lecture distinct du popup avec annulation des requêtes
périmées/changement de salon, et volume initial appliqué avant toute sortie
audio. Reprendre les commandes pause/temps/déplacement/volume, aperçu de position,
plein écran et mini-lecteur 320×280 quand le message quitte la vue. La texture
doit utiliser l'atlas corrigé. Tester les gestes et la géométrie sur fixture
isolée avant de qualifier le parcours de livré. **Ce lecteur est désormais
compilé dans la release `d6198e5`** ; les gestes sont vérifiés en développement
et le paquet optimisé démarre sur profil vide, sans validation du son en appel.

**Lot du 9 novembre : accès admin, fonds et actifs IA repris.** Boutons dans
l'en-tête et le rail, état des droits chargé dès la connexion, puis actualisé
sur les événements pertinents ; salon admin gardé hors de l'espace courant,
y compris quand classé comme MP avec le robot. Les profils des autres membres
ne relisent pas l'administration, et l'abonnement est arrêté/attendu avant la
libération des magasins SDK. **171 tests Matrix réussis.**

La carte des sept fonds actifs conserve ses grilles 3×3 et sa hauteur réelle,
sans compresser les lignes. Les vues Canal/Avancé/Modèles partagent les états
Vérification/En cours/Télécharger/Supprimer. Les chemins ASR et audio.cpp
personnalisés sont pris en compte ; la sélection du même preset ne les efface
plus. Suppression des actifs effectivement détectés ; confirmation explicite
du chemin partagé ou extérieur, et protection des cibles de liens symboliques.
Les moteurs et le modèle de résumé peuvent être supprimés séparément.

**72 tests GPUI réussis, 2 ignorés ; 740 clés référencées FR/EN vérifiées.**
Cinq parcours graphiques isolés réussis : admin/non-admin, changement d'espace
et réduit, sept fonds actifs (1440×900 et 950×650), modèles en attente et
installés, confirmation/annulation et commandes simulées. La suppression réelle
est testée seulement sur les fichiers temporaires des tests natifs, jamais sur
les modèles de l'utilisateur. Captures dans `artifacts/remainder-nov9`.
Le rendu du panneau d'administration complet reste à rapprocher de Tauri ;
ces contrôles valident ses accès, pas tous ses formulaires ni les droits sur
le serveur réel. Les tâches lourdes sont restées limitées à quatre cœurs.

**Périmètre du lot vidéo initial `962239a` :** fonds et lecteur flottant
existant uniquement. L'overlay des mèmes et le lecteur du message sont raccordés
le 9 novembre, avec contrôles isolés détaillés ci-dessus. Le lecteur du message
est inclus dans la release `d6198e5` reconstruite l'après-midi ; ne pas
présenter le lot moteur initial comme sa livraison.
Les imports yt-dlp, collage/dépôt et autres parcours restent également ouverts.

**Lecture vidéo intégrée raccordée et vérifiée en développement.** Le conflit FFmpeg/LiveKit est reproduit
dans le vrai binaire (avformat/avcodec 62 contre SDK 63, avutil 60 contre 61,
zéro protocole d'entrée). Le module `crates/sion-video`, chargé localement avec
liaison profonde des symboles, le résout sans processus de décodage séparé.
H.264, HEVC, VP9, AV1, FFV1 : pixels BGRA identiques à la référence FFmpeg ;
déplacement à 500 ms, flou, rotations 90/180/270°, boucles/arrêt du callback
réussis. Les boucles de sept images gardent les mêmes pixels et cadence que
FFmpeg continu, sans arrondi cumulatif. PCM AAC converti en stéréo 48 kHz
identique à la référence, depuis le début et après déplacement. Piste audio
décalée de 250 ms : silence initial conservé au début et après déplacement.
Ces essais n'ouvrent ni session, ni fenêtre, ni périphérique audio. Rapports dans
`sion-gpui/artifacts/video-native`. La reconstruction du 9 novembre est décrite
en tête de ce suivi ; aucune mesure de performance sur le GPU réel n'est annoncée.

Le lecteur est raccordé dans le code GPUI, avec la file audio existante et une
seule image de présentation. Le lanceur construit le module avant l'application
sous les mêmes limites de ressources ; le lecteur externe reste disponible si
le module manque/est incompatible, et via `SION_GPUI_VIDEO_BACKEND=process`.
GPUI 0.2.2 est conservé localement avec une petite extension de mise à jour des
textures Blade, afin de garder l'allocation pendant la lecture. Contrôle des
pixels affichés et du fond visible sans focus réussi sur affichage logiciel
isolé. **69 tests GPUI réussis, 2 ignorés** ; compilation minimale réussie.
Mesure finale de développement : **340,7 → 283,6 Mio PSS** pour l'arbre de
processus et **111,3 → 107,2 % CPU** (100 % = un cœur), sur une source 1080p30
réduite en fond 576p12. Deux passes donnent 56–57 Mio de moins et 4–7 % de CPU
de moins. Module optimisé compilé (541 Kio hors dépendances) et mêmes contrôles
pixels/PCM réussis dans l'hôte GPUI/LiveKit ; application complète à reconstruire
en release. Rendu logiciel, aucune mesure GPU réel/release ni essai
vocal réel : ne pas présenter ces valeurs comme celles du client au repos.
Protocole, résultats et limites détaillés dans `video-gpui.md`.

**Nouveaux retours utilisateur : inventaire encore incomplet.** Salon admin
et bouton de gestion serveur absents ; carte « Fonds des panneaux » et états
Télécharger/Supprimer à reprendre malgré les fixtures précédentes. Ajouter le
lecteur vidéo du chat, l'import vidéo externe complet par yt-dlp et le collage/
dépôt de documents/images avec préparation avant envoi. Ces huit parcours
(performance vidéo incluse) sont détaillés en tête des lots de
`parite-gpui.md`, avec état réel, références et critères de validation.

**Lot Avancé vérifié après redémarrage.** Cartes dans l'ordre Tauri, diagnostic
local temporaire/export ZIP, chemins éditables (bouton/Entrée), versions des
outils, installation yt-dlp et purge du cache de lecture raccordés. **69 tests
GPUI réussis, 2 ignorés ; 745 clés FR/EN vérifiées.** Gestes Avancé/Paramètres
et fond animé sans focus réussis sur affichage isolé ; compilation minimale
et contrôle de la bibliothèque Tauri réussis.

Le flot de traces graphiques signalé par capture est corrigé dans les sources
et le binaire de développement : le diagnostic garde les détails des modules
Sion et exclut INFO/DEBUG des bibliothèques graphiques. **Ces derniers
correctifs ne sont pas encore dans une nouvelle archive release.** Le build
release lancé par l'utilisateur après le reboot est terminé ; il précède les
corrections de cette reprise. L'archive `dist/gpui` vérifiée reste `eff3842`.

**Retour utilisateur après relance : la parité avec Tauri n'est pas atteinte.
Une part importante du portage de l'interface reste à faire.**

Lot précédent vérifié (`e990ab0`) : Paramètres réorganisés et restylés, réglages audio et
sons personnalisés raccordés, quatre modèles de transcription, sélecteurs
emoji couleur/GIF et éditeurs de boards repris. Retours du 8 novembre traités
pour les cadres, le Compte ancré, les actifs IA existants, les fonds sans
focus et le vocal/classique/réduit. **61 tests GPUI réussis, 2 ignorés ;
22 tests du moteur IA réussis, 1 ignoré ; 716 clés FR/EN contrôlées.**
Gestes Paramètres/Compte/rail/participants/raccourcis, animation vocale et
fond sans focus vérifiés sur profils fictifs. Compilation debug et sans
fonctionnalités optionnelles réussies. Appareils, F8/F9 globaux et appel
réels restent à essayer. Les détails se trouvent en bas de ce fichier.

**Dernier lot livré : imports, code `eff3842`.** Le vrai bouton
Ajouter ouvre la préparation mème/son. Conversions partagées avec Tauri,
limites, vignettes, emoji/catégorie/gain, réutilisation de l'extrait et
nettoyage contrôlés. 61 tests GPUI et 27 tests du moteur partagé réussis,
conversion audio réelle et deux parcours graphiques isolés réussis.
Compilation sans moteurs optionnels et adaptateur Tauri vérifiés.

**Dernière archive vérifiée : `eff3842`.** Compilation optimisée réussie en 39 min 20 s,
avec les limites du mode jeu. Archive extraite et vérifiée : empreinte,
bibliothèques relocalisées, absence de moteur web et connexion sur profil vide.
`dist/gpui` contient ce lot ; le binaire release peut avoir été reconstruit
par l’utilisateur depuis. Copie de l'archive dans
`sion-gpui/artifacts/releases/eff3842`, avec rapport et empreinte.
Le binaire du lot précédent reste dans `artifacts/releases/e990ab0/sion-gpui`.

Le reste à faire et les critères de validation sont détaillés dans
[parite-gpui.md](parite-gpui.md). Restent notamment Avancé complet, profils
Tauri et éditeur de sons, puis découpe visuelle des imports, albums/lecteurs,
menus de messages et vues de transcription.
Les tests précédents valident le démarrage et certains gestes du prototype.
Leur réussite ne prouve pas la fidélité demandée.

L'archive antérieure a été conservée dans
`sion-gpui/artifacts/releases/avant-imports-eff3842`. Les captures de
l'interface complète utilisent des profils fictifs.

Pour reconstruire ce nouveau code en release et le lancer, après fermeture
de l’ancienne instance :

```sh
bash build-scripts/run-gpui.sh --release
```

Archive : `dist/gpui/sion-gpui-linux-x86_64.tar.gz` et son fichier `.sha256`.
La version installée en production reste inchangée.

| Étape | État | Résultat / vérification restante |
| --- | --- | --- |
| 1. Inventaire Tauri | À approfondir | Sources consultées ; nouvel inventaire des écarts et parcours dans parite-gpui.md. |
| 2. Fondations | Compilé et testé | Couleurs Dark/Light/AMOLED, accents Material, Outfit/Roboto, modèle de disposition et migration des anciennes préférences GPUI. |
| 3. Modularité | Gestes validés sur profils fictifs | Quatre bords, ordre, fermeture isolée, repli, taille, navigation et persistance. Menu des salons à gauche/droite raccordé. |
| 4. Design des vues | Parité non atteinte, travail important restant | Composants et écrans encore simplifiés ; reprendre navigation, chat, bibliothèques, vocal et réglages selon la référence. |
| 5. Personnalisation | Compilé, premiers essais validés | Thèmes JSON, accents libres, fonds par module, voile/flou/ancrage, partage intégré/flottant. Sélecteurs natifs à essayer sur le profil réel. |
| 6. Vérifications | Automatisations réussies ; essais réels restants | 61 tests natifs et 27 du moteur partagé, vues fictives, gestes de disposition/partage/paramètres/import. Vocal réel avec Picsou non validé. |
| 7. Livraison | Prototype empaqueté ; livraison fidèle restante | Archive techniquement vérifiée. Une release de parité attend la reprise des vues et leur comparaison avec Tauri. |

## Ce qui était à reprendre dans le prototype

La première interface GPUI utilisait une palette différente, une navigation
fixe à gauche, un menu seulement affiché/masqué, une largeur commune aux
panneaux et des hauteurs fixes. Elle n'avait ni les mêmes bulles de messages
ni les réglages de fonds par module.

Références : `src/index.css`, `src/themes/{builtin,accent}.ts`, `src/fonts.css`,
`src/stores/useLayoutStore.ts`, `Sidebar.tsx`, `RailServeurs.tsx`,
`MainArea.tsx`, `PanneauLateral.tsx`, `PanelBackground.tsx`,
`apercuPlacementModule.ts` et les composants/CSS du chat et des bibliothèques.

## Changements intégrés dans cette reprise

- `sion-gpui/src/layout.rs` : trois états du menu, seuils de repli,
  tailles indépendantes, placement stable et rectangle du partage flottant.
- `config.rs` : préférences et migration, favoris persistants.
- `ui/theme.rs`, `assets/themes.json`, `assets/fonts` : couleurs existantes,
  accents calculés en Rust, polices intégrées avec licences, thèmes JSON.
- `ui/desktop.rs` : disposition, menus, poignées, aperçu sous le pointeur.
  Le survol ne modifie pas les préférences ; Échap annule le déplacement.
- `ui/chat.rs`, `navigation.rs`, `panels.rs` : rendu des vues, bulles,
  cartes et contrôles compacts ; recherches/filtres séparés sons et mèmes.
- `ui/appearance.rs`, `backgrounds.rs`, `ui/backgrounds.rs` : réglages et
  fonds image/GIF/vidéo, opacité, voile/flou et neuf ancrages. Les fonds
  animés restent silencieux, à 12 images/s, continuent sans focus et sont
  libérés lorsque le module n'est plus affiché.
- `ui/shares.rs` : partage intégré ou flottant, déplacement, taille,
  réintégration et conservation des fenêtres détachées.
- Scripts : contrôle des gestes, nouvelles vues d'aperçu, tests matériels
  successifs et licences des polices ajoutées au paquet.

## Journal de cette reprise

1. Inventaire des écarts et intégration des fondations ; comparaison des
   accents Rust aux résultats du code Tauri sur trois couleurs et deux modes.
2. Premier raccordement de la disposition et de la personnalisation.
3. Première série de 13 vues et gestes de base validés. Les captures ont
   révélé des écarts d'espacement, de taille et d'arrondis ; corrections.
4. Nouvelle série de **25 vues** ouverte puis fermée sans panique : les
   quatre positions de navigation, cinq modules simultanés, rail/masqué,
   clair/AMOLED, fonds, partage, membres, réglages et autres écrans.
5. Gestes étendus validés avec lecture des préférences enregistrées :
   repli, annulation, quatre bords, taille, favoris, navigation, ordre,
   fermeture d'un module et réduction de fenêtre. Partage flottant :
   déplacement, redimensionnement et réintégration validés.
6. **24 tests natifs réussis, 2 ignorés**. Nouveaux cas : migration des
   préférences, géométrie, accents et boucle/pause/libération d'un fond
   vidéo FFmpeg réel. Les tests audio partagent un état global : exécution
   successive avec `--test-threads=1`.
7. Compilation optimisée et packaging terminés ; archive extraite,
   bibliothèques et fenêtre de connexion vérifiées. Taille : environ
   69,7 Mio compressés / 182,6 Mio extraits, modèles et FFmpeg exclus.

## Vérifications reproductibles

```sh
bash build-scripts/run-gpui.sh --test -- --test-threads=1
python3 build-scripts/check-gpui-ui.py
python3 build-scripts/check-gpui-layout.py
python3 build-scripts/check-gpui-package.py
```

Les scripts graphiques capturent uniquement leurs propres fenêtres de test.
Les résultats sont dans `sion-gpui/artifacts/parity` et `artifacts/layout`
(ignorés par Git). La série de 25 vues utilise aussi les scénarios `nav-left`,
`nav-right`, `nav-top`, `nav-bottom`, `layout-many`, `rail`, `hidden`, `light`,
`amoled`, `background`, `share`, `share-floating`, `members` et `poll`.
Le dernier contrôle du paquet a réussi. Les résultats détaillés sont dans
`sion-gpui/artifacts/release/package.json`. Les captures complètes ne
constituent pas encore une comparaison visuelle sur le compte réel.

## À faire ensuite

1. Reprendre les lots de `parite-gpui.md`, en commençant par les composants
   visuels, la navigation et l'écran principal. Comparer chaque lot à Tauri
   avant de le déclarer terminé.
2. Avec Picsou, dans le Chihuahuatistant : émission/réception, sourdine,
   périphériques, reconnexion, écran/son, caméra et bibliothèques entre
   GPUI et le client de production.
3. Essayer les sélecteurs natifs de thèmes/fonds et les autres parcours réels
   listés dans `docs/migration-gpui.md` : QR, notifications, administration,
   imports par URL, ASR/TTS/résumé et récupération depuis un autre appareil.

## Base précédente et mesures

Commits `9ab210c`, `4696d00`, `6d45754` : client expérimental et première
archive. Matrix chiffré entre deux comptes sur serveur jetable, conversion
audio réelle, 21 tests TTS/résumé et 6 tests ASR avaient été vérifiés.
Les deux tests ignorés dans la commande actuelle (Matrix jetable et
conversion d'extrait) ne sont pas relancés pour les changements de design.

Le vocal à plusieurs a été reporté parce que Picsou était en réunion.
La session GPUI connectée a été relevée à **269 Mio PSS**, contre **592 Mio
PSS** dans la capture Tauri 2.0.2 précédente. Cela ne garantit pas une
activité identique et ne valide pas la comparaison en vocal/partage.

À chaque reprise : lire ce fichier et `git status` avant de travailler ;
conserver les modifications utilisateur 2.0.3/Android hors des commits GPUI.

Dernier retour utilisateur : « on est très loin ». Le bilan précédent était
trop optimiste sur le portage des vues. Le prototype reste utilisable pour
développer et tester ; la reproduction fidèle de Sion reste le travail actif.

## Reprise après demande de fidélité visuelle

Lot actif : écran principal, navigation et chat. Une référence reproductible
utilisant les vrais composants React existe dans `build-scripts/gpui-reference` ;
les captures sont produites par `capture-gpui-reference.mjs`, sur un profil
fictif dont le réseau externe est bloqué. Les mesures de géométrie sont
conservées avec les images. Le client natif n'utilise pas ce rendu web.

Changements en cours : icônes SVG originales de Sion, commandes natives aux
dimensions explicites, carte du compte avec profil/avatars réels, liste des
salons et navigation réorganisées, en-tête et saisie du chat repris.
## Point de reprise — 6 novembre, 23 h 39

Branche `feat/gpui-interface`, base `68d5342`. Le travail ci-dessous est
encore non commité. Le binaire optimisé livré précédemment reste inchangé :
il ne contient pas les nouvelles corrections visuelles.

### Écrit et vérifié par comparaison

- La référence locale monte les vrais composants React, avec un compte
  fictif et des requêtes externes bloquées. Elle capture sept dispositions
  et conserve leurs dimensions dans `artifacts/reference`.
- Les icônes originales, les polices statiques avec l'espacement du CSS,
  la navigation, les salons, le compte, l'en-tête, les actions de messages
  et la saisie ont été repris. Le profil Matrix réel alimente maintenant
  le nom et l'avatar du compte.
- Les captures GPUI `parity-shell` et `parity-rail` sont produites. Sur
  l'écran principal à 1440 × 900, les rectangles principaux correspondent
  à la référence, à l'inset des bordures près. Les bulles et la saisie
  sont proches ; le code reste visuellement différent.
- Le chargement de l'historique se déclenche au défilement ; un événement
  explicite termine son indicateur, y compris sans nouveaux messages.

### Écrit, contrôle encore à faire

- Le scénario masqué a révélé une panique GPUI « hover style already set ».
  Le double gestionnaire de survol est retiré ; il faut recompiler et
  relancer la série des sept dispositions.
- Une police monospace Noto avec sa licence et son dérivé natif sont
  ajoutés pour corriger les blocs de code. Capture après compilation
  encore nécessaire.
- Les préférences et commandes de volume/activation séparés pour les
  deux boards, ainsi que les deux états de curseurs, sont ajoutés.
  Le nouveau rendu et le raccordement audio restent à terminer ; ne pas
  présenter cette partie comme testée.

### Prochaine étape concrète

1. Reproduire les cartes, la recherche, les catégories et le pied de la
   soundboard, puis ses variantes verticale et horizontale. Les captures
   de référence `soundboard` et `soundboard-bottom` existent avec un vocal
   fictif. Monter le même état dans l'aperçu GPUI.
2. Terminer les volumes/activations et leur application aux lectures.
3. Reprendre les vignettes de mèmes et l'onglet Voix ; leur présentation
   est encore celle du prototype.
4. Recompiler en développement, comparer les captures et rejouer les
   gestes de déplacement/redimensionnement. Exécuter les tests natifs
   successivement avant de commiter ce lot.
5. Continuer ensuite les appels/caméras/partage et les réglages selon
   `parite-gpui.md`. La parité complète reste à atteindre.

Les compilations restent limitées à un job et un cœur. Toujours utiliser
`run-gpui.sh` ou charger `gpui-environment.sh`, sinon WebRTC se recompile.
Ne pas relancer la longue compilation optimisée à chaque retouche.

## Point de reprise — 7 novembre, 0 h 05

Ce point remplace les tâches « contrôle encore à faire » du point précédent.

- **Compilé** : nouveau rendu natif des sons/mèmes, catégories hiérarchiques,
  recherche et ajout intégré, cartes verticales/horizontales, vignettes réelles,
  onglets Sons/Voix et première galerie de voix. Les imports/édition/suppression
  restent raccordés aux commandes existantes. Les droits d’ajout viennent du
  salon Matrix de la bibliothèque.
- **Raccordé et testé unitairement** : volumes/activations sons/mèmes distincts,
  côté lecture locale et réception, conservation des choix ; le volume du
  lecteur multimédia ne modifie plus celui des bibliothèques. La génération
  depuis une voix enregistrée réutilise son extrait Matrix et sa transcription.
  Ce parcours reste à essayer avec un modèle réel ; les tests ne le valident pas.
- **Comparé** : onze vues natives ouvertes/fermées sans panique. Les sept
  dispositions `shell`, `rail`, `hidden`, `nav-left`, `nav-top`, `nav-right`,
  `sidebar-right` passent le contrôle de rectangles. Le plantage du menu
  masqué et l’écart des paragraphes simples sont corrigés. Les deux boards
  sont aussi capturés en positions droite et basse. Les couleurs des vignettes
  fictives sont corrigées pour le format BGRA attendu par GPUI.
- **Tests natifs** : 25 réussis, 0 échec, 2 ignorés (Matrix jetable et conversion
  d’extrait). Les trois scénarios de gestes ont ensuite réussi : repli complet/rail/masqué,
  annulation du déplacement, quatre bords, redimensionnement, favori par
  menu contextuel et persistance, ordre des modules, fermeture isolée,
  fenêtre étroite, déplacement/taille/réintégration du partage flottant.
  Un passage intermédiaire avait perdu X11 ; l’accès a été revérifié, les
  scénarios rejoués avec succès et le test protège désormais le journal
  contre une boucle au démarrage. Le journal complet intermédiaire est
  conservé compressé.

Comparaison reproductible :

```sh
node build-scripts/capture-gpui-reference.mjs shell rail hidden nav-left nav-top nav-right sidebar-right soundboard soundboard-bottom memeboard memeboard-bottom
python3 build-scripts/check-gpui-ui.py parity-shell parity-rail parity-hidden parity-nav-left parity-nav-top parity-nav-right parity-sidebar-right parity-soundboard parity-soundboard-bottom parity-memeboard parity-memeboard-bottom --destination sion-gpui/artifacts/matched
python3 build-scripts/compare-gpui-layouts.py
```

Les résultats incluent `geometry-comparison.json` et `comparison.html`
(superposition réglable). Ces artefacts sont ignorés par Git ; les scripts
et fixtures permettant de les reproduire font partie du code.

**À reprendre ensuite** : les vues caméras/partage et appel, puis finir le
parcours Voix, les non-lus/menus de compte et de salon, les médias du chat
et les réglages selon
`parite-gpui.md`. La coloration de certains éléments Rust dans les blocs de
code, les aperçus animés et les panneaux très bas restent à affiner.

Le binaire à jour est `src-tauri/target/debug/sion-gpui` ; lancement avec
`bash build-scripts/run-gpui.sh`. **La release et son archive n’ont pas été
reconstruites** : les relancer n’affichera pas ces changements.

## Correctifs après retour utilisateur — 7 novembre

Retour : erreur de périphérique à l’entrée en vocal, occupants absents dans
les salons vocaux, messages superposés. Priorité donnée à ces trois régressions
avant de continuer les vues caméras/partage.

- **Audio** : ADM et périphériques initialisés avant la connexion LiveKit ;
  le premier démarrage peut être repris pendant l’énumération. Les entrées
  provisoires vides sont écartées, un périphérique mémorisé absent revient
  au défaut disponible. Un changement de volume ne réinitialise plus les
  périphériques. Les erreurs indiquent l’étape et le périphérique concernés.
  Diagnostic local `--check-audio-devices` réussi : démarrage/arrêt du micro,
  trois entrées et quatre sorties, capture sortante désactivée. Cela ne
  valide pas encore une entrée réelle dans le Chihuahuatistant.
- **Occupants** : `Salon.voice_users` n’était pas rendu dans le nouveau
  menu. Les avatars, le nombre et la liste dépliable Matrix sont rétablis,
  avant même de rejoindre l’appel ; états micro/casque et parole raccordés.
  Le double-clic sur un salon vocal rejoint l’appel. Le rail montre aussi
  les mini-avatars des occupants.
- **Chat** : superposition reproduite sur une liste Markdown suivie de
  paragraphes. Le renderer de listes imbriquées de gpui-component pouvait
  réduire la hauteur sous le texte peint. Les blocs sont désormais disposés
  par GPUI ; le composant sélectionnable sert aux feuilles. Le document
  Markdown est mis en cache avec une limite et vidé à la déconnexion.
  La dépendance `markdown` existait déjà dans le verrou Cargo natif.
- **Contrôles ajoutés** : `check-gpui-chat.py`, fixtures longues/groupées et
  occupants. Le premier passage avec listes, code, paragraphes, défilement
  et trois tailles a réussi ; le passage final inclut les messages groupés.
  Les 26 tests natifs ont réussi, deux intégrations restent ignorées.

Le code nouveau est dans le binaire de développement. La fenêtre déjà ouverte
utilise l’ancien code jusqu’à sa fermeture puis une relance avec
`bash build-scripts/run-gpui.sh`. La release précédente reste inchangée.

À la prochaine reprise : lire les résultats du contrôle final, puis faire
retester l’entrée en vocal après relance. La question sur le texte exact de
l’erreur a été posée, sans réponse à ce stade. Ne pas annoncer un essai vocal
réel réussi sur la seule base du diagnostic matériel local.

## Fluidité et scintillement — 7 novembre, matin

- **Cause mesurée et corrigée** : les miniatures étaient décodées et
  redimensionnées en boucle. Le cache supprimait arbitrairement des images
  visibles, ensuite redemandées par le rendu. Le processus réel atteignait
  environ 465 % CPU, dont plusieurs workers de chargement d’images.
- **Nouveau comportement** : chargement seulement quand l’image croise la
  zone visible, dimensions adaptées à l’usage (128/256/1024), cache LRU
  borné à 32 Mio et 256 entrées, priorité aux images effectivement peintes.
  Un simple passage de rendu ne demande plus les miniatures hors écran.
- **Vérifié** : 27 tests natifs réussis, deux intégrations ignorées. Le
  scénario `check-gpui-images.py` avec 160 entrées et un serveur HTTP local
  charge 13 images distinctes, aucune deux fois, puis mesure 1 % CPU au
  repos. Capture inspectée : images présentes. Le contrôle du chat groupé,
  défilé et redimensionné a également réussi avant ce changement de cache.
- **Retour réel après relance** : l’utilisateur confirme une amélioration,
  mais l’interface reste saccadée. Les workers d’images sont maintenant au
  repos ; le fil principal utilise encore presque un cœur. Un second
  profil CPU montre du calcul de disposition Taffy. Il faut identifier
  quels éléments et quelle fréquence de mise à jour le sollicitent avant
  d’annoncer la fluidité rétablie.

**En cours** : profiler le rendu restant, corriger, puis rejouer les contrôles
du chat, des images et des dispositions. Les corrections depuis `5b0bde9`
ne sont pas encore commitées. L’essai vocal réel reste à confirmer.

Les avertissements CUDA indiquent l’absence des codecs vidéo NVIDIA dans
la dépendance WebRTC ; ils ne désactivent pas le GPU de GPUI. Les autres
messages signalent du code inutilisé de la migration et une dépendance à
adapter à une future version de Rust. La compilation réussit. Le lanceur
utilise actuellement le profil `dev`, sans optimisation ; la release et
son archive restent antérieures à ces correctifs.

## Point validé — 7 novembre, 9 h 30

### Corrections supplémentaires compilées

- Les boards verticaux construisent maintenant uniquement les rangées
  proches de la zone visible avec `gpui::list`. Les hauteurs des libellés
  restent variables, les cartes d’une rangée conservent la même hauteur,
  et les filtres ou changements de largeur invalident les mesures mises
  en cache. Les clics, menus contextuels, favoris et contrôles d’édition
  utilisent les mêmes cartes qu’avant. Le rendu horizontal reste à
  optimiser pour les très grandes bibliothèques.
- Les notifications vocales identiques ne redessinent plus toute
  l’interface : filtrage côté service et côté réception. Un test envoie
  100 fois les mêmes locuteurs puis leur arrêt et vérifie deux changements.
- Le wrapper `request_image` devenu inutile a été supprimé. Les six
  avertissements de code inutilisé restants ne bloquent pas le lancement.

### Résultats vérifiés

- **28 tests natifs réussis, 0 échec, 2 ignorés** (Matrix jetable et
  conversion réelle d’extrait). Compilation de développement terminée.
- **Images, grande bibliothèque** : scénario local étendu à **1 600 mèmes**,
  six cartes construites au départ, 13 chargements initiaux en comptant
  les avatars/logos. 21 images distinctes après défilement aller-retour,
  aucune rechargée. CPU au repos 2,0 % sur ce passage, réponse de la
  géométrie au redimensionnement en 85 ms. Le test attend désormais la fin
  des décodages avant la mesure CPU ; un passage intermédiaire mesurait
  encore ces décodages. Ces chiffres concernent une fixture X11 isolée
  en développement, pas le vocal réel sous Wayland.
- **Chat et occupants** : contrôles des blocs longs/groupés, listes,
  code, défilement et trois tailles réussis ; occupants Matrix visibles
  sans rejoindre l’appel, fermeture/réouverture du groupe réussies.
- **Design** : onze vues ouvertes et capturées, les sept dispositions
  repassent le comparateur de rectangles (tolérances inchangées).
- **Modularité** : trois scénarios de gestes réussis, incluant les
  favoris des cartes après leur passage au rendu par rangées visibles.

### Prochaine reprise

1. Faire fermer puis relancer **GPUI seulement** avec
   `bash build-scripts/run-gpui.sh`. Le processus utilisateur ouvert
   pendant ces travaux utilise encore le binaire antérieur. Confirmer
   les saccades/scintillements dans sa session réelle, puis mesurer ce
   nouveau processus si nécessaire. Ne pas annoncer la résolution
   complète sur la seule base de la fixture.
2. Confirmer l’entrée en vocal et l’audio bidirectionnel avec Picsou.
   Le diagnostic matériel local est réussi ; cet essai réel reste ouvert.
3. Continuer la parité appel/caméras/partage, Voix, menus/non-lus, médias
   du chat et réglages selon `parite-gpui.md`, puis produire une release.

Le code et les scripts de ce lot sont sauvegardés sur
`feat/gpui-interface`. Les modifications Tauri/Android 2.0.3 de l’utilisateur
restent séparées. Le binaire à essayer est
`src-tauri/target/debug/sion-gpui` ; **l’ancienne release et l’archive ne
contiennent toujours pas ces changements**.

## Retours Manjaro et hauteurs — 7 novembre, suite du matin

L’utilisateur parle de l’**espace Matrix Manjaro et de ses salons dans Sion**,
pas de son système d’exploitation. Priorités ajoutées : 1 500 membres lents,
salon sans messages et interface figée ; cartes de mèmes beaucoup trop hautes ;
images de chat superposées avant l’entrée en vocal, puis correctement disposées
après le double-clic. Les trois captures fournies ont été lues.

### Causes identifiées et changements en cours

- Le panneau des membres clonait/triait/construisait toute la liste à chaque
  rendu. Passage à des détails partagés par `Arc`, tri à réception et liste
  native ne construisant que les lignes visibles.
- Un fil déjà présent mais vide empêchait la demande initiale d’historique.
  Ce cas déclenche désormais une pagination lorsque `a_plus` est vrai.
  Les sélections en cours sont suivies ; une requête identique de détails ou
  d’historique ne se multiplie plus pour le même salon. Une erreur libère
  l’état de chargement ; les permis se libèrent aussi à l’annulation.
- Les listes contraintes par un panneau utilisent `ListSizingBehavior::Auto`
  afin d’éviter la mesure intrinsèque préliminaire sans largeur. Les titres
  de cartes sont limités à deux lignes comme dans le CSS Tauri et leur
  hauteur maximale est bornée. Les pièces jointes réservent 240 px avant
  le décodage et leurs conteneurs ne rétrécissent plus sous leur contenu.
- Le profil CPU réel montrait aussi beaucoup de déchiffrement du magasin
  et de traitement des noms sur les workers. Dans le cœur Matrix partagé :
  profils mis en cache jusqu’aux changements de membres ; notifications du
  cache regroupées avant traitement ; accusés lus par événement quand cela
  demande moins de requêtes que par membre ; calcul de placement des lecteurs
  indexé en une passe. La lecture de l’historique publie les messages avant
  d’attendre l’envoi de l’accusé au serveur.

### Contrôles préparés, résultats encore à obtenir

- `check-gpui-large-room.py` : 1 500 membres avec défilement et taille de
  fenêtre, demande d’historique sur cache vide, photos HTTP locales retenues
  puis libérées, comparaison des hauteurs avant/après, entrée vocale simulée
  sans micro/Matrix/LiveKit. Ces cas ne prouvent pas l’accès au vrai Manjaro.
- Bibliothèque de 1 600 mèmes enrichie de titres très longs et de mots sans
  espaces, contrôle de la hauteur des cartes.
- Tests des requêtes en cours et de leur annulation, du partage/invalidation
  des profils, et des lecteurs pour 1 500 membres / 20 000 événements.

**À reprendre** : terminer la compilation, exécuter ces contrôles et les tests
du cœur Matrix partagé, corriger leurs échecs, rejouer les régressions de chat
et de disposition, puis sauvegarder le lot sur la branche GPUI. Ne pas faire
relancer l’utilisateur avant d’avoir vérifié ces cas. L’ancienne release reste
inchangée ; les modifications Tauri/Android de l’utilisateur restent séparées.

## Point Manjaro vérifié — 7 novembre, 10 h 10

Ce point remplace les contrôles « encore à obtenir » ci-dessus.

- **Compilé** : le binaire de développement contient les correctifs des
  grandes listes et de l’historique vide, le regroupement des demandes et
  mises à jour, les optimisations du cœur Matrix partagé et les tailles
  bornées des cartes/pièces jointes. Les accusés du chat résument au plus
  trois noms puis le nombre restant : afficher les 1 500 noms à chaque
  message produisait un autre contenu de taille non bornée.
- **Membres/lecteurs** : fixture avec 1 500 membres et 1 500 lecteurs,
  14 lignes initiales construites. Défilement et redimensionnement réussis,
  réponse de la géométrie en 207 ms au dernier passage (167 ms au premier).
  Le résumé des lecteurs reste sur deux lignes au plus.
- **Historique** : le scénario avec fil présent mais vide affiche l’état
  de chargement et demande la pagination. L’état de sélection évite les
  relances à chaque mise à jour de la liste des salons, et une nouvelle
  tentative reste possible après erreur. Le permis de requête empêche deux
  paginations concurrentes pour le même salon et se libère à l’annulation.
- **Pièces jointes** : le premier test ne contrôlait que les cadres des
  messages et des aperçus, et laissait passer une bulle de 820 px dans un
  message mesuré à environ 403 px. L’inspection de capture a révélé l’écart.
  Le contrôle a été renforcé pour vérifier aussi chaque bulle ; son échec
  a été reproduit avant le dernier correctif. Un cadre d’image de 240 px,
  sa fiche de 314 px avec pied de deux lignes, des dimensions concrètes et
  un observateur dans le cadre borné évitent cet étirement intrinsèque.
  Le test renforcé passe avant/après le décodage HTTP volontairement retardé,
  après défilement, à deux tailles, et après double-clic d’entrée vocale
  **simulée**. La capture finale a été inspectée : bulles et messages séparés.
- **Mèmes** : 1 600 entrées, titres longs et mots sans espaces, six cartes
  initiales ; aucune hauteur supérieure à la borne du contenu. Treize
  images initiales, pas de rechargement au retour en haut, 2 % CPU au repos
  et réponse de redimensionnement en 84 ms sur la fixture. Capture inspectée.
- **Tests** : 168 tests du cœur Matrix réussis ; 29 tests GPUI réussis,
  deux intégrations ignorées. Les tests du cœur incluent le partage et
  l’invalidation des profils et le placement des lectures pour 1 500 membres
  avec 20 000 événements de signalisation. Le premier lancement des tests
  du workspace Matrix a reconstruit ses dépendances, limité à un cœur.
- **Régressions** : chat Markdown long/groupé, code, listes, défilement,
  trois tailles et occupants vocaux réussis ; sept dispositions repassent
  le comparateur de rectangles ; les trois scénarios de gestes sont réussis.

### Reprise suivante

1. Faire fermer GPUI puis relancer `bash build-scripts/run-gpui.sh`.
   Vérifier **dans le vrai espace Matrix Manjaro** l’ouverture des membres
   et les messages des salons, puis les images d’un salon vocal sans le
   rejoindre et les hauteurs des mèmes. Les scénarios locaux ne valident
   pas cette session réelle ni ses performances réseau/fédération.
2. Si les performances restent insuffisantes, profiler ce nouveau processus
   sur ce parcours. Les panneaux de membres/boards **horizontaux** restent
   à virtualiser ; les panneaux très bas restent à affiner. Le profil de
   développement conserve le coût du code non optimisé.
3. Reprendre ensuite la parité appel/caméras/partage, Voix, menus/non-lus,
   médias du chat et réglages. Confirmer aussi le vrai vocal bidirectionnel
   avec Picsou. Fabriquer une nouvelle release quand le lot est validé.

Le lot est sauvegardé sur `feat/gpui-interface`, main reste inchangé. Les
trois fichiers du cœur Matrix modifiés font partie de ce correctif ; les
changements Tauri/Android 2.0.3 préexistants de l’utilisateur restent exclus.
**Binaire à jour :** `src-tauri/target/debug/sion-gpui`.
**Release et archive :** toujours antérieures à ces corrections.

## Nouveaux retours et travaux — 7 novembre, après 10 h 20

Retours : changements de salon/espace et 1 512 membres toujours lents,
remontée d’historique lente ; capture de cartes de fichiers/code comprimées
en colonnes ; réaction emoji peu lisible ; visionneuse décentrée/coupée.
Les trois captures `101340`, `101759`, `101810` ont été inspectées.

L’overlay demandé a été clarifié : **mèmes par-dessus les autres fenêtres**,
pas curseurs du partage ni mini-fenêtre vidéo. Il manque toujours dans GPUI.
Le rendu natif Tauri existe dans `src-tauri/src/meme_pop.rs` et ses hôtes
Wayland/X11/Win32. Sa boucle `lire` et ses cadres sont indépendants de
l’interface, mais les points d’entrée utilisent AppHandle/voice_native,
les helpers ffmpeg/video_timing et la police de cursor_overlay. À extraire
ou adapter pour GPUI ; ne pas annoncer cet overlay rétabli.

### Changements compilés ou en cours de contrôle

- Une autre lecture exhaustive des profils existait dans `synchro::lire`,
  à chaque publication de la liste des salons. Pour un grand salon, le
  classement MP ne nécessite pas les adhésions complètes ; pour un petit
  salon, les identifiants/adhésions suffisent. Seuls les profils des personnes
  présentes en appel sont maintenant lus. Les règles de MP/départ restent
  couvertes par les tests du classificateur, avec un cas ajouté à 1 512 membres.
- Les fils et accusés d’un salon masqué ne notifient plus l’écran principal.
  Le fil actif remplace seulement la plage changée et sa frontière de
  regroupement, en conservant l’ancre visible et les mesures des autres
  messages. Le test local F6 prouve la réception de 20 messages antérieurs,
  F7 injecte 100 mises à jour d’un autre salon : **un seul rendu principal**
  au passage vérifié. Les premiers essais utilisaient des noms de touches
  xdotool minuscules qui n’étaient pas envoyés ; corrigé et preuve d’exécution
  ajoutée au contrôle, sans compter ce premier essai comme validé.
- `update_board` rechargeait une bibliothèque vide à chaque navigation.
  Le contexte demandé est désormais mémorisé séparément du contenu vide,
  avec possibilité de nouvelle tentative après erreur.
- La capture « Markdown » montre aussi des métadonnées `application/zip`
  réparties caractère par caractère. Les cartes **sans image** ont maintenant
  une largeur déterminée et une hauteur de 66 px ; nom et MIME restent sur
  leur ligne. Les cas mixtes avec vrais blocs de code et pièces jointes,
  alignés à gauche/droite, sont dans `check-gpui-chat-media.py`.
- Les réactions reprennent la pastille Tauri (emoji séparé du compteur).
  Forcer Noto Color Emoji dans le texte produisait encore un glyphe manquant
  sur cet hôte. Le rendu utilise donc le bitmap couleur de la police Noto
  intégrée (11 Mio, OFL copiée), après composition Unicode par rustybuzz déjà
  dans le verrou natif. Cache d’images borné à 8 Mio. Contrôle visuel/couleur
  réussi ; test ajouté pour tons de peau, ZWJ, drapeaux et VS16.
- Visionneuse : dimensions concrètes calculées pour tenir dans la fenêtre,
  proportions conservées et petites images non agrandies automatiquement ;
  zoom/retour ajusté et défilement. Le clic charge l’original via le cache
  média au lieu de réutiliser la vignette ; le nom d’origine est conservé.
  Les contrôles portrait/paysage/petite image sont en cours ; le premier
  essai a révélé un défilement en zoom à corriger. Ne pas le présenter fini.

### Prochaine étape immédiate

1. Terminer les contrôles de visionneuse et d’historique, les tests natifs
   et du cœur Matrix, puis les régressions de chat et de disposition.
2. Construire et proposer **le binaire optimisé** : les essais utilisateur
   récents utilisent toujours le profil de développement sans optimisation.
   Le profil réel `switching.data` montre surtout Taffy, gestion des éléments
   et traitement audio non optimisé. Les workers Matrix au repos de ce
   prélèvement ne justifient pas de leur attribuer toute la lenteur.
3. Mettre à jour les artefacts/notes et sauvegarder le lot ; retester ensuite
   sur le véritable espace Matrix Manjaro. La release précédente reste
   ancienne tant que sa compilation n’est pas terminée.
4. Rétablir l’overlay natif des mèmes, puis reprendre les autres lots de
   parité selon `parite-gpui.md`. Les changements Tauri/Android préexistants
   restent séparés de nos correctifs.

## Contrôles du lot fichiers/images/navigation — 7 novembre

- **32 tests GPUI réussis**, deux intégrations ignorées ; **169 tests du
  cœur Matrix réussis**. Le cas de classement de grand salon et les variantes
  d’emojis (teinte de peau, ZWJ, drapeau, VS16) sont inclus.
- `check-gpui-chat-media.py` passe les cartes ZIP et les vrais blocs de code,
  aux deux alignements, après défilement et dans deux tailles de fenêtre.
  Une vérification des pixels confirme la réaction en couleur.
- Remontée locale de 20 messages : ancre visible conservée. Cent mises à
  jour d’un autre salon : zéro rendu principal au dernier passage (un au
  premier). La mesure de 416 ms dans l’ancien JSON incluait l’attente de
  stabilisation du test : ce n’est pas une mesure réseau/pagination. Le champ
  est renommé `prepend_observation_delay_ms` pour éviter cette confusion.
- Les trois formats de visionneuse passent : portrait, paysage, petite
  image ; proportions, centrage dans le cadre, agrandissement, défilement
  et retour ajusté, y compris en fenêtre étroite. Un `ScrollHandle` conservé
  dans la vue a corrigé la perte du défilement à la reconstruction. Les
  captures de code et de visionneuse ont été inspectées.
- Les régressions Markdown long/groupé, occupants et les sept dispositions
  repassent ; le comparateur de rectangles reste dans ses tolérances.
- Les licences Noto Mono et Noto Color Emoji sont ajoutées au script de
  paquetage. Le fichier Noto Color Emoji est intégré au binaire ; aucun
  téléchargement d’emoji à l’affichage. Le cache des réactions est borné.

**Compilation optimisée en cours** : source stable, `run-gpui.sh --release
--build-only`, un cœur/un job. Les dépendances sont réutilisées ; le cœur
Matrix puis le client sont recompilés. Ne pas donner l’ancienne archive comme
version corrigée avant la fin du paquetage et de sa vérification déplacée.
Le code testé de ce lot est sauvegardé sur la branche GPUI avant la fin de
cette compilation. La prochaine action est d’attendre sa fin, fabriquer et
vérifier l’archive, puis noter l’empreinte et le résultat du lancement déplacé. Puis proposer de fermer GPUI et relancer
**avec `--release`** pour l’essai réel. L’overlay des mèmes reste à rétablir.

### Reprise concrète pour l’overlay des mèmes

1. Séparer l’adaptateur Tauri du lecteur natif `meme_pop::lire` et de ses
   cadres. Conserver les hôtes Wayland layer-shell, X11 et Win32 existants :
   une fenêtre flottante GPUI ordinaire ne garantit pas le passage au-dessus
   des jeux en plein écran sous Wayland.
2. Proposer une entrée sur fichier local déjà mis en cache, avec nom de
   l’émetteur, gain et annulation. Raccorder `VoiceEvent::Meme { path, gain }`
   au lieu d’ouvrir le lecteur intégré ; conserver limite de trois mèmes,
   durée maximale, fermeture et son synchronisé à la première image.
3. Raccorder coupure de la memeboard, sourdine et départ du vocal, en gardant
   la voie audio native utilisée pour l’annulation d’écho. Tester une vidéo
   synthétique locale avant les envois/réceptions réels dans le salon.

Ce plan est préparé ; le moteur n’est pas encore extrait ni raccordé.

## Livraison optimisée du lot — 7 novembre, 12 h 54

- Source : `c22985b`, sur `feat/gpui-interface`. La compilation optimisée
  est terminée en **29 min 07 s**, sous les limites habituelles d’un cœur.
  La fin du travail LLVM était effectivement occupée sur une seule tâche.
- Paquet reconstruit dans `dist/gpui/sion-gpui-linux-x86_64.tar.gz` :
  **79,7 Mio** compressés, **194,1 Mio** extraits, dont **163,0 Mio** pour le
  binaire dépouillé. Ces chiffres mesurent les fichiers, pas la RAM.
- SHA-256 : `983339d2e45619ca7c3d28465a80104ae6ebadcda3c084f3dcf2552a83709e3f`.
- `check-gpui-package.py` réussi : empreinte, extraction dans un autre
  dossier, bibliothèques ASR résolues depuis le paquet, aucune dépendance
  WebKit/JavaScriptCore/WRY/Tauri. Fenêtre de connexion ouverte et fermée
  normalement sur un profil temporaire vide ; capture inspectée.
  Rapport : `sion-gpui/artifacts/release/package.json` (ignoré par Git).
- Les **32 tests GPUI**, **169 tests Matrix**, cinq scénarios fichiers/
  historique/visionneuse et contrôles de chat/disposition décrits au-dessus
  restent le point de validation de cette source. Pas de redémarrage ni
  de modification du profil connecté de l’utilisateur pendant ces essais.

### Reprise après relance utilisateur

Fermer l’instance GPUI actuelle puis lancer :

```sh
bash build-scripts/run-gpui.sh --release
```

La commande sans option reste une compilation de développement non
optimisée. Vérifier sur le **véritable espace Matrix Manjaro** : ouverture
des 1 512 membres, changement d’espace/salon, remontée dans l’historique,
code/pièces jointes, réactions et ajustement/zoom des images. Les mesures
locales ne prouvent pas encore que toute la lenteur réelle a disparu.

Prochain travail de portage : overlay des mèmes au-dessus des autres
fenêtres, selon le plan précédent, puis les lots de parité et les essais
vocaux réels. L’overlay n’est pas rétabli dans cette release. `main` et les
modifications Tauri/Android préexistantes n’ont pas été intégrés à ce lot.

## Reprise migration — 7 novembre, après l’essai release

Relevés mémoire à la demande de l’utilisateur : Tauri **741,4 Mio PSS** /
**945,5 Mio RSS**, puis GPUI release **254,3 Mio PSS** / **368,1 Mio RSS**
à 14 h 21. L’exécutable GPUI a été confirmé dans `target-release/release`.
Tauri était fermé au second prélèvement ; ces états ne sont pas une mesure
à activité identique. L’utilisateur autorise la poursuite du portage.

### Lot overlay des mèmes — raccordement en cours

- Le lecteur et les cadres sont extraits de `meme_pop.rs` vers
  `src-tauri/src/meme_overlay.rs`, partagé directement par Tauri et GPUI.
  Les hôtes Wayland layer-shell, X11 et Win32 restent natifs. Le petit
  tampon GDI Win32 est partagé avec l’overlay des curseurs.
- GPUI réserve une des trois places avant de télécharger le média,
  borne le fichier accepté à 6 Mio, garde l’expéditeur et le gain et lance
  le lecteur sur son propre fil. Le fichier temporaire est libéré à la
  fermeture. Les mèmes ne passent plus par le lecteur intégré du chat.
- L’annulation invalide aussi les téléchargements en attente, notamment
  lors d’une désactivation/réactivation rapide. La sourdine, le départ,
  le changement d’appel et la désactivation de la memeboard la déclenchent.
  Le son réutilise la voie native avec référence d’annulation d’écho.
- Le délai par émetteur est aligné sur Tauri (5 s), la durée publiée sur
  10 s. L’envoi vocal n’attend plus le téléchargement local du mème.
- Un contrôle local silencieux est ajouté au binaire de développement,
  sans ouvrir de profil ni envoyer de données au salon. La compilation,
  les essais d’affichage/annulation et le contrôle du client Tauri restent
  à terminer ; **ne pas annoncer cet overlay comme validé à ce stade**.
- La résolution Cargo hors ligne échouait sur une version macOS pourtant
  déjà verrouillée ; la résolution avec accès au registre a ajouté les six
  dépendances natives nécessaires, sans mise à jour générale du verrou.

Prochaines étapes : compilation et corrections éventuelles, vidéo/GIF
synthétiques avec lecture complète et annulation, test de réservation et
des commandes vocales, vérification Tauri, puis compilation optimisée et
mise à jour du paquet. Les écarts visuels des autres lots restent ouverts.

### Premier contrôle de l’overlay

- **40 tests GPUI réussis, deux ignorés** au premier passage. Un cas prouve
  que couper le micro laisse les mèmes reçus actifs, tandis que sourdine,
  désactivation et départ les invalident immédiatement. La réactivation
  ne rend pas valable l’ancienne requête.
- Six essais locaux silencieux réussis : vidéo de 3 s, annulation à 1,2 s
  et GIF transparent, sur X11 puis Wayland sans `DISPLAY` (donc sans repli).
  Vidéo : 144 000 échantillons mono décodés ; GIF : aucune piste sonore.
  Fermeture à 1 210 ms sous X11 et 1 238 ms sous Wayland pour l’annulation.
- Les fenêtres X11 font 452×268 px (vidéo) et 352×212 px (GIF), sont en
  `override_redirect` et ont une région d’entrée vide : clic traversant
  vérifié via XShape. Captures des seules fenêtres de test inspectées.
  L’hôte Wayland est confirmé par son journal, sans repli X11 possible.
- Les essais sont dans `check-gpui-memes.py` ; rapports/captures ignorés
  sous `sion-gpui/artifacts/memes`. Le contrôle Tauri est encore en cours.
- Écart connexe repéré pour le lot imports : GPUI autorise encore 15 s /
  32 Mio dans ses formulaires et conversions, contre 10 s / 3 Mio côté
  préparation Tauri et 6 Mio acceptés à réception. Il faut aligner ce
  parcours avant de présenter les imports de mèmes comme équivalents.

### Contrôles terminés, préparation de la release overlay

- **41 tests GPUI réussis, deux ignorés** sur la source finale du lot.
  Ajout du contrôle de conversion alpha RGBA vers BGRA prémultiplié. La
  requête d’un mème est réservée avant de détacher son téléchargement ;
  une annulation antérieure à l’exécution de cette tâche reste effective.
- `cargo check --lib --locked --offline` Tauri réussi après extraction.
  Les trois avertissements temporaires d’API d’annulation inutilisée dans
  Tauri ont été éliminés en utilisant cette API dans le lecteur commun.
  Les anciens avertissements WRY/CUDA restent indépendants de ce lot.
- Dernier contrôle graphique : X11 vidéo 3 497 ms, arrêt à 1 264 ms après
  signal prévu à 1 200 ms, GIF 1 173 ms ; Wayland 3 484 / 1 260 / 1 170 ms.
  Deux captures successives X11 différentes confirment aussi l’animation.
  Le son est décodé mais volontairement non joué dans ces contrôles.
- Le microphone et le salon réel de l’utilisateur n’ont pas été utilisés.
  Émission/réception avec un autre participant, audio audible/synchronisé,
  comportement en jeu et Windows restent à tester en conditions réelles.

Le code est stable pour la compilation optimisée. La release et l’archive
du lot overlay ne doivent pas être annoncées livrées avant leur paquetage
et le contrôle d’extraction/démarrage. L’utilisateur garde son instance
release précédente ouverte pendant ce travail. Prochain lot : imports de
mèmes et poursuite de la fidélité visuelle selon ses retours prioritaires.

## Priorités précisées par l’utilisateur — 7 novembre après 14 h 49

L’utilisateur signale que les menus sont très éloignés du style Sion
(réglages et édition des boards), que le cercle de parole est en retard,
que le survol des occupants a disparu du rail, que les membres n’ont pas
la même présentation, et que sons et raccourcis manquent. Il précise que
« HS » décrit ici l’esthétique, pas un menu qui ne s’ouvre pas.

- Compilation release overlay **arrêtée volontairement** avec SIGINT dans
  notre seul scope `sion-gpui-build-180336.scope`, pour grouper ces corrections.
  Aucun processus de l’application utilisateur n’a été arrêté. L’archive
  optimisée reste celle du commit `c22985b` jusqu’au nouveau paquetage.
- Quatre références des réglages Tauri sont capturées avec des données
  fictives et les requêtes externes bloquées : Général, Audio, Canal,
  Raccourcis. Les composants correspondent au tag 2.0.2. Le panneau de 280 px
  à cinq onglets remplace la grande modale GPUI pour ces réglages.
- En cours : cartes/interrupteurs et sélection audio au style Sion,
  édition compacte mème 420 px / son 560 px, restitution du volume au lieu
  de le remettre à 100 % lors d’une édition ; groupes/recherche/avatars des
  membres avec liste toujours virtualisée ; survol du rail (140 / 240 ms).
- Parole : GPUI utilisait le signal SFU aussi pour soi. Le détecteur RMS
  commun à Tauri est extrait ; lecture du niveau du microphone existant
  toutes les 50 ms, notifications seulement aux transitions, coupure lors
  du mute. Le signal serveur reste utilisé pour les autres personnes.
- Sons : les dix ressources Sion sont préparées en PCM mono 48 kHz pour
  éviter un décodeur au clic. Raccordement en cours des confirmations et
  connexions/départs, avec réglages de silence indépendants de la board.
- Raccourcis : enregistrement des combinaisons et persistance, touches de
  la fenêtre et demandes correspondantes au portail global. Les essais
  doivent couvrir le maintien pour parler et son relâchement.

Cette seconde série est **en cours de compilation et non validée**.
Terminer les erreurs éventuelles, les contrôles de rendu/gestes, les tests
audio/commandes, puis reconstruire une seule release optimisée du lot.

### Contrôles du lot réglages, membres et commandes vocales

- Source de développement compilée ; **44 tests natifs réussis, deux
  ignorés** sur le dernier passage. Le contrôle Tauri `cargo check --lib`
  passe avec le détecteur RMS extrait. La variante GPUI sans voix ni
  inférence compile aussi (annotation explicite du sous-titre du profil).
- Éditeurs son/mème contrôlés par gestes sur profils fictifs : 560/420 px,
  pas d’envoi si inchangé, édition puis enregistrement. Un son à 35 %
  garde son gain après changement de nom. Aucun média Matrix réel modifié.
- Survol du rail : ouverture, passage de la souris dans la carte et
  fermeture vérifiés. Une fermeture prématurée venait des mouvements
  interceptés par la carte : elle maintient maintenant sa propre position
  de pointeur. L’anneau de parole se superpose sans déplacer l’avatar.
- Raccourcis : F8/F9 et combinaisons personnalisées exercés dans la fenêtre.
  Micro `Ctrl+Alt+M` et maintien `Ctrl+Alt+Espace` enregistrés/persistés ;
  relâcher Ctrl avant Espace coupe bien le micro de l’aperçu. Les conflits
  entre ces trois commandes et les commandes principales sont refusés.
  L’autorisation et les déclenchements du portail global restent à essayer.
- Liste fictive de 1 500 membres : **12 lignes construites initialement**,
  défilement, recherche du membre 1499 et redimensionnement réussis
  (248 ms observées dans ce contrôle de développement). Groupes et
  recherche conservent la virtualisation. Ce résultat ne mesure pas le
  chargement réseau du véritable espace Matrix Manjaro.
- Régressions chat : pièces jointes différées avant/après décodage,
  défilement et entrée vocale simulée sans superposition ; fichiers,
  blocs de code et emoji couleur ; ancre conservée lors de pagination et
  **zéro rendu principal pour 100 mises à jour d’un salon masqué**.
  Visionneuse portrait/paysage/petite image : centrage, zoom défilant,
  retour adapté et fenêtre étroite réussis. La marge des modales médias
  reste celle d’avant ; le test laisse GPUI traiter le déplacement de
  souris avant de cliquer pour éviter une cible de survol périmée.
- Dix sons Sion standards raccordés : micro/sourdine, connexion/départ,
  timeout, poke, expulsion de soi/d’un membre. Ressources PCM intégrées,
  règles de silence testées sans jouer de son pendant les contrôles.
  Les événements de modération reçus vérifient le salon, l’âge et les
  droits ; une réponse tardive ne doit pas quitter une nouvelle session.

Écoute réelle, délai perçu du cercle local/distant, portail global et
réception des mèmes entre participants restent à vérifier. Les sons
personnalisés, raccourcis par son/mème, sélecteurs emoji/catégorie des
éditeurs, contrôles audio avancés, imports de mèmes et autres formulaires
ne sont **pas** annoncés équivalents à Tauri. Voir `parite-gpui.md`.

Prochaine étape : terminer les gestes de disposition, figer ce lot sur
`feat/gpui-interface`, puis compilation optimisée, paquetage et contrôle
d’extraction/démarrage. L’instance utilisateur reste ouverte ; ne pas
annoncer le nouveau binaire release disponible avant ces étapes.

### Source figée pour le paquetage

- Lot enregistré en `28b68f5`. Les trois scénarios de gestes de disposition
  passent : repli, quatre bords, annulation, taille/persistance, ordre et
  fermeture isolée des modules, partage flottant et réintégration.
- Dernier passage Wayland silencieux : vidéo 3 518 ms, annulation à
  1 235 ms (signal à 1 200 ms), GIF transparent 1 205 ms, aucun repli X11.
- Les captures finales Général/Audio/Raccourcis sont disponibles sous
  `artifacts/settings-final`. La référence navigateur ne dispose pas de
  l’API audio Tauri : ses périphériques désactivés servent de repère de
  style, pas de validation fonctionnelle. L’onglet « Raccourcis » est
  maintenu sur une ligne ; la compilation optimisée a été reprise après
  ce dernier ajustement, dans notre seul scope de compilation.

La nouvelle archive reste à produire et à vérifier. Ne pas confondre ce
point de code avec une release déjà livrée ; le paquet précédent est
toujours celui du lot `c22985b` tant que la livraison ci-dessous n’est pas
consignée.

Pendant la compilation optimisée, les sept dispositions ont été recapturées
sur la source finale et comparées aux références : **tous les rectangles
contrôlés passent** (11 à 13 par vue, tolérances existantes 2/4 px).
La liste précise des menus encore partiels est ajoutée à `parite-gpui.md`.
En particulier, l’onglet Canal doit encore être séparé de la gestion du
salon : le conteneur est repris, son contenu n’est pas déclaré porté.

### Essai ciblé de ce lot après relance

1. Ouvrir les paramètres : panneau à droite, cinq onglets, cartes et
   interrupteurs Sion. Comparer surtout Général/Audio. Canal et Avancé
   restent partiels, comme détaillé dans `parite-gpui.md`.
2. Ouvrir l’édition d’un son puis d’un mème : petite modale centrée,
   valeurs existantes présentes. L’édition du nom d’un son doit conserver
   son volume ; annuler ne change pas le média.
3. Passer en rail avec Ctrl+B et survoler un salon occupé : les noms
   doivent apparaître, rester visibles en entrant dans la carte puis se
   fermer en quittant celle-ci. Ouvrir les membres et essayer la recherche.
4. En appel, parler puis couper le micro : son propre anneau doit réagir
   au niveau local ; les anneaux distants restent alimentés par LiveKit.
   Comparer le délai perçu avec le client Tauri, sans déduire la latence
   distante du seul test RMS local.
5. Essayer F8/F9 et les combinaisons enregistrées, puis le maintien pour
   parler. Vérifier les confirmations sonores et les deux réglages de
   silence. Le portail global demande l’autorisation du bureau lors de
   son activation ; contrôler ensuite une action hors de la fenêtre.
6. Déclencher/réceptionner un mème existant préparé par Tauri : il doit
   apparaître au-dessus d’une autre fenêtre, laisser passer les clics et
   disparaître en sourdine ou au départ du vocal. Les essais automatisés
   ne jouent pas la piste audio ; son/synchronisation restent à écouter.

Reprendre ensuite l’espace Matrix Manjaro : changement d’espace/salon,
liste des 1 512 membres et remontée d’historique. Les mesures des fixtures
ne suffisent pas à déclarer corrigé le délai réseau de ce compte réel.

Précision relevée pendant la préparation du paquetage : le vrai bouton Ajouter des boards
utilise `Action::BoardUpload` (sondage puis fichier brut). Les formulaires
`ImportSound/ImportMeme` qui appellent la découpe de `imports.rs` ne sont
construits que dans les aperçus de développement, d’où leur avertissement
en release. Les mentions antérieures 15 s / 32 Mio décrivent donc le
parcours préparé, pas une limite du bouton réel. Le prochain lot imports
doit d’abord raccorder ce parcours et ses validations ; `migration-gpui.md`
et `parite-gpui.md` ont été précisés pour ne pas déclarer ce travail terminé.

## Livraison du lot réglages/commandes et nouvelles captures utilisateur

- Construction optimisée de la source `0bbc909` terminée en **34 min 27 s**.
  Documentation d’audit enregistrée ensuite en `9997112`. Aucun code de ce
  binaire n’a changé pendant la construction finale.
- Paquet `dist/gpui/sion-gpui-linux-x86_64.tar.gz` recréé et contrôlé après
  extraction : bibliothèques ASR résolues localement, aucune dépendance
  WebKit/WRY/Tauri, connexion avec profil vide ouverte puis fermée.
- SHA-256 : `5afa471684fb51895540944aa2081f792bc1fbec524a9590e07ff7196d397b4a`.
  Archive 84 872 006 octets, binaire dépouillé 172 892 752 octets,
  installation 205 528 732 octets. Cette archive remplace celle de `c22985b`.
- L’utilisateur a testé puis fourni **16 captures comparatives annotées**
  dans `/home/flamme/Téléchargements/diffsiontaurivssiongpui/`.
  Chaque image a été inspectée ; l’audit complet est enregistré dans
  `docs/audit-captures-gpui-2026-11-07.md`. Aucune correction issue de ce
  nouvel audit n’est encore déclarée réalisée.
- Écarts à traiter en premier : membres invisibles dans les bandes basses,
  menu de message affiché à la place du menu d’un participant dans le
  survol vocal ; puis petits sélecteurs emoji couleur, menus/éditeurs.
  Les médias, mosaïques, aperçus de liens, accusés, épinglés, salons,
  sondages, transcription, Markdown et légende des mèmes sont détaillés
  capture par capture. Vérifier aussi thème/fonds/favoris/volumes à états
  équivalents, sans confondre des préférences distinctes avec un défaut
  démontré du moteur de rendu.

## Reprise après « Go » — bandeaux, participants et langues

L’utilisateur ajoute explicitement le bouton Paramètres sous Sourdine,
ainsi que le choix de langue **comme Tauri** (réponse confirmée : Système,
Français, English). Ces demandes s’ajoutent aux 16 captures ; elles ne
remplacent pas le reste de l’audit.

- Cause du bouton Paramètres trouvée : `render_account_card` le retirait
  dès qu’un appel était connecté. La condition est supprimée ; la
  commande est conservée après Sourdine et avant Raccrocher.
- Bandeau Membres : recherche déplacée dans l’en-tête horizontal,
  présentation compacte sous 160 px, cartes de 124×34 px et avatars 24 px,
  groupes séparés. Les bandes basses utilisent une liste horizontale
  virtualisée, les autres colonnes gardent une liste verticale virtualisée.
- En cours : compilation puis reproduction à 100/160/280 px et avec
  1 500 membres ; empêcher le menu de message derrière la carte vocale
  et ouvrir un vrai menu de participant.
- Langues à raccorder : catalogues FR/EN existants dans `public/locales`,
  choix explicite prioritaire sur la langue du système, français en repli,
  persistance et mise à jour des contrôles natifs. Les textes du chat et
  les noms fournis par les utilisateurs doivent rester leurs données.

Ces changements de source ne sont pas encore validés ni livrés dans une
nouvelle release. Le paquet actuellement vérifié reste le lot `0bbc909`.

Premier contrôle : compilation de développement réussie. Trois scénarios
`check-gpui-members.py` passent (haut/bas à 100 px, puis 1 500 membres avec
recherche du dernier). Recherche dans l’en-tête, cartes de 34 px visibles,
Paramètres présent dans le rail déjà connecté et ouverture du panneau
vérifiés. Capture inspectée ; aucun compte Matrix réel utilisé. Le menu
participant et les langues restent à implémenter dans cette reprise.

### Menu des participants et début de l’internationalisation

- Menu de participant dédié ajouté au survol vocal et à la liste des
  membres. La capture du clic droit empêche le menu du message caché de
  s’ouvrir. Les essais vérifient l’identité et le salon de l’action.
- Volume local 0–200 % et coupure séparée persistants, appliqués aux pistes
  microphone reçues de tous les appareils du compte. Remise à 100 % par
  double-clic sur le curseur ; aucune modification du volume de la personne
  chez les autres participants. Essai sonore réel encore nécessaire.
- MP, poke en privé, salons communs, ignorer, rôle et modération raccordés.
  Exclusion vocale distincte de l’exclusion Matrix ; profil/version/droits
  chargés à l’ouverture. La commande de compte conserve le contexte de
  l’espace prévu par son formulaire. La vue de latence et certains détails
  du menu Tauri restent à terminer ; ne pas déclarer 184133 entièrement porté.
- Deux scénarios de menu passent, avec et sans droits : bonne cible,
  absence de menu caché, coupure/remise à zéro, fermeture et F8/F9.
  **45 tests natifs réussis, deux ignorés** avant ajout des langues.
- Base de langue ajoutée : catalogues Tauri FR/EN intégrés au binaire et
  petits compléments natifs, choix Système/Français/English, priorité du
  choix explicite et repli français. Le sélecteur enregistre ses trois
  choix dans le profil fictif. 32 clés référencées contrôlées dans les
  deux catalogues. Les libellés de l’ancienne UI ne sont pas tous encore
  raccordés ; l’interface entière n’est donc pas déclarée traduite.
- Des essais graphiques ont été relancés après des échecs intermittents de
  survol/choix de langue ; les passages ciblés suivants réussissent. Garder
  une seule fenêtre de contrôle active et vérifier le focus dans le harnais
  pour distinguer une perte de focus d’un défaut de l’application.

À terminer avant livraison : traduction des vues, contrôles finaux et
regressions pertinentes, enregistrement du lot, release optimisée et
paquetage. Les autres captures de l’audit restent ouvertes.

### Choix de langue — raccordement des vues natives

Le choix confirmé reste **Système / Français / English**. Les catalogues
de Tauri sont embarqués tels quels ; les textes propres au client natif
ont un complément FR/EN dans `sion-gpui/assets/locales/`. Aucun appel réseau
n’est nécessaire pour traduire. Les conversations, noms de salons, noms de
membres et catégories existantes restent des données utilisateur.

- Réglages, navigation, connexion, formulaires de gestion et de modération,
  boards, épinglés, transcription et menus participant raccordés.
- Textes variables passés avec des arguments nommés, sans réinterpréter
  les accolades contenues dans les données utilisateur. Compteurs et
  formats de date/unités adaptés à la langue. Les erreurs locales et les
  dialogues de fichier sont raccordés ; les diagnostics provenant de
  Matrix, WebRTC ou des outils externes restent ceux de ces moteurs.
- Langue explicite persistée, priorité au choix utilisateur, sinon langue
  système via `sys-locale` (déjà présente dans les dépendances transitives).
  Valeur non prise en charge : repli français. Les composants GPUI reçoivent
  aussi la langue. Changement immédiat des textes et des espaces réservés.
- **597 clés référencées** contrôlées dans les deux langues à ce stade.
  Premier contrôle graphique réussi des choix anglais/français/système ;
  capture anglaise inspectée : réglages et navigation traduits, messages
  et noms fictifs conservés.
- En cours : compilation après extension aux services, tests unitaires de
  persistance/pluriels et dernières régressions membres/menus. Les essais
  graphiques utilisent uniquement des profils fictifs isolés.

Ce lot reste en source sur `feat/gpui-interface`, sans nouvelle release
optimisée à ce stade. Les autres écarts des 16 captures restent ouverts.

### Vérifications du lot langues/participants

1. Compilation de développement réussie après raccordement des vues et
   des erreurs locales. 600 clés référencées présentes en français et en
   anglais, sans différence de variables entre les traductions.
2. **49 tests natifs réussis, 0 échec, 2 ignorés.** Ajouts : priorité du
   choix de langue/repli système, interpolation sans altération des noms,
   pluriels français/anglais et enregistrement/rechargement des trois
   choix dans un profil temporaire. Le test du volume individuel couvre
   aussi la coupure séparée et les identités de plusieurs appareils.
3. Scénarios graphiques passés successivement : langue anglais/français/
   système ; éditeurs son/mème ; survol vocal et menu avec/sans droits ;
   capture de raccourcis et relâchement ; bandeaux Membres haut/bas/1 500.
   Les derniers essais incluent bien le double-clic de remise à 100 %.
4. Trois vues supplémentaires ouvertes avec langue système anglaise :
   audio, éditeur de son, bandeau Membres. Réglages audio anglais inspectés
   visuellement : texte lisible dans le panneau de 280 px. Les noms et
   messages fictifs français sont conservés, comme les données réelles.
5. Compilation finale du binaire réussie ; contrôle `cargo check --locked
   --offline --jobs 1 --no-default-features` réussi également. Les deux
   compilations ont gardé la limite d’un cœur et la priorité réduite.

Aucune session Matrix réelle, aucun message envoyé ni appareil de la
session utilisateur manipulé par ces contrôles. Le nouveau code ne
remplace pas automatiquement l’instance déjà ouverte. Pour le reprendre
en release, le lanceur existant recompile puis ouvre le client :
`bash build-scripts/run-gpui.sh --release`. Le paquet distribué précédent
reste celui de `0bbc909` ; pas de nouvelle archive annoncée ici.

Prochaine reprise de la parité : sélecteurs emoji couleur compacts ancrés,
labels/choix de catégorie/Test des éditeurs, puis médias/mosaïques/aperçus,
menus de messages et les autres points de l’audit. Le menu participant
n’est pas encore déclaré identique à Tauri (latence/détails visuels).

## Lot suivant — sélecteurs emoji/GIF et éditeurs de boards

L’utilisateur a lancé sa release du lot `08704ae` et demande de poursuivre.
Compilation constatée active ; aucune seconde compilation lancée pendant
ce travail. Les modifications de cette section appartiennent au lot
suivant et ne sont pas annoncées présentes dans sa release en cours.

- Remplacement de la grande modale Emoji par un état de sélecteur séparé
  de la fenêtre principale : saisie, réaction ou champ d’éditeur. Fermeture
  au clic extérieur et à Échap, sans perdre les champs du formulaire parent.
- Dimensions reprises de Tauri : saisie 352×400, réaction 320×360, champ
  de board 320×300. Position ancrée au déclencheur et bornée à la fenêtre.
- Glyphes couleur issus de la police embarquée ; grille par rangées
  virtualisées, sans limite arbitraire aux 300 premiers résultats. Recherche
  par shortcode et caractère Unicode, catégories, huit favoris d’usage
  avec fréquence/ordre récent persistants.
- Onglet GIF réservé à la saisie, activation explicite comme Tauri. Même
  service de recherche et même clé publique de quota que le client Tauri,
  chargée à la compilation sans exécuter le fichier d’environnement.
  Requêtes différées/annulables ; réponse tardive ignorée quand le sélecteur
  est remplacé. Résultats bornés, erreurs sans URL contenant la clé.
- Éditeurs : libellés Nom/Emoji, sélecteur couleur et effacement, choix
  d’une catégorie existante en conservant le texte libre, volume et bouton
  Tester pour le son. Préécoute locale via le mélangeur de rendu ; aucun
  événement de lancement dans le salon vocal.

En cours : raccordement final, compilation et contrôles de gestes après
la fin du build utilisateur. Les nouveaux parcours GIF/réaction/Test sont
prévus en simulation dans les profils fictifs : pas de message ni de son
à envoyer aux autres membres pendant ces vérifications. Ne pas considérer
ce lot comme validé à ce stade.

### Reprise du 8 novembre — priorité Paramètres

L’utilisateur confirme que les options et le style des Paramètres restent
très différents de Tauri. La priorité est maintenant la correspondance
réelle des cinq onglets, en conservant le reste de l’audit comme travail
à faire. Aucun agent supplémentaire lancé.

Écart confirmé dans le code : l’onglet Salon de GPUI ouvre la gestion des
droits/salons (`Page::Room`), alors que Tauri y place Texte (notifications,
aperçus, GIF), Vocal (modèle de transcription, sons d’entrée/sortie) et les
sons d’événements/actions. Général GPUI contient des contrôles de
disposition et de partage qui ne sont pas dans Général de Tauri.

Plan de correction en cours :
- Général : thèmes et accents avec les bons contrôles, fonds, profil,
  langue, salon par défaut et connexion vocale automatique optionnelle.
- Audio : périphériques, seuil/indicateur, test haut-parleur, RNNoise et
  mélange, écho/gain, qualité, alerte micro coupé, arrivée micro coupé et
  partage du son. Relier les réglages au moteur, sans interrupteur factice.
- Salon : remettre les sections et les sons au bon endroit, dont les
  personnalisations et les préécoutes. Garder la gestion d’un salon sur
  son parcours distinct depuis l’en-tête du chat.
- Raccourcis : présentation des deux commandes micro/sourdine de Tauri ;
  garder les autres commandes natives accessibles à un endroit explicite.
- Avancé : reprendre les outils et modèles déjà raccordés, puis traiter
  les écarts de mise à jour/diagnostic/profil restants sans annoncer une
  compatibilité non vérifiée.

Le lot emoji/éditeurs précédent compile. **54 tests natifs réussissent,
2 ignorés.** Un double style de survol qui faisait paniquer le sélecteur
a été corrigé ; les contrôles graphiques sont encore en cours (attendre
la mise en page, puis vérifier les gestes). Le script de build a retrouvé
intégralement son corps d’origine pour les bibliothèques ASR, avec le
chargement de la clé publique GIF ajouté séparément. Rien de ce lot n’a
encore été annoncé livré dans une nouvelle release.

### Point vérifié du 8 novembre — Paramètres et sélecteurs

Sur `feat/gpui-interface`, sans changement de `main` ni remplacement de
l’instance release déjà ouverte. Les modifications utilisateur Tauri/Android
et la préparation 2.0.3 restent séparées.

1. **Organisation et style** : Général reprend Apparence, Fonds, Profil,
   Langue et Salon par défaut. Thèmes importés conservés et sélectionnables,
   accents avec roue couleur, fonds compacts. La disposition a sa page
   accessible depuis le compte. Panneau 280 px, onglets 48 px, cartes à
   arrondi 16 px/padding 16 px, interrupteurs 44×24, listes 36 px. Correction
   de boutons de thème qui débordaient et d’icônes de fond absentes.
2. **Audio** : choix des périphériques, seuil/indicateur, test haut-parleur,
   mélange RNNoise, écho/gain, presets 24/48/128 kbit/s, alerte micro coupé,
   arrivée micro coupé et partage du son. Qualité changée par republication
   du micro ; tentative de restauration si elle échoue. Capture de niveau
   limitée à l’ouverture d’Audio, avec propriétaire libéré à la fermeture ;
   son arrêt ne doit pas être perdu pendant un changement de génération
   d’appel. Les essais de GUI utilisent une simulation, sans ouvrir le micro.
3. **Canal** : Texte/Vocal/Événements/Actions remplacent l’administration du
   salon dans cet onglet. Notifications, aperçus, GIF, modèles/langue de
   transcription (quatre presets, langues Whisper et téléchargements ASR/résumé
   dans la carte), deux préférences de sons et dix sons individuels. Sources
   fichier et URL audio directe, conversion bornée à 5 s/mono 48 kHz, test
   local et remise à zéro. Le formulaire URL rend bien la page parent.
4. **Raccourcis / Avancé** : carte micro/sourdine compacte. Les commandes
   maintien/globales restent dans Disposition. Cartes pour les chemins
   FFmpeg et yt-dlp (les commandes natives les utilisent), moteurs/modèles
   et diagnostic exportable sans messages ni identifiants Matrix. Détection
   des binaires bornée à 3 s, indépendante du créneau d’import média.
5. **Emoji/éditeurs** : les cinq scénarios de gestes passent : saisie avec
   insertion au curseur et récents ; réaction ciblée sans traverser le menu ;
   petite fenêtre ; édition son ; édition mème. Recherche complète, cache
   couleur borné, catégories existantes, champs parents conservés, préécoute
   locale et activation explicite des GIF. Envois/réactions/sons simulés.
6. **Aperçus de liens** : carte compacte avec titre/description/site et
   miniature Matrix. Requête déclenchée par une ligne affichée, trois fetches
   simultanés au maximum, cache limité à 200 et mesure de ligne invalidée
   à réception. L’interrupteur Canal retire réellement les cartes. Le fetch
   passe par le homeserver Matrix ; son support reste à confirmer sur Sion.
7. **Vérifications** : 58 tests natifs réussis, 0 échec, 2 ignorés. Contrôle
   des 701 clés françaises/anglaises réussi. Parcours graphique des cinq
   onglets réussi : thèmes, défaut vocal, seuil/qualité, préférences audio,
   notifications, GIF, son ciblé, source URL/retour parent, capture de touche,
   outils et diagnostic. Langue anglais/français/système vérifiée après
   déplacement dans Général. Compilations debug et sans moteurs optionnels
   vérifiées ; captures dans `sion-gpui/artifacts/settings-nov8`, `emoji` et
   `languages`. Aucune session Matrix réelle ou appareil utilisateur utilisé
   par ces gestes. L’appel avec Picsou reste à tester par l’utilisateur.

**Ce lot ne termine pas la parité.** Points Paramètres encore ouverts :
éditeur complet de découpe/gain des sons, URL YouTube/yt-dlp pour les sons,
compatibilité de l’archive profil Tauri (le profil natif actuel est un JSON),
téléchargement ASR automatique au premier usage (bouton explicite présent),
mises à jour, diagnostic verbeux/journaux/crashs, installation/mise à jour
et versions distantes des outils, purge des caches et détails du compte.
Le contenu des quatre premiers onglets est nettement repris ; Avancé reste
partiel. Voir le tableau actualisé dans `docs/parite-gpui.md`.

**Suite de la migration** : raccorder le vrai parcours d’ajout/préparation
média (mèmes 10 s / 3 Mio), puis albums/mosaïques et lecteurs intégrés,
menus de messages/sondages/épinglés, vues de transcription et derniers détails
des participants. Garder les 16 captures de l’audit comme références. Aucun
de ces points n’est déclaré terminé par la réussite des fixtures de ce lot.

La release ouverte reste l’ancienne : aucun redémarrage ni paquet remplacé.
Pour construire ce nouveau code et le tester en release :
`bash build-scripts/run-gpui.sh --release`.

Dernier complément du lot : le sélecteur de couleur est ouvert par un vrai
clic et Échap ferme uniquement sa palette. Les quatre modèles de Tauri
(Whisper base/small/medium, Parakeet v3) sont proposés même non téléchargés,
avec leur indication de taille, téléchargement/suppression et les actifs
de résumé. La langue parlée est nommée et réservée aux modèles Whisper.
Les profils natifs existants qui contiennent un chemin de modèle connu
retrouvent le bon preset ; un résultat de téléchargement tardif ne remplace
pas le choix d’un autre modèle.

Régressions de gestes passées après ces changements : les cinq onglets,
la palette, les quatre presets/langues Whisper, les trois choix de langue,
les deux éditeurs, le rail vocal, le menu participant administrateur, la
capture de raccourcis et le maintien depuis Compte → Disposition. Les sons,
imports, téléchargements et exports restent simulés dans ces fixtures.

## Lot en cours — retours des captures du 8 novembre, après `8489c06`

Demandes à garder ensemble :
1. Cadres adaptables des réglages/fonds, boutons Télécharger comprimés et
   onglet Raccourcis dont le fond ne contient pas le libellé.
2. Retirer les options du compte d’Avancé ; reprendre le panneau utilisateur
   de `src/components/sidebar/AccountPopover.tsx` (nom/avatar, bannière,
   sécurité, appareils et ignorés, suppression du compte).
3. Reconnaître les modèles et moteurs déjà téléchargés par Tauri. Confirmé
   dans `~/.local/share/com.sion.client/models` : Parakeet et Qwen3.5. GPUI
   n’examinait que son propre dossier. Rechercher les anciens actifs en
   lecture, sans les déplacer ni partager les identifiants de connexion.
4. Laisser jouer le fond vidéo visible quand la fenêtre perd le focus.
5. F8/F9 globaux : corriger le défaut désactivé et la réutilisation d’IDs
   figés du portail après changement de combinaison ; vérifier les réponses
   du bureau et préserver le relâchement du maintien.
6. Indicateur vocal du clip `Enregistrement d'écran_20261108_113335.mp4` :
   quatre barres animées comme le CSS Tauri (850 ms, décalages de 200 ms),
   boîte fixe 16×16, aucune translation du nom/avatar.
7. Classique/réduit : badge AFK/casque en rouge, masquer le micro redondant,
   trier les canaux exactement de la même façon dans les deux modes et
   conserver leur icône ; les avatars vocaux vont en dessous dans le rail.

État source en cours : corrections de géométrie, panneau Compte ancré,
recherche des actifs existants, migration des raccourcis et animation vocale
écrites. `cargo check`, compilation debug et 60 tests natifs passent (0 échec,
2 ignorés). Les régressions visuelles restent en cours. Ne pas annoncer ce
lot livré à ce stade.

Point d’étape demandé ensuite : contrôle des cinq onglets sur affichage
isolé parvenu jusqu’à l’export diagnostic simulé ; la fermeture du processus
de test sans gestionnaire de fenêtres reste à revérifier après adaptation
du harnais. Le parcours Compte → Disposition tient maintenant compte du
défilement du nouveau panneau. Le survol vocal reprend aussi le badge AFK
et le casque rouges, en supprimant le micro redondant et le cercle de parole
des personnes en sourdine. Ces derniers changements de survol restent à
recompiler/vérifier. Syntaxe Python des deux harnais vérifiée.

Avant livraison : terminer les contrôles graphiques (géométrie, compte,
classique/réduit, animation sans déplacement, vidéo sans focus), vérifier la
réutilisation des actifs IA et les fonctions partagées avec Tauri ; confirmer
F8/F9 sur le vrai bureau avec l’utilisateur. Aucune nouvelle release produite.

### Reprise autonome : validations des retours

- Compilation debug réussie, 61 tests GPUI passent (2 ignorés), 22 tests
  `sion-inference` passent (1 ignoré). Le test du crate partagé emploie son
  propre manifeste et son verrou de dépendances ; il n'est pas membre du
  workspace GPUI. 716 clés FR/EN contrôlées.
- `check-gpui-feedback.py` vérifie par gestes et captures : Compte ancré,
  nom/bannière en simulation, ratio 3:1, appareils et retours Échap,
  ouverture puis annulation du formulaire de suppression ; ordre identique
  des salons entre classique/réduit, icône au-dessus des avatars.
- Animation vocale : plusieurs rendus différents, boîte fixe 16×16,
  rectangles des membres identiques sur les six captures. Fond animé :
  plusieurs nouvelles images après passage du focus à une autre fenêtre,
  la fenêtre Sion restant visible. Ces contrôles passent sur affichage isolé.
- Le survol vocal partage les badges et couleurs du rail ; le micro est
  masqué en sourdine, AFK/casque sont rouges et l'anneau de parole est retiré.
- Le cadre du compte reste fixe pendant que son contenu défile. Le harnais
  attend les positions après une modification de nom avant le clic suivant.
- Nouveaux contrôles exécutables via `run-gpui-headless.py` avec Xvfb et un
  ICD Vulkan logiciel. Aucun affichage ni focus du bureau n'est utilisé.
  Les copies temporaires des outils sont sous `/tmp/sion-gpui-headless` ;
  aucune installation système effectuée.

Géométrie des cinq onglets et parcours Compte → Disposition/raccourcis
vérifiés, compilation sans fonctionnalités optionnelles réussie. Le maintien
se ferme désormais dès le relâchement d'un modificateur requis ; tests de
Ctrl+Alt+Espace réussis dans les deux ordres (Ctrl d'abord / Espace d'abord).
Le test sur affichage privé utilise XTest pour mettre à jour l'état XKB,
puis contrôle les états simulés du micro. Aucune capture audio réelle.
F8/F9 globaux et l'appel réel restent à confirmer sur le bureau utilisateur ;
les fixtures n'enregistrent pas les touches globales et n'utilisent ni compte
Matrix ni microphone réel.

Captures et mesures : `sion-gpui/artifacts/feedback-nov8`,
`sion-gpui/artifacts/settings-nov8` et `sion-gpui/artifacts/controls`.
Ces profils fictifs valident les régressions ciblées, pas l'égalité pixel
par pixel ni la totalité du parcours Tauri. Le compte reste notamment à
compléter pour le recadrage d'avatar et les formulaires intégrés au panneau.
La compilation release de ce lot a ensuite réussi sous les limites du mode
jeu ; son contrôle avec profil vide passe également (détail plus bas).

Prochain chantier prioritaire : imports réels des boards. Le bouton Ajouter
utilise encore `BoardUpload` brut ; le découpeur natif de développement n'est
pas raccordé à ce bouton. Reprendre les règles du préparateur Tauri dans
`src-tauri/src/meme_pop.rs` : 10 s, 3 Mio, conservation des GIF/transparence,
H.264 compact avec solutions de repli et aperçu WebP animé/JPEG. Ne pas
annoncer ce parcours terminé tant que le bouton réel, la préécoute et
l'envoi du fichier préparé ne sont pas raccordés.

Point de sauvegarde : `e990ab0` contient le lot vérifié ci-dessus. Sa release
a été compilée avec les limites du mode jeu, puis testée sur affichage isolé.
Le bureau et la session Tauri de l'utilisateur restent ouverts ; aucun
lancement automatique du nouveau client sur son profil n'a été effectué.

Repères précis du prochain lot imports, relevés pendant cette compilation :
1. `ui/boards.rs` ouvre encore `UploadSound`/`UploadMeme` et
   `ui/dialogs.rs::submit` appelle `Action::BoardUpload`. Raccorder à la
   préparation avant envoi ; conserver la bibliothèque cible dès l'ouverture
   du formulaire, sans la recalculer après un choix de fichier asynchrone.
2. Les étapes `choose`/`inspect-url`/préparation et `PublishImport` existent
   déjà dans `imports.rs`. Les formulaires `ImportSound`/`ImportMeme` sont
   aujourd'hui des aperçus de développement. Leur interface de découpe reste
   générique : reprendre le choix fichier/lien, région et préécoute de Tauri.
3. Garder les règles son : 20 s / 1 Mio (`soundboardService.ts`). Remplacer
   pour les mèmes les anciennes limites 15 s / 32 Mio par 10 s / 3 Mio à
   chaque étape, y compris juste avant la publication.
4. Extraire/réutiliser la préparation de `meme_pop.rs` plutôt que multiplier
   les encodeurs divergents : GIF transparent si possible ; MP4 compact,
   plusieurs passes/codecs si besoin ; aperçu WebP animé ou JPEG. Conserver
   les délais, annulation et sorties bornées de `MediaJob` côté GPUI.
5. `MemeImportModal` garde le fichier préparé pour une même source/région :
   Tester puis Envoyer ne réencodent pas deux fois. Garder cet invariant,
   l'emoji, la catégorie, le gain et les dimensions/durée réelles ; envoyer
   aussi la vignette Matrix. Nettoyer les fichiers temporaires à l'annulation
   et ignorer les résultats tardifs d'une source remplacée.
6. Vérifier avec fichiers générés localement (vidéo >10 s, GIF transparent,
   audio >20 s), gestes du vrai bouton Ajouter et publication simulée. Aucun
   envoi à la bibliothèque réelle ou démarrage du microphone pour ces tests.

### Livraison de la release de test `e990ab0`

`bash build-scripts/run-gpui.sh --release --build-only` a terminé avec succès
en **38 min 53 s**, avec CPUQuota 100 %, nice 15, MemoryHigh 6 Gio,
MemoryMax 12 Gio et poids d'E/S 10. La longue phase finale était le Thin LTO ;
les threads du compilateur passaient bien d'une unité de code à la suivante.

Binaire : `sion-gpui/target-release/release/sion-gpui`. Le contrôle de ses
bibliothèques ne trouve ni dépendance manquante ni WebKit/JavaScriptCore/Wry.
Le scénario `--release-login` a ouvert puis fermé la fenêtre sans erreur,
avec profil temporaire vide et raccourcis globaux désactivés pour ce profil.
Le bureau de jeu, le compte Matrix et les périphériques audio réels ne sont
pas utilisés par ce contrôle. Résultat :
`sion-gpui/artifacts/feedback-release-nov8/login.png` et `login.memory.json`.
Les mesures de ce profil vide de test ne remplacent pas celles d'une session
réelle ; aucune nouvelle comparaison mémoire avec Tauri n'est annoncée.

Pour essayer cette release dans son profil GPUI habituel, l'utilisateur
peut lancer `bash build-scripts/run-gpui.sh --release`. La construction est
déjà effectuée pour `e990ab0`. Confirmer ensuite les raccourcis globaux dans
KDE et le vocal réel ; le lot ne termine pas la parité ni les imports.

### Lot imports réels des boards — code `eff3842`, release vérifiée

- Bouton Ajouter raccordé à `ImportSound`/`ImportMeme` ; `BoardUpload` brut
  retiré du backend et des formulaires. La bibliothèque cible vient du
  formulaire ouvert et ne suit pas les changements ultérieurs d'espace.
- Préparateur extrait dans `crates/sion-inference/src/meme_prepare.rs` et
  appelé par Tauri/GPUI : 10 s / 3 Mio / côté maximal 480 px, GIF transparent,
  passes H.264 et codecs de repli, aperçu depuis le clip préparé. Processus
  bornés et annulables, fichiers privés, nettoyage des essais ratés.
- Nouvelle modale GPUI au style Sion, fichier/URL, début/fin, nom, catégorie,
  emoji, gain audio, préparation, Test puis Envoi du même fichier préparé.
  Les champs descriptifs sont relus à l'envoi. Une sortie tardive d'une
  préparation abandonnée est nettoyée ; l'annulation enlève aussi les aperçus.
- `cargo check` natif et sans fonctionnalités optionnelles réussis ;
  **61 tests GPUI passent, 2 ignorés**. **27 tests du moteur partagé passent,
  1 ignoré**, dont GIF transparent, vidéo 60 images/s sans perte de la
  dernière image, bornes 10 s / 3 Mio / 480 px et nettoyage sur échec/annulation.
  Conversion WAV → Opus réellement exécutée et source/permissions préservées.
- `cargo check --lib` Tauri réussi. La compilation du binaire complet de
  tests Tauri a été interrompue pour éviter de reconstruire tout son moteur
  IA pendant la partie ; elle n'est pas annoncée comme réussie. Le moteur
  extrait est couvert directement par les tests du crate partagé.
- Les deux parcours du vrai bouton Ajouter passent sur affichage privé :
  fichier et analyse URL simulés, changement de source, limites/source,
  nom conservé, catégorie présélectionnée, image locale centrée sans débordement,
  emoji couleur, gain, Tester sans réencodage, Envoi par bouton/Entrée relisant
  les champs et gardant la cible initiale, nettoyage du clip et de la vignette.
  Captures : `sion-gpui/artifacts/imports-nov8`. Aucun envoi Matrix ni son réel.
- 716 clés référencées vérifiées dans les catalogues FR/EN. Ancien formulaire
  d'import générique et son téléchargement brut retirés. Le contrôle Paramètres
  exige maintenant le lanceur d'affichage isolé pour éviter un lancement direct.
- Ce lot ne reproduit pas encore le découpeur visuel à poignées de Tauri :
  les bornes sont saisissables et la préécoute utilise le lecteur natif.
  Reprendre aussi les minima de sélection de ses trimmers (500 ms pour un
  mème, 300 ms pour un son, bornés à la durée source) : le préparateur commun
  garde actuellement le plancher de 300 ms de Tauri, donc une saisie de
  mème plus courte est allongée et la durée réelle est indiquée dans l'aperçu.
  Les téléchargements réseau réels et l'envoi à une bibliothèque Matrix restent
  à essayer. Ne pas annoncer une parité complète.

Livraison : `bash build-scripts/run-gpui.sh --release --build-only` terminé
en **39 min 20 s**, un cœur / nice 15 / mémoire 6–12 Gio / poids d'E/S 10.
L'empaquetage réutilise le build terminé (1,37 s pour le contrôle Cargo).
`check-gpui-package.py`, via l'affichage isolé, vérifie l'empreinte, les
bibliothèques depuis le paquet et l'absence de WebKit/JavaScriptCore/Tauri/WRY,
puis ouvre/ferme la connexion avec un profil temporaire vide.

Archive : `dist/gpui/sion-gpui-linux-x86_64.tar.gz`, **81,4 Mio compressés /
197,3 Mio extraits**, modèles et FFmpeg exclus. Empreinte :
`6af9a386a50aa618c3fcf9e66749b01ffacaf74de51f12dacd3b8301394e670a`.
Rapport/capture : `sion-gpui/artifacts/release`. Copie conservée par commit
dans `sion-gpui/artifacts/releases/eff3842`, empreinte recopiée et vérifiée.
Ces tailles de fichiers et le profil vide ne sont pas une mesure de RAM
d'une session connectée. Aucun nouvel essai vocal ou F8/F9 réels annoncé.

### Préparation du prochain lot Avancé — inventaire seulement

Pendant la compilation de la release des imports, les sources Tauri ont été
relues. Cet inventaire ne représente pas des fonctions GPUI implémentées :

1. Reprendre l'ordre et les cartes de `SettingsPanel.tsx` : mise à jour avec
   logo Sion, diagnostic, FFmpeg, TTS, yt-dlp, résumé et purge finale.
   Le panneau GPUI met actuellement les outils en premier et n'a qu'un
   export JSON de diagnostic.
2. Diagnostic : `DiagnosticSettings.tsx` / `diagnostic.rs` ont mode détaillé
   temporaire (une heure), statut de capture propre à la plateforme,
   journaux/crashs et export avec choix d'inclure les rapports. Le filtre
   actuel vise `app_lib`/`sion_matrix` ; l'extraction devra aussi viser
   `sion_gpui`, sans dépendre d'un `AppHandle` ou d'une webview.
3. Outils : reprendre version locale/distante et installation/réinstallation
   yt-dlp/llama avec progression et erreurs. Les chemins GPUI choisis et la
   détection bornée existent ; ne pas confondre cela avec un installeur.
4. Purge : ne retirer que les caches régénérables du profil GPUI ; arrêter
   lecteurs et tâches concernés puis libérer les images GPU. Préserver
   session, chiffrement, préférences, modèles, fonds et sons personnalisés.
   Essayer le nettoyage sur un dossier temporaire avant les gestes de modale.
5. Mise à jour : le backend `mises_a_jour.rs` utilise le plugin Tauri et son
   paquet signé (AppImage sous Linux). Le paquet GPUI est une archive native
   distincte ; définir sa version et son canal/artefact avant de raccorder
   une installation. Une vérification ne doit pas annoncer « à jour » en
   l'absence d'un canal GPUI publié, ni proposer le paquet Tauri.
6. Rejouer les gestes de chaque carte, états occupés/erreurs et défilement
   étroit sur affichage isolé ; distinguer les téléchargements simulés des
   installations effectivement essayées. Comparer ensuite à Tauri.

Ressources : l’utilisateur a demandé de revenir en mode jeu. Aucun build
était actif lors de la vérification ; les compilations suivantes gardent
**un cœur / priorité basse / seuil mémoire 6 Gio, plafond 12 Gio**. Ne pas
relancer de build parallèle ni reprendre les limites temporaires 800 % /
12–20 Gio utilisées pour son build précédent.

Vérification après la nouvelle demande de jouer : aucun Cargo/rustc, test
GPUI ou serveur Xvfb de nos essais encore actif, aucun scope de build/test
restant. Le lanceur conserve un seul job, `nice 15`, CPU à 100 % d’un cœur,
`MemoryHigh=6G`, `MemoryMax=12G`, et un poids d’E/S bas. Pendant la partie,
privilégier les retouches de code et reporter les compilations release et
les parcours graphiques longs. Les prochains essais graphiques restent sur
l’affichage isolé ; ne pas prendre le focus ni déplacer la souris du bureau.

### Sauvegarde avant redémarrage — lot Avancé, 8 novembre

Arrêt à la demande de l'utilisateur qui souhaite redémarrer. Travail en
source sur `feat/gpui-interface` ; aucune nouvelle release de ce lot.

- Cartes Avancé : mise à jour/logo Sion, diagnostic, FFmpeg, TTS, yt-dlp,
  résumé, purge. Le canal GPUI non publié est indiqué sans proposer un
  installateur Tauri. Les états de progression/erreur/succès sont dans la
  carte concernée ; fusion des réponses locales pour garder les autres cartes.
- Nouveau `diagnostic.rs` : journaux privés tournants (3 × 2 Mio), détails
  des modules Sion activables pour une heure et mémorisés, hook de panique,
  export ZIP atomique avec choix des rapports. Exclusion des données de
  session, modèles et préférences ; liens symboliques exclus du relevé.
  `diagnostic_linux.rs` partagé identifie le processus avec le nom du paquet
  (`sion-gpui` / `sion-client`) et garde les sous-processus bornés. La
  configuration Windows WER n'est pas portée dans ce lot.
- Outils : détection locale et consultation explicite des versions distantes
  yt-dlp/llama ; installeur yt-dlp dans `bin` du profil GPUI, téléchargement
  temporaire borné, vérification de démarrage avant remplacement. Un chemin
  utilisateur reste prioritaire. Ce téléchargement réel n'a pas été essayé.
- Purge : confirmation/annulation dans la carte, suppression limitée à
  `cache/media`, sérialisation avec les téléchargements de lecture, libération
  des images. `cache/imports`, Matrix/chiffrement, préférences, modèles, fonds
  et sons personnalisés conservés. Tests temporaires de conservation et de
  refus d'un dossier de cache redirigé réussis.
- Contrôles : build natif de développement réussi (dernier : 20,34 s),
  **65 tests GPUI réussis, 2 ignorés**, dont rotation/export des journaux et
  expiration du diagnostic. **745 clés FR/EN** et syntaxe Python vérifiées.
  Une dépendance directe ZIP déjà présente transitivement a été ajoutée.
- Premier contrôle graphique isolé arrêté sur `KeyError:
  advanced-update-card` : le script lisait le relevé de rectangles avant sa
  mise à jour. Attente ajoutée ; **parcours pas encore validé**, aucune
  capture de ce lot annoncée comme preuve de parité. Pas de compte ni audio.
  Journaux copiés hors de `/tmp` dans `sion-gpui/artifacts/advanced-nov8`.

Reprise exacte après redémarrage :

1. Lire cette section et le statut Git ; préserver les modifications
   utilisateur 2.0.3/Android hors des commits GPUI. La release courante reste
   `eff3842` et la branche reste `feat/gpui-interface`.
2. Rejouer `check-gpui-advanced.py` via `run-gpui-headless.py`, avec Xvfb et
   Lavapipe disponibles. Corriger les écarts des cartes, cadres et défilement,
   puis rejouer le contrôle Paramètres existant pour les régressions.
3. Refaire le contrôle sans fonctionnalités optionnelles (le premier avait
   trouvé deux erreurs, corrigées et couvertes par le build natif depuis),
   puis `cargo check --lib` Tauri pour l'adaptation de diagnostic Linux.
4. Vérifier les courses purge/ouverture tardive d'un lecteur et les chemins
   gérés d'outils ; compléter les tests d'installation sans réseau réel.
   Tester séparément le téléchargement réel et l'export choisi par dialogue.
5. Mettre à jour la liste de parité après ces validations. Ne pas annoncer
   Avancé complet : mise à jour GPUI non publiée et capture Windows absente.
   Ensuite reprendre les autres lots de `parite-gpui.md`.

Aucun build release relancé. Garder un cœur, `nice 15`, `MemoryHigh=6G`,
`MemoryMax=12G`, `IOWeight=10` à la reprise. Ne pas toucher au bureau ni à
l'instance release de l'utilisateur pour terminer les tests.

### Reprise après reboot — Avancé vérifié, bruit de console corrigé

- Ressources demandées : quatre cœurs / quatre tâches Cargo, priorité basse,
  mémoire 6–12 Gio, E/S 10. Valeurs par défaut du lanceur et configuration
  Cargo GPUI mises à jour. Le build release utilisateur déjà actif a reçu
  le quota 400 % sans interruption ; pendant une vérification, répartition
  temporaire 3 + 1 cœurs, puis restauration. Ce build est terminé et précède
  les derniers correctifs ci-dessous. Ne pas lui attribuer ces sources.
- Contrôles graphiques Avancé réussis : ordre des cartes, diagnostic
  activé/désactivé, choix des rapports, export/versions/erreur et nouvel essai
  simulés, chemins saisis/enregistrés avec bouton ou Entrée et remis à zéro,
  maintien du chemin personnalisé pendant l'installation, confirmation et
  annulation de purge. Purge réellement exécutée sur profil jetable : session,
  modèles, fonds, sons, imports et préférences préservés. Fenêtre 950×650
  parcourue sans débordement. Case à cocher des rapports reprise.
- Cinq onglets de Paramètres rejoués avec succès. Fond animé : lecture
  continue vérifiée lorsque sa fenêtre visible perd le focus, sur Xvfb.
  Captures : `artifacts/advanced-nov8`, `settings-nov8`, `feedback-nov8`.
- Ajout d'identifiants aux chargements/erreurs de médias : les réponses d'un
  aperçu abandonné sont ignorées après fermeture, ouverture des Paramètres
  ou purge. Test du backend pour identité de requête et attente des lecteurs
  de cache avant purge réussi.
- Installeur testé sur serveur local : téléchargement partiel/trop grand,
  exécutable invalide et version différente gardent l'ancien outil intact
  et nettoient le temporaire. Cas valide installé, permissions 0700, progrès
  final 100 %. Le test a trouvé `ETXTBSY` : fermeture du descripteur original
  de `NamedTempFile` ajoutée avant de lancer le candidat. Priorité chemin
  explicite → outil géré → PATH vérifiée. Aucun téléchargement GitHub réel.
- Capture utilisateur `Capture d'écran_20261108_200806.png` : INFO
  `blade_graphics::hal::resource` création/destruction d'atlas. Le nouveau
  diagnostic était trop large. Filtre corrigé : WARN/ERROR externes conservés,
  INFO Sion conservés, DEBUG Sion temporaire ; INFO/DEBUG externes rejetés
  même en mode détaillé, pour la console comme les fichiers. Test dédié réussi.
  Pour le binaire release antérieur : `RUST_LOG=warn` calme sa console à la
  prochaine ouverture ; cela n'applique pas le correctif du journal fichier.
- **69 tests GPUI réussis, 2 ignorés**, compilation native réussie (dernier
  contrôle : 7,46 s), contrôle minimal sans moteurs optionnels réussi et
  `cargo check --lib` Tauri réussi (43,51 s). **745 clés FR/EN** vérifiées.
  Le contrôle minimal final, depuis le dossier GPUI et son cache partagé,
  est aussi réussi après le correctif de console (4,41 s). Code sauvegardé
  dans `ccced63` ; captures et journaux du lot conservés dans les artefacts.
  Ne pas annoncer toute la suite de tests Tauri ni un essai vocal réel.
- Le contrôle minimal a utilisé par erreur un dossier cible neuf (2 min 02 s)
  depuis la racine ; succès obtenu, sans continuer cette reconstruction.
  Pour les prochains contrôles, se placer dans `sion-gpui` ou `src-tauri`
  pour reprendre leurs configurations et le cache partagé.
- Harnais : attentes de réponse et de persistance ajoutées avant assertions
  de chemins. Sur Xvfb seul, un premier rendu vide déclenche une nouvelle
  configuration de notre fenêtre privée, sans toucher au bureau. Les outils
  Xvfb/Lavapipe ont été restaurés dans `artifacts/headless-tools` (ignoré par
  Git) pour survivre au reboot ; le lanceur isolé les détecte. Pas
  d'installation système ni d'accès au compte réel, au micro ou aux sons.

Question utilisateur sur le fond animé : FFmpeg lit/décode en boucle, le
lecteur Rust cadence et GPUI affiche des images BGRA (12 images/s, sans son,
décodage logiciel). Le processus reste actif tant que le fond est utilisé,
y compris sans focus. GPUI 0.2.2 ne fournit pas de lecteur MP4/WebM ; son
API publique `paint_surface` est réservée à macOS dans cette version.

**Prochain travail de performance vidéo** : mesurer le décodage et le
renouvellement des textures avant de choisir une intégration directe ou
matérielle. Le chemin courant appelle `drop_image` à chaque remplacement ;
`BladeAtlas::remove` de GPUI 0.2.2 détruit un atlas devenu vide. Cela explique
le cycle observé sans prouver à lui seul une fuite ou la cause de toutes les
saccades. Étudier une mise à jour de texture réutilisable avec mémoire bornée,
garder l'animation d'une fenêtre visible sans focus, vérifier la suspension
lorsqu'elle est réellement masquée. Aucun de ces changements de moteur
vidéo n'est encore implémenté dans ce lot.

Autres suites : mise à jour GPUI/capture Windows, découpeur à poignées,
éditeur des sons et profils Tauri, puis albums/lecteurs, sondages/épinglés,
transcription et comparaison des captures. Le prochain paquet optimisé doit
être reconstruit depuis le nouveau commit et vérifié ; `dist/gpui` reste
l'archive des imports `eff3842` tant que ce paquetage n'a pas été fait.

### Précisions après les nouveaux manques et la question sur un lecteur Rust

Les constats ajoutés à `parite-gpui.md` sont un audit des sources, pas des
correctifs annoncés : aucun accès admin, carte de fonds ou gestionnaire de
pièces jointes n'a été réparé dans cette étape de documentation.

- Navigation : `sidebar_rooms` restreint les salons aux enfants de l'espace
  courant ; le bouton serveur Tauri est dans `ServerHeader` et `RailServeurs`.
  GPUI n'en reproduit pas encore les deux accès. Vérifier les droits globaux
  dès la connexion, sans dépendre de l'ouverture du Compte.
- Modèles : les états manquants et en cours de détection doivent être séparés.
  Les modèles Tauri réutilisés sont actuellement protégés en lecture ; porter
  un bouton Supprimer implique de définir son action réelle, pas seulement son
  libellé. Ne supprimer aucun actif pendant les contrôles.
- Chat : même action de sélecteur local derrière Vidéo et Fichier ; l'import
  externe complet Tauri (formats, résolution, taille, progression et annulation)
  n'est pas couvert par le découpage URL des boards. L'envoi local doit aussi
  passer par la préparation de pièces jointes pour le collage et le dépôt.

Un moteur vidéo peut être intégré au processus Rust. Sources primaires lues :
[GStreamer Rust](https://github.com/GStreamer/gstreamer-rs),
[ffmpeg-next](https://docs.rs/ffmpeg-next/latest/ffmpeg_next/),
[gpui-video-player](https://github.com/cijiugechu/gpui-video-player) et son
`src/video.rs`, ainsi que le rendu libmpv. Pas de moteur sélectionné ni installé.
Le code de gpui-video-player utilise un appsink et des tampons CPU lisibles :
sa seule présence ne prouve pas une chaîne sans copie ou une baisse de CPU/RAM.
L'accélération dépend du pipeline, des codecs, des plugins et du pilote.

**Contrainte historique de Sion retrouvée** : `docs/lecteur-video-natif.md`
et l'en-tête de `src-tauri/src/lecteur_video.rs` documentent un essai direct
`ffmpeg-next` ayant rencontré une collision de symboles FFmpeg avec la copie
statique de LiveKit/libwebrtc. Le processus séparé avait isolé ces symboles.
Reproduire ce point sur les dépendances actuelles avant de généraliser ce
résultat historique ou de choisir un nouveau moteur. Rust autorise l'intégration
d'une bibliothèque vidéo ; ce contexte propre au projet doit guider le test.

Pas de changement au binaire ni de compilation relancée pour cet inventaire.
Les changements utilisateur Tauri/Android restent séparés.
