# Mesures de ressources GPUI — passe isolée du 18 novembre 2026

> Première passe de mesure **effective** sur la référence figée du 17 novembre
> 23:29:18. Elle ne corrige aucune source produit et ne remplace ni le protocole
> final ni le soak de 2 h. Rendu Xvfb + Lavapipe uniquement.

## 1. Provenance et conditions

| Élément | Valeur |
|---|---|
| Branche / `HEAD` | `feat/gpui-interface` / `de90e1cb32d0e28e28963cae3bbc388130a5c9cb` |
| Arbre | 243 entrées `git status --porcelain` au départ (les 2 entrées de plus que la référence sont `docs/audit-ressources-gpui.md` et `docs/audit-tests-gpui.md` ; aucune source des crates n'a changé) ; le pilote non suivi porte le compte à 244 pendant son exécution |
| Binaire | `src-tauri/target/debug/sion-gpui`, **17 nov. 2026 23:29:18**, 298 385 960 o, sha256 `42a369c2d54dadf8bf70595980478bd1ed717e2b898056d72b2f9d3097bebfe6` |
| Module vidéo chargé | `src-tauri/target/debug/sion-gpui-libs/libsion_video.so`, 2 326 432 o, sha256 `87ec29ca16883d0d5c3f0361081b80c106e9d90ccc1389f7573537303a726d60` |
| Outillage | rustc/cargo 1.98.1, Xvfb + Lavapipe (`LP_NUM_THREADS=1`), noyau 7.2.9-1-MANJARO, Python 3.14.9 |
| Limites | `systemd-run --user --scope` : `CPUQuota=400%`, `MemoryHigh=6G`, `MemoryMax=12G`, `IOWeight=10`, `nice 15` |
| Reconstruction | **aucune** : aucun `.rs` de `sion-gpui`, `sion-video` ou `sion-matrix` n'était plus récent que le binaire ; les deux empreintes ci-dessus sont identiques avant et après la passe |

L'empreinte du module est celle du fichier **réellement mappé** par le processus
pendant la lecture (relevé dans `/proc/<pid>/maps`), pas seulement celle du
disque. Le module n'est pas mappé dans le scénario partage, qui injecte des
frames sans décodage `sion-video` ; c'est noté comme tel.

## 2. Pilote et protocole

Pilote versionné : `build-scripts/measure-gpui-resources.py` (nouveau fichier de
mesure uniquement). Il réutilise `feedback.Fixture` et `ui.run_scenario` du
harnais, ne parle ni réseau ni compte, et n'échantillonne que le PID lancé par
le test et ses descendants. `vram_bytes`/`gtt_bytes` restent `null` quand le
noyau ne les expose pas ; ils ne sont jamais convertis en 0.

```bash
SCAN=sion-gpui/artifacts/qualite-2026-11-18
python3 build-scripts/run-gpui-headless.py -- \
  python3 build-scripts/measure-gpui-resources.py \
  --out "$SCAN/s3" --scenarios inline --warmup 3 --lots 3 --cycles-per-lot 3 --rest 60
python3 build-scripts/run-gpui-headless.py -- \
  python3 build-scripts/measure-gpui-resources.py \
  --out "$SCAN/s1" --scenarios share --warmup 3 --lots 3 --cycles-per-lot 3 --rest 60
python3 build-scripts/run-gpui-headless.py -- \
  python3 build-scripts/measure-gpui-resources.py \
  --out "$SCAN/s4" --scenarios close-import
```

**Raccourci par rapport au protocole final, explicitement assumé :**

- 3 cycles de chauffe + **3 lots de 3 cycles** (12 cycles) au lieu de 10 cycles
  par lot pour S1/S3. Le protocole final reste 10 cycles par lot.
- Repos de **60 s** au lieu de 10 min (passe courte) ou 15–30 min (avant soak).
- S3 ne rejoue pas le changement de salon un cycle sur deux : chaque cycle est
  ouverture → lecture → fermeture. Ce raccourci réduit la couverture, pas la
  validité des checkpoints threads/FD montrés ici.
- Aucun soak de 2 h n'a été lancé.

Chaque cycle S3 attend un vrai effet : `frame` natif présent,
`player_id == frame_player`, et `position` qui progresse de plus de 80 ms entre
deux lectures. Chaque cycle S1 attend les fenêtres réelles (`windows == 2` puis
`3`), un flux non nul, puis `streams == 0` et `windows == 1` après `remove`.

Les quatre sorties de processus (S3, S1 et les deux conditions S4) sont des
**Ctrl+Q propres, code 0** : `run_scenario` n'a levé ni `TimeoutExpired` ni arrêt
de secours SIGTERM. Pour S4, `returncode` et `exit_path` sont enregistrés dans
`close-import.json`.

## 3. S0 — fumée étroite

| Contrôle | Code | Observation | Journal |
|---|---|---|---|
| `check-gpui-inline-video.py` | 0 | lecture dans le message, frames qui changent, pause/seek, plein écran, mini, changement de salon, fermeture | `s0-inline.log`, rapport `s0/inline-video-report.json` |
| `check-gpui-atlas-stall.py` | 0 | 3 lots × 2000 frames, `pending_uploads == 1`, 3,52 MiB en attente, image finale peinte | `s0-atlas.log`, rapport `s0/atlas-report.json` |

Aucun `[panic]` dans les deux journaux. Ce sont deux contrôles ciblés, pas la
suite entière ; ils prouvent que les chemins exercés fonctionnent avant les
mesures, pas l'absence de fuite. Durée S0 non instrumentée séparément.

## 4. S3 — cycles de lecture dans le même processus

12 cycles, 43 échantillons, **118,5 s** du premier au dernier échantillon.
Médianes par phase (RSS/PSS en MiB, arbre du processus) :

| Phase | n | RSS médian | PSS médian | FD | Threads | Décodeur présent |
|---|---:|---:|---:|---|---|---|
| base | 1 | 238,0 | 144,9 | 34 | 26 | non |
| chauffe | 9 | 249,9 | 153,9 | 34–36 | 26–28 | 3/3 lectures |
| lot 1 | 9 | 252,5 | 156,5 | 34–36 | 26–28 | 3/3 lectures |
| lot 2 | 9 | 253,8 | 157,8 | 34–36 | 26–28 | 3/3 lectures |
| lot 3 | 9 | 253,8 | 157,8 | 34–36 | 26–28 | 3/3 lectures |
| repos 60 s | 6 | 252,9 | 156,9 | 34–35 | 25 | non |

Le checkpoint propre après fermeture (`inline/closed+2s`) est stable :
249,4 → 249,8 → 249,9 → 252,3 → 252,5 → 252,5 → 253,6 → 253,8 → 253,8 →
253,8 → 253,8 → 253,9 MiB sur les 12 cycles. Entre le premier checkpoint fermé
et le plateau, la croissance est d'environ **4,5 MiB**, puis elle s'arrête ; elle
n'est pas monotone sur les trois lots (lot 2 et lot 3 ont la même médiane). Le
repos redescend à 252,9 MiB.

Threads/FD : `sion-video-nati` (comm tronquée à 15 caractères) est présent dans
les 12 échantillons de lecture, et **absent des 24 échantillons +1 s/+2 s après
fermeture**. Les threads passent de 26 (base) à 28 (lecture), puis 26 après
fermeture et 25 au repos ; les FD restent dans 34–36. Aucun thread de décodage
résiduel au-delà d'une seconde : pour ce chemin, P3 est un coût transitoire, pas
une fuite retenue. Le CPU médian est d'environ 60 % d'un cœur pendant les cycles
et 20 % au repos (rendu logiciel, quota 400 %). Le pilote S3 attend un `frame`
natif et une `position` qui progresse ; la preuve pixel que les trames changent
vient de S0 (`check-gpui-inline-video.py`, même fixture), pas d'une capture à
chaque cycle.

Module vidéo mappé pendant la lecture : chemin et sha256 identiques au disque
(`87ec29ca…`). `drm_clients = 0` sous Lavapipe : **VRAM et GTT non mesurables
(`null`), pas 0**. Aucun processus enfant, aucun PID étranger dans l'arbre.

## 5. S1 — partage/PiP (marge disponible)

12 cycles, 79 échantillons, **119,3 s**. Le popout ajoute environ 12–14 MiB et
le PiP environ 2 MiB, puis `remove` les libère. Checkpoint propre après
`remove` (fenêtres fermées) : 280,6 → 292,5 → 295,4 → 296,6 → 297,1 → 297,5 →
297,8 → 297,8 → 297,9 → 298,0 → 298,0 → 298,0 MiB. La progression se stabilise
dès le 6e cycle ; les médianes par lot sont 297,1 / 297,8 / 298,0 MiB
(PSS 203,4 / 204,1 / 204,2), soit +0,9 MiB entre lot 1 et lot 3, et le repos
reste à 298,0 / 204,3 MiB.

| Phase | n | RSS médian | PSS médian | FD | Threads |
|---|---:|---:|---:|---|---|
| base | 1 | 246,6 | 153,0 | 35 | 26 |
| chauffe | 18 | 294,2 | 200,5 | 34–35 | 26–30 |
| lot 1 | 18 | 303,0 | 209,2 | 34–35 | 26–30 |
| lot 2 | 18 | 304,1 | 210,4 | 34–35 | 26–30 |
| lot 3 | 18 | 304,4 | 210,6 | 34–35 | 26–30 |
| repos 60 s | 6 | 298,0 | 204,3 | 34 | 25 |

Les assertions du fixture sur les clés/textures du popout et du PiP passent à
chaque cycle (`keys <= ouvertes + 2`). Le rapport final après `join` donne
`windows = 1`, `streams = 1`, `main.keys = 351`, `main.textures = 3`,
`popout = null`, `pip = null`. `main.keys` n'a pas de valeur de base dans cette
passe : il est cité comme observation, pas comme preuve de fuite ou de
non-fuite. Aucun thread `sion-video-native` (le fixture partage n'utilise pas le
décodeur) ; VRAM/GTT `null`, aucun enfant.

## 6. S4 — fermeture avec import stagé (P1)

Deux conditions identiques, même fixture `parity-import-sound`, même source
stagée, aucune publication. La seule différence est la fermeture de la modale
avant la sortie.

| Condition | Sortie | `source-preview.wav` après fermeture | Après sortie : `cache/imports` | Profil complet |
|---|---|---|---:|---:|
| Fermer la modale (Échap) puis quitter | Ctrl+Q, code 0 | absent | 0 fichier / 0 o | 11 142 o |
| Quitter avec la modale ouverte | Ctrl+Q, code 0 | non applicable | **1 fichier / 400 044 o** | 412 683 o |

Source stagée dans les deux cas : `source-preview.wav`, 400 044 o, WAV de 25 s
(copied evidence `s4/leave-open-leftover/source-preview.wav`, sha256
`81b0c705c1c7e1f651bd19bd401a123512921bdb8c71ec10fea8ef6d65b2525c`). Les deux
processus sont sortis par **Ctrl+Q** (`returncode 0`), sans terminate de secours
et sans `[panic]`. Durées : 3,1 s et 2,25 s.

**P1 est donc prouvé sur ce chemin** : quitter avec la modale d'import ouverte
laisse la copie stagée dans `cache/imports`. Fermer d'abord la modale la
supprime (le chemin `UiAction::Close` dispatch `DiscardImport`). Ce n'est pas
une publication : aucun événement Matrix n'est envoyé.

### 6 bis. S4 après correction de P1 — 18 novembre 01:44

Même fixture et même protocole, binaire corrigé
`283a4533cabc0c37c9f63b30f1455a52d13dd2477ad8d34218605c853406ed52`
(01:44:56, même empreinte que la passe de 01:26:49). Le harnais ajoute deux
garanties avant la sortie : une sentinelle
`cache/imports/sentinelle-autre-job.bin` (32 o, nom qu'aucun import courant ne
possède) et un original utilisateur `drafts/original-sentinelle.wav` hors du
dossier. Deux conditions supplémentaires préparent le clip
(`prepare-import`) : son (`preview-clip.ogg`) et mème (`preview-clip.mp4` +
`preview-clip_apercu.webp`).

| Condition | Sortie | `cache/imports` après sortie |
|---|---|---|
| Fermer la modale (Échap) puis quitter | Ctrl+Q, code 0 | sentinelle seule (32 o) |
| Quitter avec la modale ouverte | Ctrl+Q, code 0 | **sentinelle seule (32 o)** ; avant : + `source-preview.wav` 400 044 o |
| Quitter avec le clip son préparé | Ctrl+Q, code 0 | **sentinelle seule** ; avant : + `source-preview.wav` + `preview-clip.ogg` |
| Quitter avec le clip mème + vignette | Ctrl+Q, code 0 | **sentinelle seule** ; avant : + `source-preview.mp4`, `preview-clip.mp4`, `preview-clip_apercu.webp` |

Sentinelle et original sont identiques avant/après dans les huit passes :
sha256 `47994de18a8a2d6af4ff86ceda7601936d602e6b76833180177bc6cc388dc0d3`
et `256648378cb2abfa2a56ef0d0d5c404b931581eda0bbc62670857c5da547a0aa`.
Aucun `[panic]`, aucune sortie par signal ; durées 2,2–3,0 s. JSON et logs :
`s4-p1-avant/` et `s4-p1-apres/` sous
`sion-gpui/artifacts/qualite-2026-11-18/`. Reproduction :

```bash
python3 build-scripts/run-gpui-headless.py -- \
  python3 build-scripts/measure-gpui-resources.py \
  --out sion-gpui/artifacts/qualite-2026-11-18/s4-p1-apres --scenarios close-import
```

**Limite de cette passe** : le chemin « gestionnaire de fenêtre » a été tenté
avec `--quit-path window-manager` (`xdotool windowquit`, donc WM_DELETE_WINDOW,
jamais un kill). Sous Xvfb sans gestionnaire de fenêtre, l'application ignore le
message : le harnais expire et arrête le processus par SIGTERM
(`returncode -15`, `s4-p1-apres-wm/`). Ce chemin n'est donc **pas prouvé
graphiquement** ; il partage le même `Drop` que Ctrl+Q (la fermeture de fenêtre
retire la vue, puis `App::shutdown` vide les fenêtres et appelle
`SionApp::drop`), vérifié par lecture du code GPUI vendoré. Le test refuse une
sortie par signal : `completed` exige `returncode == 0`.

Profils exacts de cette passe (éphémères, sous le scratch Hermes) :
`.../sion-gpui-preview-b78b7c9c-ec7a-4b7e-9b1d-f11843e0e606` pour
`close-modal`, `.../sion-gpui-preview-17bc3647-b46d-4ef4-a9a4-42ce5fce7d62`
pour `leave-open`. Reproduction de l'inventaire :

```bash
profile=/home/flamme/.hermes/cache/scratch/sion-gpui-preview-17bc3647-b46d-4ef4-a9a4-42ce5fce7d62
find "$profile/cache/imports" -maxdepth 1 -type f -printf '%s %p\n'
# 400044 .../cache/imports/source-preview.wav
```

**Ce que la fixture reproduit réellement :** en mode preview,
`pick-import-file` n'ouvre pas de sélecteur de fichiers et ne lit pas un fichier
utilisateur ; `board_import.rs` (`preview_import`, branche `choose`) synthétise
un WAV de 25 s et l'écrit dans `cache/imports/source-preview.wav`, puis remplit
le brouillon. La fixture exerce donc le staging, l'état de l'overlay et le
`Drop` de l'application — pas le choix d'un vrai fichier, ni la préparation du
clip/vignette (`prepare`), ni la publication. Le profil est jetable
(`sion-gpui-preview-*` sous `~/.hermes/cache/scratch`) et reste sur disque après
la sortie, ce qui permet l'inventaire.

## 7. Lecture des résultats et limites

- **Acquis** : S0 (inline, atlas) vert ; S3 et S1 exécutés jusqu'au bout dans un
  seul processus chacun, avec 12 cycles et 60 s de repos ; S4 tranche net entre
  fermeture propre et sortie avec modale ouverte. Aucun test n'a été sauté :
  2/2 contrôles S0, 12/12 cycles S3, 12/12 cycles S1, 2/2 conditions S4.
- **Pas de croissance linéaire détectée** sur ces fenêtres courtes : après le
  remplissage initial des caches/allocateur, les checkpoints propres sont plats
  (S3 ≈ 253,8 MiB, S1 ≈ 298,0 MiB) et le repos ne remonte pas. Cela ne vaut pas
  preuve d'absence de fuite : la fenêtre est de ~2 min par scénario.
- **P3** : le thread `sion-video-native` disparaît en ≤ 1 s après fermeture sur
  les 12 cycles ; aucun résidu à +2 s. Le coût est transitoire dans ce fixture.
- **P1** : confirmé (400 044 o laissés). Aucune correction produit n'a été
  faite dans cette passe, conformément à la consigne.
- **Non mesurable** : VRAM/GTT du processus (`drm_clients = 0`, `null`), GPU
  réel, Wayland, portail de capture, caméra, compte Matrix réel, publication.
  Le rendu est logiciel ; les valeurs CPU/RSS ne sont pas transposables telles
  quelles à un GPU réel.
- **Raccourcis** : 3 cycles par lot au lieu de 10, repos 60 s au lieu de 10 min,
  pas de changement de salon dans S3, pas de soak 2 h. Une pente lente sur
  plusieurs heures ne serait pas vue ici.

## 8. Prochaine mesure

1. Rejouer S3 et S1 avec **10 cycles par lot**, changement de salon un cycle sur
   deux pour S3, et repos de 10 min ; deux passes pour distinguer allocateur et
   tendance.
2. Ajouter S2 (images, 5 cycles de scroll par lot) avec `preview-images.json`.
3. Refaire S4 après correction de P1, avec la même fixture et la même condition
   « quitter avec la modale ouverte » ; vérifier `cache/imports` vide.
4. Refaire la passe sur GPU réel et, si disponible, lire la VRAM par client DRM
   du processus (jamais `system_cards`).
5. Envisager le soak de 2 h seulement après validation de ce pilote et des
   points ci-dessus.

## 9. Reproduction et orphelins

```bash
cd /home/flamme/dev/Sion_Client
# S3
systemd-run --user --scope --quiet -p CPUQuota=400% -p MemoryHigh=6G \
  -p MemoryMax=12G -p IOWeight=10 nice -n 15 \
  python3 build-scripts/run-gpui-headless.py -- \
  python3 build-scripts/measure-gpui-resources.py \
  --out sion-gpui/artifacts/qualite-2026-11-18/s3 \
  --scenarios inline --warmup 3 --lots 3 --cycles-per-lot 3 --rest 60
# S1
#   même commande avec --out .../s1 --scenarios share
# S4
#   même commande avec --out .../s4 --scenarios close-import
```

Aucun processus `sion-gpui --preview` ne survit à la passe ; aucun `yt-dlp`,
`chat-video-ytdlp.py` ou enfant de test n'a été observé (`children = 0` à tous
les échantillons). Le `sleep 60` PID 1472674 présent pendant la passe appartient
à `devwazo/scripts/console-beat.sh` (parent 10181), pas à ce test. L'instance
utilisateur PID 460925 n'a jamais été ciblée. Les profils d'aperçu restent sous
`~/.hermes/cache/scratch/` (le profil `leave-open` contient la preuve P1) ; ils
sont éphémères et peuvent être purgés après copie de l'artefact.

Artefacts : `sion-gpui/artifacts/qualite-2026-11-18/` — `provenance.txt`,
`s0*.log`, `s0/*.json`, `s3/inline/metrics.jsonl`, `s3-inline-analysis.json`,
`s3/final-inline-interactions.json`, `s1/share/metrics.jsonl`,
`s1-share-analysis.json`, `s1/final-share-report.json`,
`s4/close-import-*/close-import.json`, `s4/leave-open-leftover/`,
`synthese-mesures.json`, `analyze_metrics.py`. Deux logs préexistants
(`albums-fixed.log`, `colored-buttons-fixed.log`, 00:39–00:40) se trouvaient
déjà dans ce répertoire et ne font pas partie de cette passe.

## 10. Passe post-correctif du 18 novembre 2026 — S3/S1 10×3×10 et S2 court

> Deuxième passe sur le **binaire corrigé** `283a4533…` (18 nov. 01:44:56),
> après la référence `42a369c2…` du 17 nov. 23:29:18. Elle rejoue S3 et S1 avec
> 10 cycles par lot et 600 s de repos, puis valide S2 (cache d'images) sur un
> test court. **Le soak de 2 h n'a pas été lancé** dans cette passe ; son
> protocole est en §10.6 et il a été exécuté ensuite (résultats en §11).
> Rendu Xvfb + Lavapipe uniquement.

### 10.1 Provenance et conditions

| Élément | Valeur |
|---|---|
| Branche / `HEAD` | `feat/gpui-interface` / `de90e1cb32d0e28e28963cae3bbc388130a5c9cb` |
| Arbre | **245** entrées `git status --porcelain`, empreinte `4fa94c12…`, identique aux trois départs (02:25, 02:38, 02:54). Le pilote de mesure non suivi est déjà compté ; aucune source produit n'a été modifiée par cette passe. |
| Binaire | `src-tauri/target/debug/sion-gpui`, **18 nov. 2026 01:44:56**, 298 412 904 o, sha256 `283a4533cabc0c37c9f63b30f1455a52d13dd2477ad8d34218605c853406ed52` — inchangé avant/après |
| Module vidéo sur disque | `src-tauri/target/debug/sion-gpui-libs/libsion_video.so`, 2 274 176 o, sha256 `720e4337aa1e7bc4645c1116d412d2bebab1729d5e9f141edc41986ac50b9227` |
| Module réellement mappé | S3 : même chemin, même sha `720e4337…` (relevé dans `/proc/<pid>/maps` dès la première lecture) ; S1 et S2 : **non mappé** (frames injectées / miniatures servies en HTTP local), pas « absent » |
| Outillage | rustc/cargo 1.98.1, Xvfb + Lavapipe (`LP_NUM_THREADS=1`), noyau 7.2.9-1-MANJARO, Python 3.14.9 |
| Limites | `systemd-run --user --scope` : `CPUQuota=400%`, `MemoryHigh=6G`, `MemoryMax=12G`, `IOWeight=10`, `nice 15` |
| Reconstruction | **aucune** ; binaire et module identiques avant/après la passe |

Commandes exactes (une seule instance graphique à la fois, en série) :

```bash
SCAN=sion-gpui/artifacts/qualite-2026-11-18-postcorrectif
systemd-run --user --scope --quiet -p CPUQuota=400% -p MemoryHigh=6G \
  -p MemoryMax=12G -p IOWeight=10 nice -n 15 \
  python3 build-scripts/run-gpui-headless.py -- \
  python3 build-scripts/measure-gpui-resources.py \
  --out "$SCAN/s3" --scenarios inline --warmup 10 --lots 3 --cycles-per-lot 10 --rest 600
# S1 : --out "$SCAN/s1" --scenarios share
# S2 : --out "$SCAN/s2" --scenarios images --warmup 1 --lots 3 --cycles-per-lot 5 --rest 60
```

S3 et S1 sont **les séries de la première passe** (mêmes gestes, mêmes
assertions), avec les paramètres complets ; S2 est ajouté au même pilote. Le
pilote de partage réarme toujours un flux en fin de cycle : le repos est donc
**avec flux armé**, et le checkpoint propre est `share/removed` (§10.3).

### 10.2 S3 — cycles de lecture dans le même processus

40 cycles (10 chauffe + 3 × 10), **181 échantillons**, 600 s de repos. Sortie
**Ctrl+Q, code 0**, aucun `[panic]`, aucun enfant, aucun orphelin. Médianes par
phase (RSS/PSS en MiB, arbre du processus) :

| Phase | n | RSS | PSS | FD | Threads | Décodeur |
|---|---:|---:|---:|---|---|---|
| base | 1 | 237,5 | 144,7 | 34 | 26 | non |
| chauffe | 30 | 253,1 | 157,4 | 34–36 | 26–28 | 10/30 |
| lot 1 | 30 | 253,9 | 158,1 | 34–36 | 26–28 | 10/30 |
| lot 2 | 30 | 254,1 | 158,4 | 34–36 | 26–28 | 10/30 |
| lot 3 | 30 | 254,7 | 158,9 | 34–36 | 26–28 | 10/30 |
| repos 600 s | 60 | 254,1 | 158,4 | 34–35 | 25 | non |

Le `sion-video-nati` est présent dans **40/40** échantillons `playing` et absent
des **80** échantillons `closed+1s`/`closed+2s` ; les threads passent de 26 à 28
pendant la lecture, puis 26 après fermeture et 25 au repos. Les FD restent dans
34–36. CPU médian : 58,5–59,8 % d'un cœur pendant les cycles, 17,9 % au repos.
(Dans le tableau, « décodeur 10/30 » = les 10 échantillons `playing` du lot.)

Comparaison **checkpoint équivalent** `inline/closed+2s` (médianes par lot) :

| lot | passe 1 RSS/PSS | passe 2 RSS/PSS | Δ RSS/PSS |
|---|---|---|---|
| lot 1 | 252,5 / 156,5 | 252,9 / 157,1 | +0,4 / +0,6 |
| lot 2 | 253,8 / 157,8 | 253,6 / 157,8 | −0,2 / 0,0 |
| lot 3 | 253,8 / 157,8 | 253,6 / 157,8 | −0,2 / 0,0 |

Le pic `inline/playing` suit la même stabilité : 255,0/159,0 → 255,7/159,9
(lot 1), 256,6/160,6 → 256,4/160,6 (lots 2 et 3). Après la chauffe, les
checkpoints fermés restent dans 252,6–255,1 MiB sur les 40 cycles (les premiers
cycles de chauffe descendent encore à 249,1 MiB) ; la pente sur ces seuls
checkpoints est **0,77 MiB/min** (contre 5,37 sur les 12 cycles de la passe 1,
dont la montée initiale) : pas de tendance par lot, la valeur de lot 1 à lot 3
ne bouge pas. Le repos redescend à 254,1 MiB.

Durée : **3,77 s/cycle** (médiane, 40 cycles ; passe 1 : 3,82 s), soit 151,0 s
du premier au dernier `closed+2s` mesuré ; cycle complet entre deux `playing`
4,736 s. VRAM/GTT : `drm_clients = 0`, **`null`**, jamais 0.

### 10.3 S1 — partage/PiP (checkpoint propre et repos armé)

40 cycles, **301 échantillons**, 600 s de repos. Sortie **Ctrl+Q, code 0**,
aucun `[panic]`, aucun enfant. Le journal X11 contient trois lignes
`[ERROR] window not found` (et des WARN `calloop`) sur les fenêtres
popout/PiP transitoires ; la première passe en avait une pour 12 cycles. Ces
lignes n'ont pas empêché les assertions de cycle (ouverture popout/PiP,
`pip-back`, `remove`, `leave`, `join`), ni le rapport final.

| Phase | n | RSS | PSS | FD | Threads |
|---|---:|---:|---:|---|---|
| base | 1 | 251,0 | 157,6 | 35 | 26 |
| chauffe | 60 | 302,2 | 208,6 | 34–35 | 26–30 |
| lot 1 | 60 | 308,8 | 215,2 | 34–35 | 26–30 |
| lot 2 | 60 | 308,9 | 215,3 | 34–35 | 26–30 |
| lot 3 | 60 | 308,9 | 215,3 | 34–35 | 26–30 |
| repos 600 s | 60 | 302,5 | 209,0 | 34 | 25 |

Les médianes de phase incluent les pics popout/PiP ; le **checkpoint propre**
est `share/removed` (flux retiré, `windows = 1`, `streams = 0`) :

| lot | passe 1 RSS/PSS | passe 2 RSS/PSS | Δ RSS/PSS |
|---|---|---|---|
| lot 1 | 297,1 / 203,4 | 302,4 / 208,8 | +5,3 / +5,4 |
| lot 2 | 297,8 / 204,1 | 302,5 / 208,9 | +4,7 / +4,8 |
| lot 3 | 298,0 / 204,2 | 302,5 / 208,9 | +4,5 / +4,7 |

Le pic `share/pip` suit le même décalage : 312,1/218,3 → 317,4/223,8 (lot 1),
312,8/219,0 → 317,4/223,8 (lot 2), 312,9/219,1 → 317,4/223,8 (lot 3). Le
checkpoint `share/left` (après `leave`, avant `join`) donne exactement les
mêmes valeurs que `share/removed` dans cette fixture.

**Lecture du décalage.** La base elle-même passe de 246,6 à 251,0 MiB (+4,4) :
le partage ajoute 51,0 MiB dans la passe 1 et 51,5 MiB dans la passe 2. Le
niveau est donc plus haut d'environ 4,5 MiB **dès la base**, et l'incrément dû
au partage/PiP est inchangé. La cause de ce décalage de niveau n'est pas
établie (binaire corrigé `283a4533…` contre `42a369c2…`, ou état de base du
scénario) ; ce n'est **pas** une croissance par lot : la trajectoire des
`removed` atteint 302,5 MiB vers le 16e–17e cycle puis reste plate sur les 24
cycles suivants (pente 1,49 MiB/min sur les 40 checkpoints, contre 11,35 sur
les 12 de la passe 1). Le repos armé reste à 302,5/209,0.

**Repos avec flux armé.** Le pilote fait `join` + 8 frames + attente
`streams >= 1` à la fin de chaque cycle ; le rapport final copié après le repos
donne `windows = 1`, `streams = 1`, `popout = null`, `pip = null`,
`pip_open = false`, `main.keys = 351`, `main.textures = 3`,
`pending = 0`. Les 60 échantillons `share/rest` sont donc **avec flux armé** ;
ils ne doivent pas être lus comme un checkpoint propre. Le checkpoint propre
reste `share/removed`. Aucune commande supplémentaire n'a été ajoutée pour
cette preuve : le pilote copie le `preview-share-report.json` existant après
le repos.

Durée : **3,15 s/cycle** `frames` → `left` (médiane, 40 cycles ; passe 1 :
3,54 s), 126,8 s mesurés ; cycle complet entre deux `frames` **4,425 s**
(passe 1 : 4,89 s), 173,2 s pour 40 cycles. VRAM/GTT `null` ; module vidéo non
mappé (le fixture injecte les frames).

### 10.4 S2 — validation du cache d'images (test court)

Pilote étendu : serveur HTTP local `127.0.0.1` éphémère, même image locale que
`check-gpui-images.py` (`public/branding/demarrage-desktop.webp`, 1280×720,
52 692 o), **1600 entrées** de memeboard. 16 cycles (1 chauffe + 3 lots × 5),
**24 échantillons**, 60 s de repos. Chaque cycle : 128 crans de molette vers le
bas sur le panneau, attente d'au moins une nouvelle carte peinte et d'au moins
un GET, 2 s de stabilisation, captures avant/après ; retour en haut par 6 × 100
crans. Le diff pixel par cycle n'est pas asserté (la même vignette est répétée
sur les cartes) ; il est enregistré et `max(diffs) >= 0,02` est vérifié sur la
passe. Le protocole exact est dans `s2/protocole.txt`.

| lot | GET médians | `loaded` médian | cache médian | carte max médiane | diff pixel médian |
|---|---:|---:|---:|---:|---:|
| 1 | 85 | 85 | 11,21 MiB | 77 | 0,040 |
| 2 | 167 | 167 | 22,75 MiB | 159 | 0,060 |
| 3 | 245 | **232** | **31,88 MiB** | 237 | 0,000 |

Bilan : **13 GET** au départ, **304 GET** à la fin, **277 URL uniques**,
**27 rechargements** au retour en haut ; `loaded = 232`, `cache_bytes =
33 435 648` sur une limite de `33 554 432` (31,88/32 MiB) ; **éviction
observée** (`304 > 232`) et les 27 requêtes répétées correspondent aux images
évincées les plus anciennes, rechargées quand la liste revient en haut. Les
captures le montrent : `images-cycle-00-avant.png` affiche les cartes 0–5
(WATER SPRAY, UnTitre, Image 2/3), `images-cycle-00-apres.png` les cartes
18–23, et `images-retour-haut.png` retrouve les cartes 0–5. Le diff pixel est
élevé sur les premiers écrans (0,1065 / 0,1091) puis peut tomber à 0,0003
lorsque seules des cartes « Image N » à vignette identique sont visibles : la
preuve de défilement est l'index de carte maximal (5 → 269) et les GET, pas le
diff pixel seul.

Mémoire : RSS 320,8 MiB / PSS 213,4 à la base, montée pendant le remplissage
(jusqu'à 390,6 MiB en fin de lot 3), puis **391,8/284,4 au retour en haut** et
**392,0/284,4 au repos** (FD 34, threads 29 → 25). La hausse suit le cache
borné et se stabilise ; le RSS n'est pas égal aux 31,88 MiB du cache (copies
GPUI/llvmpipe comprises), et cette passe courte ne prouve pas à elle seule
l'absence de fuite hors cache.

Deux essais de mise au point sont conservés, sans conclusion mémoire :
`s2-echec-32crans` (8 cycles, 83 GET, 11,46 MiB, arrêt sur
`defilement sans nouvelles cartes` : la cible +8 cartes était trop stricte) et
`s2-echec-128crans-pixel` (3 cycles, 65 GET, 8,81 MiB, arrêt sur diff pixel
0,0006 : vignettes identiques). Ils documentent le passage à 5 cycles par lot
et la règle pixel de la passe retenue.

### 10.5 Comparaison, limites et vérifications

- **S3** : checkpoints équivalents à la première passe, écarts −0,2 à +0,4 MiB
  RSS, −0,2 à +0,6 MiB PSS ; durée 3,77 s contre 3,82 s. Le thread décodeur
  reste transitoire (40/40 lectures, 0/80 après fermeture). Pas de croissance
  par lot.
- **S1** : décalage de niveau de +4,5 à +5,3 MiB sur `removed` et +4,5 à
  +5,5 MiB sur `pip`, présent dès la base (+4,4) et plat sur les trois lots ;
  l'incrément partage/PiP est inchangé. Durée 3,15 s contre 3,54 s. C'est une
  observation à qualifier sur GPU réel/autre binaire, pas une fuite par cycle.
- **S2** : le cache est bien borné à 32 MiB / 256 entrées ; l'éviction et le
  rechargement sont prouvés par les compteurs et les captures. Test court
  (16 cycles), pas une endurance.
- **Sorties** : les trois passes retenues (S3, S1, S2) finissent par Ctrl+Q
  code 0, sans `[panic]`, sans enfant ni orphelin ; l'instance utilisateur PID
  460925 n'a pas été touchée. Le log X11 `Found no xinput mouse pointers` et
  les WARN `calloop` sont ceux de l'environnement Xvfb, pas des erreurs
  produit.
- **Limites** : rendu logiciel, pas de GPU réel, Wayland, caméra ni compte
  Matrix réel ; VRAM/GTT `null` ; pas de soak 2 h ; S2 court et fixture
  répétitive. Les valeurs ne sont pas transposables telles quelles à un GPU
  réel.
- **Note de lecture de la passe 1** : dans son tableau §4, les valeurs lot 2 et
  lot 3 « 253,8 » sont les médianes du checkpoint `inline/closed+2s`, pas les
  médianes de phase (le JSON brut donne 254,8 pour le lot 2 et 253,9 pour le
  lot 3 en médiane de phase). La comparaison ci-dessus utilise bien les
  checkpoints équivalents ; la note corrige l'étiquette, pas la mesure.

### 10.6 Protocole du soak 2 h (lancé le 18 novembre — résultats §11)

Un **seul processus** à la fois, sur S1 partage/PiP (le chemin le plus complet :
flux + popout + PiP). Durée réelle mesurée : 4,425 s par cycle complet
`frames` → `frames`. Pour 2 h de cycles : `7200 / (10 × 4,425) = 162,7`, donc
**163 lots de 10 cycles** = 1630 cycles ≈ 2 h 00 min 13 s, plus 10 cycles de
chauffe et 600 s de repos.

```bash
OUT=sion-gpui/artifacts/qualite-2026-11-18-postcorrectif/soak-s1-2h
systemd-run --user --scope --quiet -p CPUQuota=400% -p MemoryHigh=6G \
  -p MemoryMax=12G -p IOWeight=10 nice -n 15 \
  python3 build-scripts/run-gpui-headless.py -- \
  python3 build-scripts/measure-gpui-resources.py \
  --out "$OUT" --scenarios share --warmup 10 --lots 163 --cycles-per-lot 10 --rest 600
```

Variante S3 (lecture) : 4,736 s par cycle → **152 lots** de 10 cycles
(1520 cycles ≈ 2 h 00 min), même chauffe et même repos :

```bash
OUT=sion-gpui/artifacts/qualite-2026-11-18-postcorrectif/soak-s3-2h
systemd-run --user --scope --quiet -p CPUQuota=400% -p MemoryHigh=6G \
  -p MemoryMax=12G -p IOWeight=10 nice -n 15 \
  python3 build-scripts/run-gpui-headless.py -- \
  python3 build-scripts/measure-gpui-resources.py \
  --out "$OUT" --scenarios inline --warmup 10 --lots 152 --cycles-per-lot 10 --rest 600
```

Ne pas lancer les deux en parallèle. Chaque invocation est un seul processus
applicatif ; `--rest 600` fournit la fenêtre de repos finale. Le pilote échantillonne
à chaque cycle et écrit `metrics.jsonl` en continu.

**Seuils d'arrêt** (médiane d'un lot de 10 cycles, pas un échantillon isolé) :

| Ressource | Référence mesurée | Arrêt si |
|---|---|---|
| RSS S1 | 302,5 MiB (checkpoint `removed`) | médiane de lot > 334,5 MiB (référence + 32) sur 3 lots consécutifs, ou > 450 MiB absolu |
| PSS S1 | 209,0 MiB | médiane de lot > 241 MiB sur 3 lots, ou > 330 MiB absolu |
| RSS S3 | 253,6 MiB (`closed+2s`) | médiane de lot > 285,6 MiB sur 3 lots, ou > 400 MiB absolu |
| PSS S3 | 157,8 MiB | médiane de lot > 190 MiB sur 3 lots, ou > 260 MiB absolu |
| FD | 34–36 | > 64 |
| Threads | 25–30 | > 64, ou thread `sion-video-nati` encore présent > 2 s après fermeture (S3) |
| Disque | profil S1 13 245 o (S3 371 488 o), `cache/imports` vide | croissance du profil > 100 MiB, `cache/imports` non vide, ou < 20 GiB libres |
| cgroup | plateau ~0,3 GiB | `memory.events high` ou `max` > 0, ou scope `MemoryHigh=6G` atteint |
| Erreur | aucune | tout `[panic]`/`panicked at`, code de sortie non nul (hors arrêt volontaire), ou enfant inattendu |

Suivi toutes les 10 min : dernière ligne de `metrics.jsonl`, RSS/threads du PID
(`ps -o rss=,nlwp= -p <pid>`), taille du profil (`du -sb`). Le pilote imprime
déjà un JSON par échantillon. Pour dépouiller un soak, agréger `metrics.jsonl`
par `phase` (`lot1`…`lot163`) avec un script dédié ; `analyze-postcorrectif.py`
ne connaît que `lot1`–`lot3` de la passe courte.

**Reprise.** L'état applicatif n'est pas reprenable : conserver
`metrics.jsonl`, `run.log`, `summary.json` et la dernière unité de scope ;
noter le dernier cycle et la raison de l'arrêt. Relancer un **nouveau**
processus dans `soak-s1-2h-reprise-1` avec la même commande, puis analyser les
segments séparément (médianes par lot) sans recoller les pentes à travers la
coupure. Si l'arrêt est un seuil de fuite ou une panique, ne pas reprendre
avant d'avoir identifié la cause ; si c'est une interruption externe (reboot,
session), reprendre et marquer le trou. Une sortie propre attendue est Ctrl+Q
code 0 après le repos ; le rapport final `streams = 1, windows = 1` est armé,
mais le checkpoint mémoire propre reste `share/removed`.

### 10.7 Artefacts de cette passe

`sion-gpui/artifacts/qualite-2026-11-18-postcorrectif/` :

- `s3/` : `provenance.json`, `commande.txt`, `run.log`, `inline/metrics.jsonl`
  (181 échantillons), `inline/summary.json`, `inline/parity-inline-video.log`
  et `.png` ;
- `s1/` : idem (301 échantillons), `share/final-share-report.json`,
  `share/parity-share-stream.log` ;
- `s2/` : `provenance.json`, `commande.txt`, `protocole.txt`, `run.log`,
  `images/metrics.jsonl` (24 échantillons), `images/images-summary.json`,
  16 paires de captures avant/après + `images-retour-haut.png` ;
- `s2-echec-32crans/` et `s2-echec-128crans-pixel/` : essais de mise au point
  conservés, sans conclusion mémoire ;
- `analyse-postcorrectif.json`, `analyze-postcorrectif.py`,
  `measure-gpui-resources.avant-s2.py` (copie du pilote avant l'ajout S2).

Aucun processus `sion-gpui --preview`, `measure-gpui-resources.py`,
`run-gpui-headless.py` ou Xvfb de cette passe ne survit ; les profils restent
sous `~/.hermes/cache/scratch/` et sont jetables. L'instance utilisateur PID
460925 n'a jamais été ciblée.

## 11. Soak 2 h — S1 partage/PiP dans un seul processus (18 novembre 2026)

> Essai prolongé demandé par `docs/plan-qualite-gpui.md` §2 : la charge S1 de
> la passe §10.3 (frames → popout → PiP → retrait → leave → join) rejouée en
> continu dans **un seul processus**, avec arrêt d'urgence borné et 10 min de
> repos final. Rendu Xvfb + Lavapipe uniquement ; **aucun rebuild**.

### 11.1 Provenance et conditions

| Élément | Valeur |
|---|---|
| Branche / `HEAD` | `feat/gpui-interface` / `de90e1cb32d0e28e28963cae3bbc388130a5c9cb` |
| Arbre | 245 entrées `git status --porcelain`, empreinte `4fa94c12…`, **identique au départ et à la fin** ; aucun fichier suivi ou non suivi (hors artefacts) modifié pendant le run (contrôle mtime ≥ 03:05) |
| Binaire | `src-tauri/target/debug/sion-gpui`, 18 nov. 01:44:56, 298 412 904 o, sha256 `283a4533cabc0c37c9f63b30f1455a52d13dd2477ad8d34218605c853406ed52` — inchangé après |
| Module vidéo | `libsion_video.so` sha `720e4337…` sur disque ; **non mappé** par le processus (`video_module = []`, fixture à frames injectées), pas « absent » |
| Outillage | Xvfb `:91` + Lavapipe (`LP_NUM_THREADS=1`), Python 3.14.9, noyau 7.2.9-1-MANJARO |
| Limites | `systemd-run --user --scope` : `CPUQuota=400%`, `MemoryHigh=6G`, `MemoryMax=12G`, `IOWeight=10`, `nice 15` |
| Enveloppe | `soak_guard.py` (scratch, copié dans les artefacts) : charge le pilote du dépôt sans le modifier, remplace `run_share` par une variante à durée réelle et ajoute la garde §10.6 |
| Commande | `run-gpui-headless.py -- python3 soak_guard.py --out …/soak-s1-2h --warmup 10 --lots 163 --cycles-per-lot 10 --rest 600 --active-seconds 7200` |

### 11.2 Validité de la session

- Départ 03:08:51, fin **05:39:47**, lanceur **code 0** (`SOAK_EXIT=0`) ;
  sortie propre **Ctrl+Q** (`OK parity-share-stream`, capture de démarrage de
  la fenêtre), aucun `[panic]`/`panicked at`, aucun enfant, aucun orphelin,
  aucun Xvfb résiduel.
- **Durée active réelle : 8 408,3 s = 2 h 20 min 08 s** (03:09:38 → 05:29:46),
  163 lots × 10 = **1 630 cycles** après 10 cycles de chauffe, puis
  **600 s de repos** (60 échantillons, 05:29:56 → 05:39:47).
- Le critère de durée réelle (7 200 s) est franchi vers le lot 143 ; le
  plancher de 163 lots du protocole §10.6 porte la fenêtre à 2 h 20. Aucune
  extrapolation : c'est le temps mesuré entre premier et dernier cycle.
- 9 901 échantillons de métriques + 903 relevés de garde, écrits en continu ;
  `guard_stop = null`.
- Au repos : `windows = 1`, `streams = 1`, `popout = null`, `pip_open = false`,
  `main.keys = 351`, `main.textures = 3`, `pending = 0` — **le flux est encore
  armé** ; le checkpoint propre reste `share/removed`.

### 11.3 Checkpoints par lot (médianes de 10 cycles)

| lot | RSS/PSS `removed` (MiB) | RSS `pip` | FD | threads | durée du lot |
|---|---|---|---|---|---|
| 1 | 301,7 / 208,2 | 316,6 | 34–35 | 26 | 45,4 s |
| 10 | 301,7 / 208,2 | 316,7 | 34–35 | 26 | 45,6 s |
| 25 | 301,8 / 208,2 | 316,7 | 35 | 26 | 45,4 s |
| 40 | 301,8 / 208,2 | 316,7 | 35 | 26 | 45,6 s |
| 50 | 301,1 / 207,6 | 316,1 | 35 | 26 | 45,8 s |
| 55 | 301,1 / 207,6 | 316,1 | 34–35 | 26 | 45,5 s |
| **56** | **324,5 / 230,9** | 339,4 | 35 | 26 | 45,3 s |
| 57 | 326,5 / 232,9 | 341,4 | 35 | 26 | 45,3 s |
| 58 | 328,3 / 234,7 | 343,2 | 34–35 | 26 | 45,5 s |
| 70 | 328,3 / 234,7 | 343,2 | 35 | 26 | 45,4 s |
| 90 | 324,9 / 230,3 | 346,7 | 34–35 | 26 | 45,2 s |
| 120 | 324,7 / 230,2 | 346,6 | 34–35 | 26 | 49,8 s |
| 140 | 324,7 / 230,2 | 346,6 | 35 | 26 | 62,3 s |
| 163 | 324,7 / 230,2 | 346,6 | 34–35 | 26 | 63,0 s |

Trajectoire : **plat à 301,8/208,2 sur les lots 1–55** (pente −0,015 MiB/min),
**marche unique de +27,2 MiB RSS / +27,1 MiB PSS aux lots 56–58** (≈ 38 min),
puis **plateau 324,7–328,3 / 230,2–234,7 sur les 105 lots restants** (pente
−0,045 MiB/min RSS, +0,042 sur `pip`). Quart initial 301,8 → quart final
324,7 : l'écart est cette marche, pas une croissance par lot. Le pic `pip`
passe de 316 à 346,7 MiB. La cause de la marche n'est pas établie
(allocateur/atlas X11 ?) ; un arrêt de 40 cycles (§10.3) ne pouvait pas la
voir. Aucun retour au repos, le flux restant armé.

### 11.4 Phases et ressources

| Phase | n | RSS | PSS | FD | Threads |
|---|---:|---:|---:|---|---|
| base | 1 | 250,0 | 156,7 | 35 | 26 |
| chauffe (`removed`) | 10 | 300,6 | 207,0 | 35 | 26 |
| actif `removed` | 1 630 | 324,7 (301,1–328,3) | 230,2 (207,6–234,7) | 34–35 | 26 |
| actif `pip` | 1 630 | 343,2 (316,1–346,7) | 249,7 (222,5–252,2) | 34–35 | 30 |
| actif `popout` | 1 630 | 340,9 (313,9–341,1) | 246,3 (220,4–247,5) | 34–35 | 28 |
| repos 600 s | 60 | 328,1 | 233,6 | 34 | 25 |

Le journal `[resources]` de l'application corrobore : `process_rss_bytes`
344 072 192 (328,1 MiB), pic 362 872 832 (346,1 MiB), `drm_clients: []`.
**VRAM/GTT : `null`** (aucun client DRM exposé par Lavapipe), jamais 0.

### 11.5 Cadence

Médiane **4,581 s/cycle** (4,42–8,635), 45,76 s par lot (44,9–70,2). Lots 1–95 :
4,54 s/cycle ; lots 96–163 : 6,13 s/cycle, et **tous** les segments du cycle
s'allongent également (frames→popout 1,02→1,32 s, pip-back→removed
0,37→0,57 s, y compris les pauses fixes), sans marche mémoire à ce moment
(elle est au lot 56). C'est un ralentissement du banc Xvfb/xdotool ou de
l'hôte, pas une régression applicative mesurée ; à rejouer sur GPU réel.

### 11.6 Disque, caches, cgroup

Profil : 8 917 → **136 814 o** (+128 Ko sur 2 h 30), `cache/imports` vide,
disque libre 184,4 GiB (seuil 20). cgroup : `memory.events` `high = 0`,
`max = 0`, aucun OOM ; `memory.peak` du scope 398 770 176 o (380,3 MiB,
inclut Python/Xvfb). Aucun processus enfant.

### 11.7 Seuils d'arrêt §10.6

| Ressource | Référence | Seuil | Observé (max) | Verdict |
|---|---|---|---|---|
| RSS `removed` (médiane de lot) | 302,5 | 334,5 sur 3 lots / 450 absolu | 328,3 / 346,7 | sous le seuil |
| PSS `removed` (médiane de lot) | 209,0 | 241 sur 3 lots / 330 absolu | 234,7 / 252,2 (`pip`) | sous le seuil |
| FD | 34–36 | 64 | 35 | sous le seuil |
| Threads | 25–30 | 64 | 30 | sous le seuil |
| Profil / imports | 13 Ko | +100 MiB / imports non vides | +128 Ko / 0 o | sous le seuil |
| Disque libre | 185 GiB | 20 GiB | 184,4 GiB | sous le seuil |
| cgroup `high`/`max` | 0 | > 0 | 0 / 0 | sous le seuil |
| Erreur | aucune | panic / code ≠ 0 | 0 panic, code 0 | conforme |

Garde testée avant le run (`selftest.json`) : 18 cas d'entrées contrôlées
(RSS/PSS absolus et par lot, FD/threads sur deux lectures, profil, disque,
imports, cgroup, panic) tous conformes ; arrêt borné sur un enfant factice
**SIGTERM en 0,1 s**, frère intact ; identité non vérifiée → **refus**, aucune
autre cible. La garde n'a signalé aucun dépassement pendant le soak.

### 11.8 Erreurs et lecture

0 `[panic]`/`panicked at`. 144 `window not found` X11 (0,088/cycle, contre
0,075/cycle sur la passe de 40 cycles) sur les fenêtres popout/PiP
transitoires, 1 `Found no xinput mouse pointers`, 494 WARN `calloop` : mêmes
bruits d'environnement, sans effet sur les cycles ni la sortie.

**Verdict** : sur 1 630 cycles et 2 h 20 de charge partage/PiP dans un seul
processus, aucune croissance par cycle après la marche unique du lot 56 ; FD,
threads, profil et cgroup restent bornés ; sortie propre code 0. La marche de
+27 MiB reste à qualifier (cause non établie) et le niveau est ~22–26 MiB
au-dessus du plateau de 40 cycles. Preuve limitée au rendu logiciel, sans GPU
réel, Wayland, caméra ni compte Matrix ; le soak S3 (lecture) n'a pas été
rejoué. Le flux est armé au repos : le checkpoint mémoire propre est
`share/removed`.

Artefacts (`sion-gpui/artifacts/qualite-2026-11-18-postcorrectif/soak-s1-2h/`) :
`provenance.json`, `execution.json`, `commande.txt`, `run.log`,
`share/metrics.jsonl` (9 901), `share/lots.jsonl` + `lots.csv` (163),
`share/summary.json`, `share/soak.json`, `share/final-share-report.json`,
capture et journaux, `guard-events.jsonl`, `analyse-soak.json`, `selftest.json`,
copies de `soak_guard.py` et `analyze-soak.py`. Aucun processus de ce run ne
survit ; l'instance utilisateur PID 460925 n'a jamais été ciblée.
