# Plan de stabilisation et de performance GPUI

> Pour l'exécution, reprendre `sion-gpui-parity-port` et `superpowers:subagent-driven-development`. Ce document est un plan, pas un rapport de validation.

**Déclenchement :** après les retours des trois tâches en cours à la demande du 17 novembre 2026 : intégration du découpeur audio Soundboard (3B), audit de parité webcam, durée du badge Soundboard. Ne pas lancer la campagne pendant leurs modifications. Noter séparément les points fonctionnels non livrés (l'audit webcam ne vaut pas implémentation et le découpeur vidéo reste au suivi des boards).

**But :** rendre GPUI plus stable, plus léger et plus facile à maintenir sans perdre de comportement par rapport à Tauri. Relever d'abord une référence, corriger les problèmes prouvés, puis rejouer exactement les mêmes scénarios. Vérifier l'arbre combiné, et non une suite de binaires intermédiaires.

**Références :** `docs/suivi-gpui.md`, `docs/parite-gpui.md`, `docs/parite-ajout-boards.md`, futur `docs/parite-camera.md`, `docs/gpui-memory-validation.md` (historique d'un scénario précis, ne prouve pas l'absence de fuite). Instrumentation : `sion-gpui/src/diagnostic.rs` et `gpu_memory.rs`, tests sous `build-scripts/`.

## Contraintes

- Ne pas toucher à l'instance ni au profil de l'utilisateur. Utiliser des profils de test isolés et des données synthétiques ; caméra physique et appel réel uniquement convenus avec l'utilisateur. Aucune publication Matrix de test sur son compte.
- Identifier la révision, l'état des fichiers et le binaire utilisés ; préserver les modifications utilisateur. Aucun commit, push, stash ou changement d'historique sans demande. Pas de gros remaniement sans bénéfice vérifié.
- Même configuration avant/après (profil de compilation, matériel, pilote et session graphique, tailles, contenu, opérations, durée, chauffe et repos). Séparer validation headless, GPU réel, Wayland/X11 et Windows. N'utiliser un résultat Tauri comme comparaison que si le scénario est comparable.
- Utiliser `build-scripts/run-gpui.sh` et les limites du skill. Pas d'exécutable FFmpeg dans GPUI. Ne jamais masquer un avertissement ou affaiblir un test pour valider une optimisation.

## 1 — Référence et non-régression

- [ ] Confirmer les résultats des trois tâches, réconcilier leurs modifications, noter les points en attente et figer le binaire de référence de manière reproductible.
- [ ] Exécuter `bash build-scripts/run-gpui.sh --check`, `bash build-scripts/run-gpui.sh --test -- --test-threads=1`, `bash build-scripts/run-gpui.sh --build-only`, le contrôle de traductions et `verify-gpui-chat-appearance.sh`. Compléter avec imports/boards, mèmes, audio et caméra lorsque les scénarios ne sont pas dans la suite principale. Distinguer échecs reproductibles, intermittences et tests ignorés. Relever le temps de démarrage et la taille du binaire, avec profil et conditions notés.

### Bilan de référence — 17–18 novembre 2026 (partiel)

Campagne **non terminée** : seule cette section de référence a été mesurée, aucun
correctif de performance n'a été appliqué et le soak de 2 h n'a pas été lancé.

**Trois tâches préalables** : le badge Soundboard est livré et
`check-gpui-voice-badges.py` est vert dans cette passe (pastille/anneau) ; le
découpeur audio est livré et vérifié ici (**8/8** imports, resize 760 px chiffré,
`docs/parite-ajout-boards.md` lot 3) ; l'**audit webcam reste documentaire** —
aucun scénario caméra n'existe, et le test unitaire caméra est ignoré faute de
périphérique. En attente : lot 4 des boards (découpeur vidéo) et lot 6.

Toutes les sorties brutes sont dans `sion-gpui/artifacts/qualite-2026-11-17/`
(`provenance.txt`, `status-list.txt`, `sources-print.txt`, `check.log`,
`test.log`, `test-parallel.log`, `build-only.log`, `translations.log`,
`verify-chat.log`, `areas/`, `retry/`) et
`sion-gpui/artifacts/imports-nov8/logs/run-final.log` pour la suite imports.

**Provenance figée** (aucun secret ; listes complètes dans les fichiers cités) :

- Branche `feat/gpui-interface`, `HEAD` `de90e1cb32d0e28e28963cae3bbc388130a5c9cb`
  (`de90e1c`). Arbre sale : **241** entrées `git status --porcelain` (98 non
  suivies), empreinte de la liste `a181be34…`, `git diff` `1461fc39…`, empreinte
  des sources utilisées (216 fichiers : `sion-gpui/src`, catalogues, `crates/sion-video/src`,
  `src-tauri/sion-matrix/src`, `build-scripts/*.py|sh`) `942a3d51…`.
- Binaire de référence `src-tauri/target/debug/sion-gpui` : **17 nov. 23:29:18**,
  **298 385 960 o** (284,6 MiB), sha256 `42a369c2…`. Aucun `.rs` de ces trois
  crates n'est plus récent que lui ; `--build-only` n'a rien reconstruit et son
  empreinte est restée identique pendant toute la passe.
- `src-tauri/target/debug/sion-gpui-libs/libsion_video.so` : **relinké par chaque
  `run-gpui.sh`** (module vidéo recompilé à chaque commande, sources inchangées) ;
  taille et sha256 varient d'un link à l'autre (2 274 176–2 326 432 o) — à figer
  par une archive si une comparaison binaire stricte devient nécessaire.
- Outillage : rustc/cargo **1.98.1**, FFmpeg système **63.1.102**, Xvfb + Lavapipe
  (`LP_NUM_THREADS=1`), 16 cœurs. Limites appliquées : 4 jobs Cargo, `nice 15`,
  `CPUQuota=400%`, `MemoryHigh=6G`, `MemoryMax=12G`, `IOWeight=10` (via
  `run-gpui.sh` et `verify-gpui-chat-appearance.sh`).

| commande | code | résultat | journal |
|---|---|---|---|
| `run-gpui.sh --check` | 0 | 0 avertissement `sion-gpui`/`sion-matrix`/`sion-video` (restent CUDA `webrtc-sys` et `proc-macro-error2`, tiers) | `check.log` |
| `run-gpui.sh --test -- --test-threads=1` | 0 | **375 passed, 0 failed, 5 ignored** (10,70 s) | `test.log` |
| `run-gpui.sh --test` (parallèle) | 0 | idem, 13,75 s — le mode parallèle passe aujourd'hui, `--test-threads=1` reste la règle | `test-parallel.log` |
| `run-gpui.sh --build-only` | 0 | rien à reconstruire (0,54 s), binaire inchangé | `build-only.log` |
| `check-gpui-translations.py` | 0 | **1212 clés** FR/EN | `translations.log` |
| `verify-gpui-chat-appearance.sh` | **1** | **abandon au 2e contrôle** (`check-gpui-albums.py`), le reste de la suite n'a pas tourné dans cette invocation | `verify-chat.log` |
| `check-gpui-imports.py` (8 scénarios) | 0 | **8/8** FR/EN, découpeur 760 px compris | `imports-nov8/logs/run-final.log` |
| `check-gpui-memes.py`, `check-gpui-board-rights.py` | 0 | 4 cas X11 verts ; cartes son/mème : crayon + corbeille pour un rédacteur | `areas/memes.log`, `areas/board-rights.log` |

Les 5 tests ignorés demandent un service réel : caméra
(`camera::tests::real_camera_…`), réseau Instagram/YouTube
(`chat_video::tests::real_…`) et aller-retour chiffré du backend
(`backend::tests::encrypted_roundtrip_…`).

Démarrage (fixture `parity-shell`, rendu logiciel, 3 essais) : fenêtre mappée
**0,46 s**, première trame **0,49 s**, première capture non vide **1,5–2,0 s**
(2 mesures sur 3). Taille du binaire : **284,6 MiB** ; module vidéo ~2,2 MiB.
Ces valeurs ne valent pas pour un GPU réel ni une session Wayland.

**Contrôles de la suite, passés séparément** (le script global s'arrêtant au
premier échec, chaque zone a été rejouée seule ; deux passes quand un doute de
charge existait). Les zones marquées « 1re passe » entre 23:55 et 23:58 ont
tourné pendant une sonde de démarrage concurrente : leurs échecs ont été
rejoués seuls avant d'être classés.

- **Verts** : images, pins (3 min 37), autocomplete, panels, share (2 min 55),
  disposition (9 min 52), account, formatted, link-preview, voice-badges,
  large-room, chat-media (documents + visionneuses), inline-video, chat, emoji,
  traductions.
- **Échecs reproductibles** (rejoués seuls, même assertion) :
  - `check-gpui-albums.py` — `Messages superposés : [291, 94, 1136, 359], [789, 171, 44, 22]`.
    **Cause prouvée, harnais** : le filtre `k.startswith("message-")` attrape
    aussi `message-actions-row-*` et `message-body-*` (44×22), qui sont *dans* le
    message. Ce n'est pas un chevauchement produit ; l'assertion doit porter sur
    les seuls conteneurs `message-<id>`. `retry/albums.log` + `.layout.json` de
    `sion-gpui/artifacts/albums-nov9/`.
  - `check-gpui-composer.py` (ligne 182) — `Pièces jointes non prêtes` sur le
    **premier collage externe** (`image/png` + alternate) : le presse-papiers est
    servi par le harnais, le Ctrl+V n'aboutit pas à une pièce jointe `ready`.
    Les pièces jointes par fichier, elles, passent (`ready(2)` avant). Deux
    échecs identiques ; zone exacte : garde de collage du composeur.
  - `check-gpui-spaces.py` (ligne 276) — `liste des salons rattachables absente`
    après l'étape « créer un salon ». Sonde isolée (`probe_spaces_link.py`) :
    le menu s'ouvre et enregistre `space-link-option-0..3` dans un état neuf,
    donc l'échec dépend de l'état laissé par l'étape précédente (scroll/focus).
    `retry/spaces.log`.
  - `check-gpui-colored-buttons.py` (ligne 88) — `KeyError: 'device-remove-PHONE'`
    après l'attente qui voyait la clé. Les sondes `device-row-*`,
    `device-remove-*`, `device-current-*` sont **purgées à chaque frame**
    (`ui/mod.rs`), une lecture unique tombe dans la purge. Même classe que le
    correctif `stable()` de `check-gpui-imports.py` ; `retry/colored-buttons.log`.
  - `check-gpui-controls.py` (ligne 83, hors suite principale) — `Le nom édité
    n'est pas pris en compte` (2/2). `check-gpui-account.py` passe : la
    différence est la frappe dans le champ du panneau Compte de ce scénario.
- **Intermittents** (1 échec, 1 passe) : `scroll-down` (`chat-scroll-down devrait
  être absent` au chargement), `chat-media-viewers` (`Le zoom vertical ne défile
  pas`). **Sensibles à la charge** (échec uniquement pendant la sonde
  concurrente, passe seul) : `video-import`, `poll`, `room-settings`, `modals`.
  Aucun `[panic]` dans les journaux. Les aperçus de contrôle se sont arrêtés
  d'eux-mêmes ; un orphelin `--preview=parity-shell` de la sonde de démarrage a
  été arrêté (l'instance de l'utilisateur, PID 460925, n'a pas été touchée).

**Inventaire CI** (`.github/workflows/ci.yml`) :

| job | ce qu'il exécute | couverture GPUI |
|---|---|---|
| `test-js` | tsc, lint, `code:check`, vitest | aucune (client Tauri) |
| `test-rust` | `cargo test` dans `src-tauri`, `sion-matrix` (+ `check-gpui-warnings.py` sur sa sortie), `sion-camera-effects` | aucun test du crate `sion-gpui` |
| `gpui-windows-video` | `sion_video.dll`, fumée native, absence de `ffmpeg.exe` | module vidéo seulement |
| `gpui-linux-video` | FFmpeg lite, `run-gpui.sh --check`, `package-gpui.sh`, `check-gpui-package.py --no-gui` | compilation + avertissements + paquet |

Absents de la CI : `run-gpui.sh --test` (les 375 tests), `check-gpui-translations.py`,
**tous** les contrôles graphiques (`verify-gpui-chat-appearance.sh` et ses ~30
appels), imports/boards (`check-gpui-imports.py`), mèmes
(`check-gpui-memes.py`), droits des cartes (`check-gpui-board-rights.py`),
contrôles (`check-gpui-controls.py`), et l'endurance. `release.yml`,
`matrix-rust.yml`, `audiocpp.yml` et `cle-android.yml` n'en exécutent aucun non
plus. Les scénarios caméra n'ont **aucun** contrôle dédié (seuls
`check-gpui-settings.py` et `check-gpui-ui.py` en mentionnent un) : l'audit
webcam reste un document, pas une vérification.

**Conclusion §1** : la référence est figée et reproductible (binaire, empreintes,
journaux), les commandes de compilation/tests/traductions passent, mais la
suite graphique n'est **pas verte** : 1 défaut de harnais prouvé (albums), 2
défauts de harnais très probables (colored-buttons, spaces) et 2 échecs
fonctionnels à qualifier (composer collage externe, controls nom). La campagne
reste ouverte : ces points relèvent de l'audit de la suite ci-dessous, puis
d'une nouvelle passe identique pour comparer.

### Bilan des trois vérifications rouges — 18 novembre 2026

Cadre : `HEAD` `de90e1c`, branche `feat/gpui-interface`, binaire combiné du
**18 nov. 01:44:56** (sha256 `283a4533…`), Xvfb + Lavapipe (`LP_NUM_THREADS=1`),
limites du skill (4 jobs, `nice 15`, `CPUQuota=400%`, `MemoryHigh=6G`), profils
jetables, contrôles séquentiels. **Aucun fichier produit modifié, aucun
rebuild** : les trois correctifs sont dans le harnais. Zéro `[panic]` dans les
journaux de scénario des trois zones.

État de départ à distinguer :

- **P1/P2 (correctifs produit) — déjà appliqués hors de cette passe** :
  `sion-gpui/src/ui/mod.rs` (01:19), `backend.rs` (01:23), `imports.rs` (01:43)
  sont plus récents que la campagne qui a relevé les trois échecs (binaire du
  17 nov. 23:29:18) et sont inclus dans le binaire du 18 nov. 01:44:56. Leurs
  mesures et journaux sont dans `sion-gpui/artifacts/qualite-2026-11-18/`
  (`s0*`, `s1*`, `s3*`, `s4*`, `synthese-mesures.json`) ; **rien n'a été
  rejoué ici** à leur sujet.
- **F1 (passe EN courte de Disposition) — vert et mesuré** le 18 nov. entre
  01:50 et 02:01 sur ce même binaire (`docs/audit-tests-gpui.md` §5.1 :
  EN 57,7 s, FR 229,4 s). Non rejoué ici non plus.
- **Ces trois cas** : mesurés et corrigés dans cette passe, ci-dessous.

| cas | cause établie | preuve | correctif (harnais) | résultat |
|---|---|---|---|---|
| Collage externe du composeur (`check-gpui-composer.py:182`) | **Focus du composeur perdu au Ctrl+V**, pas le chemin MIME : la garde `paste_attachment` exige `composer.focus_handle.is_focused(window)` (`sion-gpui/src/ui/composer_files.rs:383-390`) | sonde dans la même exécution : propriétaire X11 journalisé → l'application demande `TARGETS` puis `text/uri-list` et joint `notes de test.txt` en `ready` dès que le focus est prouvé ; `preview-focus.json` ne trace que les poignées de disposition (`app_focused` ne dit rien du champ) | après le clic : attendre un rendu, puis **prouver le focus par une frappe XTest** (« x » ajouté au brouillon, retiré aussitôt) avant `ctrl+v` | `exit 0`, 17 clés `OK composition` ; les 3 URI KDE/GNOME, document > miniature, `image/png` seule, collage texte et protections modales restent assertés |
| Rattachement d'un salon (`check-gpui-spaces.py:276`) | **Rectangle visé avant la fin du défilement** : les notches de molette du harnais (`Fixture.click(parent=…)`) continuent de défiler quelques frames ; le clic partait de l'ordonnée d'avant (trace de la campagne : décalage 102 px, bouton publié à 624, clic à 726) → menu jamais ouvert, lu comme « aucun candidat » | trace de la campagne (`scroll-offset-space-content-rooms` = 102, `space-link-menu` 624 contre 726 non défilé) ; `link_menu` reste faux, aucune clé `space-link-option-*` | `Fixture.click` attend une géométrie identique **de part et d'autre d'une frontière de frame** après une molette ; le contrôle attend en plus un rendu postérieur à `create-room` et asserte l'ouverture réelle (`space-link-options`, `space-link-option-0` dans la boîte du dialogue) | `exit 0` en **FR et EN**, mêmes assertions (rejoindre avec via, créer, rattacher, retirer, bibliothèque, rôles, conservation, départ) |
| Édition du nom (`check-gpui-controls.py:83`) | **Saisie synthétique drainée au rythme des frames**, pas un snapshot en retard : sous charge, les 28 caractères n'étaient pas tous arrivés avant le délai fixe de 5 s (trace figée à 26/28) | sonde : `xdotool type --window` livre bien les 28 caractères mais à ~13 car/s (6, 9, 12, 16, 19, 22, 25, 28 à 250 ms d'intervalle) | `attendre_frappe` : attend la valeur finale sans plafond arbitraire et **échoue dès que le champ cesse de progresser**, en nommant `n/N` caractères | `exit 0`, 5 scénarios ; `preview-submission.json` porte `{"name":"Nom modifie pour le controle","gain":"0.35"}` — nom complet et gain du son inchangé conservé, mème inchangé toujours refusé |

Assertions porteuses conservées dans les trois cas : trois MIME de fichiers
(`text/uri-list`, `x-special/gnome-copied-files`, `application/x-kde4-urilist`)
avec miniature `image/png` en alternative, priorité document > miniature,
`image/png` seule, collage de texte intact, dépôt et collage refusés sous une
modale mais acceptés panneaux Paramètres/Compte ouverts ; côté espaces, les six
onglets, le `via`, les quatre mutations et la vue invitation ; côté contrôles,
les dimensions d'éditeur, le son inchangé enregistrable avec son gain, le mème
inchangé non envoyable et le volume préservé après édition du nom.

**Limites de preuve.** Le collage du composeur et le rattachement **ne se
reproduisent plus** sur le binaire combiné (deux passes du contrôle pour le
composeur, FR + EN pour les espaces) : les causes ci-dessus sont établies par
les traces de la campagne et par des sondes dans la même exécution, et les
correctifs sont **préventifs** pour ces deux chemins — ils nomment désormais la
précondition (focus, défilement) au lieu de la confondre avec un défaut MIME ou
une absence de candidats. Le correctif de
défilement n'est pas exercé par le fixture actuel (contenu non défilé à cette
étape) ; il l'est par construction dès qu'un dialogue plus haut défile. Rien
ici ne vaut validation GPU réelle, Wayland, Windows ni compte réel.

Journaux : `sion-gpui/artifacts/composer-nov10/run-2026-11-18.log` (+
`report.json`), `sion-gpui/artifacts/spaces/run-{fr,en}-2026-11-18.log` (+
`parity-spaces*.png`), `sion-gpui/artifacts/controls/run-2026-11-18.log` (+
`controls-*.png`), sondes `sion-gpui/artifacts/probe-typing/result.json` et
`sion-gpui/artifacts/probe-composer/measurements.json`.

### Audit de la suite de tests

- [ ] Inventorier les tests unitaires et graphiques et leurs appels en CI. Pour les groupes qui se recoupent ou coûtent le plus, relever le comportement réellement vérifié, la durée et les échecs intermittents observés. Deux tests d'une même fonction ne sont pas des doublons si l'un vérifie la règle et l'autre son raccordement dans l'interface.
- [ ] Classer les contrôles : garder les régressions utiles ; fusionner les scénarios qui vérifient la même chose au même niveau ; déplacer vers un test unitaire les règles pures inutilement rejouées en GUI ; réserver les scénarios lourds (endurance, GPU réel, variantes de plateformes) à une suite dédiée. Corriger ou remplacer les tests instables plutôt que supprimer leur couverture.
- [ ] Avant tout retrait, noter l'assertion devenue obsolète ou le test qui reprend sa garantie. Préserver les cas critiques (annulation, nettoyage, isolation par compte/salon) et les tests liés à un bug déjà rencontré, sauf remplacement équivalent. Comparer les durées et la couverture des comportements avant/après, puis valider la suite rapide et les contrôles ciblés déplacés ou fusionnés.

## 2 — Ressources et endurance

> Passe post-correctif du 18 novembre 2026 : S3/S1 rejoués sur le binaire
> `283a4533…` avec 10 cycles par lot et 600 s de repos, S2 court ajouté au
> pilote. Résultats et comparaison dans `docs/mesures-ressources-gpui.md` §10.
> Le soak 2 h S1 a ensuite été exécuté (§11) : 1 630 cycles, 2 h 20 de cycles
> actifs, marche unique de +27 MiB au lot 56 puis plateau, garde non
> déclenchée, sortie propre code 0 ; GPU réel et soak S3 restent à faire.

- [ ] Établir le repos après chauffe et rejouer au moins trois lots identiques de cycles, puis une fenêtre de repos. Priorité : historique long avec images/vidéos/épingles ; import, annulation/retry/fermeture Soundboard et Memeboard ; connexions/déconnexions vocales, lectures répétées, vidéo/partage/PiP ; caméra selon les capacités du binaire. Tracer aussi changement de salon et changement de compte dans les profils de test. Rejouer `check-gpui-atlas-stall.py` pour les transferts GPU.
- [ ] Mesurer RSS et, si accessible, PSS ; VRAM/GTT **du processus** à partir des compteurs DRM, pas ceux de toute la carte ; CPU, temps de réponse, cadence, threads, descripteurs, processus enfants et taille des répertoires temporaires. Capturer les valeurs par phase et en fin de repos. Ne pas confondre pic historique RSS, cache borné ou mémoire retenue par l'allocateur avec une fuite. Noter les métriques indisponibles plutôt que leur attribuer zéro.
- [ ] Faire ensuite un essai prolongé en environnement isolé (cible initiale : 2 h). Si un problème ne se manifeste qu'après plusieurs heures ou sur GPU réel, indiquer quelle durée et quel matériel restent à valider ; ne pas généraliser les résultats du rendu logiciel. Un relevé ponctuel ne vaut pas preuve d'absence de fuite.

## 3 — Revue ciblée, correctifs et optimisations

**Point de reprise — 18 novembre 2026.** Les cas de rétention des imports
reproduits par la revue sont corrigés : sortie pendant la préparation,
échec de promotion ou de sonde locale, et suppression temporairement
refusée (simulée sous Linux). Dernier build vérifié : **07:57:24**
(`368453704785…`), **388 tests Rust réussis, 5 ignorés, 8 scénarios d’import
sur 8**. La suite graphique intégrée complète et les quatre scénarios de
fermeture sont verts sur le build précédent de **07:19:42** (`f63fb262…`) ;
ils n'ont pas été rejoués après la retouche du chemin d'erreur de sonde.
Voir `docs/validation-qualite-gpui.md` pour les commandes et les journaux.
Restent hors preuve : Windows natif, fermeture pendant un téléchargement
URL en cours, endurance en lecture vidéo et VRAM sur GPU réel. L'audit de
la suite est dans `docs/audit-tests-gpui.md` ; le test anglais de Disposition
est raccourci et mesuré (§5.1), les autres propositions restent à part.

- [ ] Examiner les propriétaires et les sorties des ressources : `ui/mod.rs`, `image_cache.rs`, `ui/shares.rs`/`ui/popout.rs` (images/GPU et fermeture) ; `voice.rs`, `media.rs`, `camera.rs` (pistes, capture, buffers et tâches) ; `imports.rs`, `ytdlp.rs`, `ui/board_import.rs` (annulations, sous-processus et fichiers). Chercher accumulations après fermeture, allocations et copies évitables par image, calculs répétés sur le fil UI et états dupliqués. Relever les observations avec `fichier:ligne` et un scénario, puis prioriser par impact et confiance.
- [ ] Pour chaque problème confirmé, ajouter un test ciblé, corriger la cause et rejouer la mesure. Scénarios à ne pas manquer : réponse tardive après changement de compte/salon, média remplacé ou fenêtre fermée pendant un décodage, erreur de capture/périphérique perdu, fermeture des popouts après flux, annulation d'import avec sous-processus/fichier partiel. Pas de changements de rendu, qualité ou fonctionnalités déguisés en gains de performance.
- [ ] Lancer une revue finale des diffs et un build combiné ; rejouer les contrôles de référence. Livrer un rapport avec mesures avant/après, correctifs, limites de preuve et points restant à vérifier. Critères : pas de régression fonctionnelle confirmée, pas de nouvelle alerte compilateur dans nos crates, pas de ressources orphelines après les scénarios couverts, et pas de hausse inexpliquée et reproductible à chaque cycle.
