# Validation qualité GPUI — passe finale intégrée du 18 novembre 2026

> Rapport d'exécution. Il rapporte ce qui a réellement tourné sur un arbre figé :
> codes de sortie, durées, journaux. Il ne remplace ni la revue de code ni les
> validations GPU réel / Wayland / Windows / compte réel, qui n'ont pas été faites.

## Passe de clôture — revue des imports, binaire 07:19:42

Passe demandée après la revue du hunk de fermeture pendant `prepare`. Elle ne
rejoue pas la revue de code : elle corrige la règle de propriété signalée,
ajoute ses tests déterministes et rejoue la chaîne intégrée complète sur le
binaire reconstruit. Un seul exécuteur, en série ; aucun commit, stash,
checkout ni push ; PID 460925 (instance de l'utilisateur) jamais touché.

### Correctif borné

Fichier unique : `sion-gpui/src/imports.rs`. Trois branches suivaient l'ordre
« oublier puis supprimer » ou ignoraient le résultat : le rollback des cibles
déjà promues dans `media_import` (ancien `imports.rs:1375-1379`) et les deux
sorties de `ImportTemps::register` quand `closed` est vrai (entrée et
croisement avec `close`). Elles passent maintenant par `discard_owned` :
suppression d'abord, `forget` seulement si `discard_import_file_sync` rend
`true` ; sinon le chemin reste (ou est remis) au registre. La responsabilité
n'est donc relâchée que sur succès ou absence établie.

`discard_import_file_sync` et `remove_import_directory` distinguent désormais
l'absence certaine (`symlink_metadata` → `NotFound`) d'un `PermissionDenied` :
l'ancien `!path.exists()` après échec de canonicalisation pouvait relâcher un
chemin encore présent, et un fichier déjà supprimé faisait échouer la
suppression (canonicalize en `NotFound`) au lieu d'être relâché — défaut révélé
par la suite complète, voir ci-dessous. `promote` inscrit déjà ses cibles sous
verrou : le double `register` final est **conservé**, car il porte le contrôle
`closed` entre la dernière promotion et l'envoi de l'événement ; le retirer
laisserait cette fenêtre sans contrôle. Aucun changement d'architecture, de
harnais ni de persistance : la rétention est en mémoire, elle ne promet rien
après un crash ou un `SIGKILL`.

### Tests ciblés (rouge → vert)

- `imports::tests::a_failed_rollback_keeps_promoted_files_owned` — rouge sur
  l'extraction du code d'origine (`close` rend **1** au lieu de **3** : les
  deux cibles promues avaient été oubliées malgré l'échec de suppression),
  vert après correctif.
- `imports::tests::a_refused_late_register_keeps_ownership_when_discard_fails`
  — rouge sur l'ancien `register` (`close` rend **0** au lieu de **1**), vert
  après correctif.
- `a_successful_rollback_releases_promoted_files` et
  `a_rollback_releases_a_file_already_absent` — garde-fous : la rétention ne
  doit pas devenir une fuite d'entrées quand la suppression réussit ou que le
  fichier est déjà absent.
- Premier passage de la suite complète : un rouge
  `a_failed_rollback_keeps_promoted_files_owned` (**2** au lieu de **3**).
  Cause : l'ordre du `HashSet` faisait traiter le clip avant la vignette ; la
  vignette dérivée `_apercu.webp` était déjà supprimée avec le clip, puis
  `discard_import_file_sync` rendait `false` sur ce chemin absent et le
  ré-enregistrait. C'est le défaut d'« absence établie » corrigé dans la
  primitive partagée ; suite rejouée verte, sans autre échec.

### Provenance

| élément | valeur |
|---|---|
| branche / `HEAD` | `feat/gpui-interface` / `de90e1cb32d0e28e28963cae3bbc388130a5c9cb` |
| arbre sale | **247** entrées `git status --porcelain`, empreinte `7bd12bc1…` ; `git diff` `86f1018b…` avant les présentes notes |
| binaire | **18 nov. 07:19:42**, 298 438 208 o, sha256 `f63fb26253925cbe08e912f794204620e6686420886438c92f98a333d05019a1` |
| sources Rust plus récentes | **aucune** (`sion-gpui/src`, `crates/sion-video/src`, `src-tauri/sion-matrix/src`) |
| module `libsion_video.so` | relinké **07:38:25**, 2 274 176 o, sha256 `720e4337aa1e7bc4645c1116d412d2bebab1729d5e9f141edc41986ac50b9227` (identique aux deux copies `debug/` et `debug/sion-gpui-libs/`) |
| rendu | Xvfb + Lavapipe (`LP_NUM_THREADS=1`), profils jetables, binaire debug |
| limites de ressources | 4 jobs Cargo, `nice 15`, `CPUQuota=400%`, `MemoryHigh=6G`, `MemoryMax=12G`, `IOWeight=10` |

Journaux : `sion-gpui/artifacts/qualite-2026-11-18-finale/` (`check.log`,
`test-serial.log`, `build-only.log`, `verify-chat.log`, `imports.log`, `s4.log`,
`fermeture-prepare/results.json`).

### Commandes et résultats

| commande | code | résultat réel |
|---|---|---|
| `bash build-scripts/run-gpui.sh --check` | **0** | `Finished dev profile` en 36,34 s ; **0 avertissement** dans `sion-gpui`, `sion-matrix`, `sion-video` (CUDA et `proc-macro-error2` tiers, connus) |
| `bash build-scripts/run-gpui.sh --test -- --test-threads=1` | **0** | **387 passed, 0 failed, 5 ignored** (suite 10,55 s) ; 4 tests ajoutés, aucun avertissement |
| `bash build-scripts/run-gpui.sh --build-only` | **0** | binaire reconstruit en 39,97 s : **07:19:42**, sha256 `f63fb262…` |
| `bash build-scripts/verify-gpui-chat-appearance.sh` (sans argument) | **0** | **136 lignes `OK`, 0 `FAIL`**, suite jusqu'au bout en **≈ 1120 s** (07:19:57 → 07:38:37) ; `--test` final **387 passed / 5 ignored** en 10,59 s ; traductions **1212 clés** ; 0 `[panic]` |
| `python3 build-scripts/run-gpui-headless.py -- python3 build-scripts/check-gpui-imports.py` | **0** | **8 scénarios / 8 verts** (16 lignes `OK`), découpeur son FR/EN compris ; fin 07:43:24 |
| `python3 build-scripts/run-gpui-headless.py -- python3 build-scripts/measure-gpui-resources.py --out … --scenarios close-import --quit-path keyboard` | **0** | **4/4 conditions** (`close-modal`, `leave-open`, `leave-open-prepared`, `leave-open-prepared-meme`), `completed: true`, `returncode: 0` ; `cache/imports` = **sentinelle seule** (1 fichier, 32 o) ; `prepared_exists: false`, `staged_exists_after_close: false` ; original et sentinelle intacts |

### Limites de cette passe

- Rendu **logiciel** Xvfb + Lavapipe sur binaire **debug** : rien ici ne vaut
  GPU réel (Blade/Vulkan), session Wayland, Windows natif ni compte réel.
- Les échecs de suppression sont **simulés par permissions POSIX** (`0555`) ;
  le comportement natif Windows (verrous antivirus/indexeur) n'est pas rejoué.
- La rétention est **en mémoire** : un crash ou un `SIGKILL` ne la garantit pas ;
  seule une fermeture normale (ou un `close` ultérieur) retente.
- Reliquat URL : quitter pendant un **téléchargement URL en cours** n'est pas
  rejoué ; les scénarios URL couvrent la préparation/publication normale et
  l'annulation, pas la fermeture au milieu du téléchargement.
- Le chemin de sortie WM (`WM_DELETE_WINDOW`) n'est pas rejoué graphiquement
  (même `Drop` que Ctrl+Q sous Xvfb sans WM).
- Reliquat identifié hors bornes à cette passe, **fermé depuis** sur le binaire
  **07:57:24** (sha256 `368453704785b14e…`, 298 462 784 o) : `media_import`
  branche `choose`, échec de sonde (ancien `imports.rs:1096`), oubliait la source
  stagée avant `tokio::fs::remove_file` et ignorait le résultat ; le
  `JoinError` de la sonde rendait aussi sans rollback. `probe_registered_staged`
  applique désormais `ImportTemps::discard_owned` hors thread async
  (suppression d'abord, `PermissionDenied` conservé au registre, `NotFound`
  relâché) et préserve l'erreur initiale. Test
  `a_failed_probe_keeps_the_staged_copy_owned_until_removal_succeeds` (faux MP4
  + `0555`, rouge sur l'ancien ordre puis vert) ; `--check` **0**,
  `--test -- --test-threads=1` **388 passed / 5 ignored**, `--build-only`
  **0**, `check-gpui-imports.py` **8/8** (16 `OK`, 0 `[panic]`). La boîte de
  dialogue native (rfd/portail) **n'est pas couverte** : le test appelle la
  branche après le choix, sur profil jetable. Détail : `docs/suivi-gpui.md`.

## Rapport antérieur — passe intégrée du binaire 01:44:56

## Cadre

Passe finale de la §1 de `docs/plan-qualite-gpui.md` sur l'arbre stabilisé après
P1/P2 et les trois correctifs de harnais. Un seul exécuteur (builds et contrôles
graphiques) ; le reviewer parallèle était en lecture seule. Aucun fichier source
ni script de test modifié dans cette passe : l'empreinte de `git diff` est
identique avant et après (`99a50901…`), aucun commit, stash, checkout ni push.
Les scénarios ont utilisé des profils jetables et le rendu logiciel ; l'instance
de l'utilisateur (PID 460925) n'a pas été touchée.

## Provenance figée

| élément | valeur |
|---|---|
| branche | `feat/gpui-interface` |
| `HEAD` | `de90e1cb32d0e28e28963cae3bbc388130a5c9cb` (`de90e1c`) |
| arbre sale, avant passe | **245** entrées `git status --porcelain` (102 non suivies), empreinte `ceb2cf1f…` ; `git diff` `99a50901…` |
| arbre après passe | 246 entrées, empreinte `94f8c214…` — l'écart est `docs/revue-stabilisation-gpui.md` (05:57, écrit par le reviewer en lecture seule), pas un fichier de cette passe ; les artefacts de cette passe sont sous `sion-gpui/artifacts/` (ignoré par git) ; `git diff` inchangé |
| binaire `src-tauri/target/debug/sion-gpui` | **18 nov. 01:44:56**, 298 412 904 o, sha256 `283a4533cabc0c37c9f63b30f1455a52d13dd2477ad8d34218605c853406ed52` |
| sources Rust plus récentes que le binaire | **aucune** (0 fichier `.rs` de `sion-gpui/src`, `crates/sion-video/src`, `src-tauri/sion-matrix/src` après 01:44:56) |
| module `src-tauri/target/debug/libsion_video.so` | relinké à 06:08:15 par le `--build-only` du script de vérification ; 2 274 176 o, sha256 `720e4337aa1e7bc4645c1116d412d2bebab1729d5e9f141edc41986ac50b9227` — identique au module de référence (le relink est déterministe ici) |
| outillage | rustc/cargo **1.98.1**, FFmpeg système **N-119656-g2a5ee83442-20250521** (63.1.102), 16 cœurs |
| rendu | Xvfb + Lavapipe (`LP_NUM_THREADS=1`), contrôles headless |
| limites appliquées | 4 jobs Cargo, `nice 15`, `CPUQuota=400%`, `MemoryHigh=6G`, `MemoryMax=12G`, `IOWeight=10` (via `run-gpui.sh` et les enveloppes `systemd-run` des scripts) |

Journaux bruts : `sion-gpui/artifacts/qualite-2026-11-18-finale/`
(`provenance.txt`, `check.log`, `test-serial.log`, `build-only.log`,
`translations.log`, `verify-chat.log`, `controls.log`, `imports.log`). Les
captures et traces de scénario restent dans les répertoires historiques de
chaque contrôle (`sion-gpui/artifacts/<zone>/`), réécrits par cette passe.

## Commandes et résultats

| commande | code | durée | résultat réel | journal |
|---|---|---|---|---|
| `bash build-scripts/run-gpui.sh --check` | **0** | 1 s (tout était déjà typé) | `Finished dev profile`, **0 avertissement** dans `sion-gpui`, `sion-matrix`, `sion-video` ; restent les avertissements tiers `webrtc-sys` (CUDA_HOME sans `cuda.h`) et `proc-macro-error2` | `check.log` |
| `bash build-scripts/run-gpui.sh --test -- --test-threads=1` | **0** | 77 s (suite **10,41 s**) | **380 passed, 0 failed, 5 ignored** | `test-serial.log` |
| `bash build-scripts/run-gpui.sh --build-only` | **0** | 1 s | rien à reconstruire ; binaire inchangé (mtime 01:44:56, sha256 `283a4533…` après la commande) | `build-only.log` |
| `python3 build-scripts/check-gpui-translations.py` | **0** | < 1 s | **1212 clés** GPUI référencées dans les catalogues FR/EN | `translations.log` |
| `bash build-scripts/verify-gpui-chat-appearance.sh` (sans argument, tel quel) | **0** | **1109 s** (18 min 29 s) | **136 lignes `OK`, 0 échec**, suite complète jusqu'au bout ; `--test` final **380 passed / 5 ignored** en 10,36 s ; traductions revérifiées 1212 | `verify-chat.log` |
| `python3 build-scripts/check-gpui-controls.py` (hors suite par défaut) | **0** | 29 s | 5 scénarios : édition son, édition mème, rail vocal, menu membre admin, raccourcis | `controls.log` |
| `python3 build-scripts/check-gpui-imports.py` (hors suite par défaut) | **0** | 247 s | **8 scénarios** FR/EN, découpeur son compris | `imports.log` |
| `check-gpui-disposition.py` | non exécuté | — | hors budget de cette passe (≈ 10 min à lui seul) ; mesure FR/EN du 18 nov. 01:50–02:01 déjà consignée dans `docs/audit-tests-gpui.md` §5.1, non rejouée | — |

### Sur l'appel `--test` en fin de script de vérification

`verify-gpui-chat-appearance.sh` appelle `bash build-scripts/run-gpui.sh --test`
**sans** transmettre `-- --test-threads=1`. Ce n'est pas pour autant une
exécution parallèle : `run-gpui.sh:29` exporte
`RUST_TEST_THREADS="${RUST_TEST_THREADS:-1}"`, que libtest lit comme défaut, et
le script ne le surcharge pas. Preuve observée : la sortie finale donne
**380 passed / 5 ignored en 10,36 s**, contre 10,41 s pour la commande explicite
`--test-threads=1` ; aucune suite audio n'a échoué. La distinction à retenir :
la sérialisation est **implicite par variable d'environnement**, pas par
l'argument de ligne de commande — un futur script qui exporterait
`RUST_TEST_THREADS` autrement, ou lancerait le binaire de test directement,
perdrait la garantie.

## Suite graphique intégrée — zones couvertes

Toutes vertes dans l'ordre du script, sans fail-fast. Résumé des assertions
réellement imprimées (`verify-chat.log`) :

- **images** — formats portrait/paysage/petit, métadonnées invalides, légendes, tailles, menu média et visionneuse.
- **albums** — mosaïques, trois tailles, galerie/clavier/zoom, événement du menu et réaction, ajout/édition/suppression, historique, accès à une image ; galerie asynchrone (vrai original décodé, changement pendant le chargement, réponse périmée, fermeture).
- **pins** — 4 scénarios (dont 512 épingles virtualisées) : rendu, saut au message, message/image anciens, molette horizontale, top/bottom, EN ; mesures de fin de défilement des messages longs (bas == bas, pouce == bas, tableaux et blocs de code comptés).
- **autocomplétion** FR/EN — mention filtrée/insérée au clavier et au clic, smileys triés, Échap, bouton « @ » (exécutée deux fois dans le script global).
- **composition** — préparation avant envoi, miniatures bornées, retry partiel, brouillon conservé, ACK périmé ignoré, collage image, 3 MIME natifs, texte intact, dépôt natif, portée salon/propriétaire, restauration, 20 fichiers max, métadonnées/poster vidéo, gestes panneaux Paramètres/Compte, gestes bloqués sous modale.
- **import vidéo** — 12 propriétés (formats, taille inconnue, poster natif, remux local, pas d'envoi auto, plage longue, retry d'erreur, annulation probe/download, portée salon/propriétaire, descendants nettoyés), FR/EN.
- **sondages** — 3 cartes, largeur 418 px, 4 réponses, vote multiple et rétractation, pas de clôture pour autrui, fenêtres 950/800 px ; formulaire (420 px, 3→4 réponses, minimum deux, retrait depuis trois).
- **panneaux** — en-têtes FR/EN : titre entier, pastille à droite du sous-titre, menu et croix entiers en 300 px.
- **espaces** FR/EN — menu par clic droit, 6 onglets, rejoindre avec `via`, créer, rattacher, retirer, bibliothèque, rôles, invitation, conservation, départ, vue invitation.
- **réglages du salon** FR/EN — menu large et compact, copie du lien, marquage lu, 6 onglets, renommage, accès, rôles et garde-fous, bannis, invitation, conservation.
- **modales** — Paramètres du salon, visionneuse, Gérer l'Espace, options de partage, QR/recadreur : molette, survol et clic bloqués ; contenu interne défilable.
- **partage** — flux (volume tuile/plein écran 0/25/50/75 % et coupure, boutons PiP, curseur throttlé, mute, double-clic, géométrie mémorisée, 120 trames peintes, 600 trames en file/redimensionnées, pixels, réutilisation de fenêtre, retrait, réentrée), réglages (défauts, mode personnalisé, plafonds conditionnels, codec, son et overlay, mode/hauteur, FR/EN), fenêtre d'options (ouverture sans démarrer, repli avancé, mode personnalisé, Annuler sans démarrage, Démarrer, badge « Sans son », ⚙).
- **grand salon** — pièces jointes avant/après décodage, défilement, tailles, entrée vocale simulée sans chevauchement.
- **médias du chat** — fichiers/code (dimensions, défilement, tailles, réaction emoji en couleur), historique (ancre conservée, 0 rendu pour 100 mises à jour d'un autre salon), 3 visionneuses (portrait, paysage, petit) : centrage, proportions, zoom, fenêtre étroite.
- **formatted_body** FR/EN — pastille de mention, bloc de code, repli texte, `mx-reply` retiré, citation/liste.
- **vidéo en ligne** — lecture dans le message, changement de trame, pause/seek, aperçu au survol, volume/mute, plein écran, mini, changement de salon, fermeture.
- **chat** — blocs contenus, messages séparés, défilement, trois tailles ; participants Matrix visibles sans rejoindre le vocal.
- **flèche « aller tout en bas »** FR/EN — apparition, placement 12/24, infobulle, point rouge, clic au bas ±1 px.
- **compte** FR/EN — appareils, avatar, QR, bannière, déconnexion.
- **emoji** — ancrage, clic sans traversée, bon message et bon salon, fermeture.
- **aperçus de liens** — client OpenGraph, carte et confidentialité E2EE ; salon chiffré : aucune carte ni requête ; page sans OpenGraph : aucune capsule.
- **boutons colorés** — contrastes au survol mesurés : Quitter (paramètres) 3,79:1, Quitter (confirmation) 3,79:1, Suppression d'appareil 7,20:1, Utiliser (éditeur) 3,76:1, Démarrer (options de partage) 3,76:1.
- **badges vocaux** — anneau/pastille (24 px/14 px), badge micro intact, extinction, anneau vert, retour du 🎬, rail (12 px, 22 px au survol), FR/EN.

Contrôles hors suite par défaut, exécutés une fois en série sur le même binaire :

- **contrôles** (`check-gpui-controls.py`) — dimensions des éditeurs son et mème, validation, volume préservé, rail vocal (survol, menu du bon participant sans traversée, volume local, droits, F8/F9), menu membre admin, raccourcis (enregistrement, persistance, action, relâchement du maintien).
- **imports** (`check-gpui-imports.py`) — son, mème, découpeur son FR/EN (pistes, zoom, poignée→payload, préécoute locale, clip périmé, original conservé), import URL son FR/EN et mème (garde 40 Mo, plage > 5 min, formats, progression, source stagée, annulation, publication), URL absente (détection, bouton Installer, progression, analyse après installation).

## Échecs, intermittences et tests ignorés

- **Aucun échec** dans cette passe : `--check`, `--test` série, `--build-only`,
  traductions, suite graphique complète, contrôles et imports sortent tous à 0.
- **Aucune intermittence observée** : chaque zone est passée à sa première
  exécution dans la suite intégrée ; aucune zone n'a eu à être rejouée.
- **Aucun `[panic]`** : 0 dans `verify-chat.log` et 0 dans les journaux de
  scénario modifiés pendant la passe (`find … -newermt '-45 minutes'`).
- **Aucun orphelin** laissé par la suite : au moment des contrôles, le seul
  processus `sion-gpui` était celui du contrôle en cours ; après la passe,
  aucun processus de prévisualisation ni `run-gpui-headless` ne subsiste.
- **5 tests ignorés** (ils exigent un service ou un périphérique réel, jamais
  exécutés ici) :
  - `backend::tests::encrypted_roundtrip_through_the_gpui_backend` — serveur Matrix jetable (`SION_GPUI_TEST_SERVER`, `SION_GPUI_TEST_TOKEN`) ;
  - `camera::tests::real_camera_reaches_the_video_source_and_releases_the_device` — caméra V4L2 réelle ;
  - `chat_video::encoding::tests::essai_reel_de_la_chaine` — machine réelle : ffmpeg, vidéo, carte graphique ;
  - `chat_video::tests::real_instagram_vp9_reel_is_remuxed_without_ffmpeg` — réseau réel : Instagram VP9 + yt-dlp ;
  - `chat_video::tests::real_short_youtube_download_is_joined_and_cut_without_ffmpeg` — réseau réel : YouTube + yt-dlp.

## Limites de preuve

- Rendu **logiciel** Xvfb + Lavapipe, sur un binaire **debug**. Rien ici ne vaut
  validation GPU réel (Blade/Vulkan), session Wayland, Windows, ni compte réel.
- Aucun scénario caméra, réseau Instagram/YouTube ni aller-retour chiffré réel
  n'a tourné : ce sont précisément les 5 tests ignorés ci-dessus.
- La passe décrit le binaire du **18 nov. 01:44:56** (`283a4533…`), à jour de
  toutes les sources Rust présentes. Les scripts de harnais, eux, ont été
  modifiés jusqu'à 02:57 (correctifs P1/P2 et trois correctifs de harnais) :
  c'est bien ce couple binaire + harnais qui est validé.
- Les limites d'endurance (soak S1 de 2 h, `docs/mesures-ressources-gpui.md`
  §11) n'ont **pas** été rejouées ni élargies ici ; la §2 du plan reste ouverte
  pour le GPU réel et le soak S3.
- `check-gpui-disposition.py` n'a pas été rejoué dans cette passe (hors budget) ;
  sa mesure FR/EN du même binaire existe dans `docs/audit-tests-gpui.md` §5.1.

## Conclusion

Sur l'arbre figé, la chaîne de validation demandée est **verte de bout en bout**
sans s'arrêter en cours de route (le script de vérification est fail-fast, mais
aucun contrôle n'a échoué) : compilation sans avertissement dans nos
crates, 380 tests unitaires passés (5 ignorés faute de service réel),
traductions complètes, suite graphique intégrée entière (29 invocations de
contrôles, 25 scripts distincts, FR/EN et visionneuses comprises ; 136
assertions `OK`), plus les contrôles et les imports hors suite par défaut. Aucun
échec parallèle n'a été confondu avec un échec série : la sérialisation du
`--test` final est portée par `RUST_TEST_THREADS=1` (détaillée plus haut).

Aucune sonde supplémentaire n'est nécessaire pour la §1. Restent, hors de cette
passe : les mesures GPU réel / Wayland / Windows, les scénarios caméra et réseau
réels, et les points §2/§3 du plan. Si une source Rust change, le binaire devra
être reconstruit et cette passe rejouée avant de reprendre ce rapport comme
référence.
