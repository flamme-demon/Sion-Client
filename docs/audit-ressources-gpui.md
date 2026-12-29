# Audit ciblé des ressources GPUI et scénarios de mesure reproductibles

> Revue statique du cycle de vie des ressources et préparation d'une passe de
> mesure isolée. **Aucune compilation, aucun lancement de l'application et
> aucune mesure nouvelle n'ont été exécutés dans cette passe.** Les chiffres
> cités sont soit des valeurs existantes datées, soit de l'arithmétique de
> taille ; ils ne sont pas présentés comme des résultats de cette revue.

Périmètre : remplacement et sortie des images/textures, fermeture et changement
de contexte de la capture/lecture/popout, annulation d'import et
sous-processus/fichiers. Hors périmètre : caméra physique, GPU réel, Wayland,
compte réel, endurance de 2 h. Ces points restent explicitement non validés.

## 0. Règles de preuve utilisées

- **Fait statique** : le chemin de code est lu et cité `fichier:ligne` ; la
  conséquence décrite découle de ce chemin, sans mesure d'exécution.
- **Hypothèse à mesurer** : le chemin existe, mais l'ampleur, la fréquence ou
  l'effet réel (texte, thread vivant, VRAM retenue) ne sont pas prouvés.
- Une valeur existante n'est un résultat que si son artefact, sa date et ses
  conditions sont cités. Un relevé ponctuel ne vaut pas preuve d'absence de
  fuite ; une pente monotone sur plusieurs lots est un lead, pas encore une
  fuite attribuée.
- Le vocabulaire employé est : écrit, compilé, testé unitairement, scénario
  graphique passé, essayé sur le compte réel. Aucun de ces niveaux n'est
  revendiqué ici au-delà de ce qui est daté dans les artefacts.

## 1. Référence figée et provenance

La référence de cette revue est celle du bilan partiel du 17–18 novembre 2026
(`docs/plan-qualite-gpui.md`, §1, lignes 41–59). Elle a été revérifiée en
lecture seule le 18 novembre 2026 vers 00:39 CET :

| Élément | Valeur vérifiée |
|---|---|
| Branche | `feat/gpui-interface` |
| `HEAD` | `de90e1cb32d0e28e28963cae3bbc388130a5c9cb` (`de90e1c`) |
| Arbre | 241 entrées `git status --porcelain` ; empreinte de liste `a181be34…` |
| `git diff` | empreinte `1461fc39…` (voir `provenance.txt`) |
| Sources utilisées | 216 fichiers, empreinte `942a3d51…` (voir `provenance.txt`) |
| Binaire | `src-tauri/target/debug/sion-gpui`, **17 nov. 2026 23:29:18**, **298 385 960 o** |
| sha256 binaire | `42a369c2d54dadf8bf70595980478bd1ed717e2b898056d72b2f9d3097bebfe6` |
| `libsion_video.so` | 2 326 432 o, sha256 `87ec29ca…` ; **relinké à chaque `run-gpui.sh`**, non figé au bit près |
| Outillage | rustc/cargo 1.98.1, FFmpeg système 63.1.102, Xvfb + Lavapipe, `LP_NUM_THREADS=1`, 16 cœurs |
| Limites | 4 jobs Cargo, `nice 15`, `CPUQuota=400%`, `MemoryHigh=6G`, `MemoryMax=12G`, `IOWeight=10` |

Sources : `sion-gpui/artifacts/qualite-2026-11-17/provenance.txt`,
`check.log`, `test.log`, `build-only.log`, `translations.log`,
`verify-chat.log`, `areas/`, `retry/`. Le détail des commandes et des résultats
est dans `docs/plan-qualite-gpui.md` §1 ; ce document ne le rejoue pas.

**Pré-vol obligatoire avant toute mesure** (lecture seule) :

```bash
cd /home/flamme/dev/Sion_Client
git branch --show-current
git rev-parse HEAD
git status --porcelain | wc -l
sha256sum src-tauri/target/debug/sion-gpui
stat -c '%y %s' src-tauri/target/debug/sion-gpui
sha256sum src-tauri/target/debug/sion-gpui-libs/libsion_video.so
```

Si le sha256, la taille, le `HEAD` ou le nombre d'entrées sales diffèrent,
**arrêter la comparaison** : noter la nouvelle provenance et ne pas mélanger
les lots. Le module vidéo peut changer de hash sans changement de source ; il
ne doit jamais servir de référence binaire stricte.

## 2. Chemins à risque, priorisés

Synthèse (le détail et les preuves suivent) :

| ID | Chemin | Impact principal | Statut |
|---|---|---|---|
| P1 | fermeture avec import ouvert | fichiers stagés/preview conservés | corrigé, S4 Ctrl+Q (WM non exercé) |
| P2 | annulation/échec après cut/rename | `source-*` orphelin, jusqu'à 256 Mio | corrigé, test ciblé |
| P3 | fermeture lecture/capture | threads de décodage non joints | fait statique (join), latence à mesurer |
| P4 | reconnexion vocale | frames/pompes de partages périmés | pas de balayage prouvé, occurrence à mesurer |
| P5 | préécoute découpeur | décodage continue après fermeture | fait statique |
| P6 | fermeture WM popout/PiP | handle/état PiP obsolète | absence de hook prouvée |
| P7 | image tardive après déconnexion | cache d'images répue | chemin non gardé prouvé |
| P8 | budget d'images | dépassement d'une image, URL non réessayée | fait statique |
| P9 | changement de compte | aperçus/transcriptions conservés | fait statique |
| P10 | sortie de salon avec image locale | overlay/texture conservés | fait statique, atteignabilité à vérifier |

### P1 — Fermeture de l'application avec un import ouvert : fichiers stagés conservés

**Impact : disque, potentiellement important. Confiance : fait statique.**

- `SionApp::drop` arrête les lecteurs et les fonds animés
  (`sion-gpui/src/ui/mod.rs:6341-6363`) mais n'appelle jamais
  `cleanup_import_temps`.
- `cleanup_import_temps` n'est appelé que par `EtatConnexion::Deconnecte`
  (`ui/mod.rs:1776`) ; il s'appuie sur l'overlay courant
  (`ui/board_import.rs:872-890`) et sur `import_temp_paths`
  (`ui/board_import.rs:552-569`). `UiAction::Close` fait un nettoyage
  équivalent mais distinct (`ui/mod.rs:4238-4244`).
- La fermeture applicative passe par `main.rs:382-388` (`on_app_quit` →
  `Backend::shutdown`), puis `backend.rs:3475-3495` : fermeture des événements,
  `sion_inference::shutdown`, `voice.leave`, `core.fermer`. Aucun de ces
  chemins ne supprime `cache/imports`.
- Les fichiers concernés sont la copie stagée
  (`imports.rs:513-542`, `stage_source`), le clip préparé
  (`imports.rs:921-929`), la vignette, et pour la prévisualisation
  `source-preview.wav` / `preview-clip.*`
  (`ui/board_import.rs:3126-3165`, `3216-3220`).
- `cache::purge_media` exclut explicitement les imports
  (`sion-gpui/src/cache.rs:1-2` et test `34-71`) : le ménage de cache ne les
  supprime pas.
- Un import de mème local n'a **aucune borne d'entrée** : seule la taille du
  son est contrôlée (`imports.rs:756-760`) ; `stage_source` copie ensuite le
  fichier choisi entier. Une seule fermeture pendant un import de mème peut
  donc laisser une copie de la taille de la vidéo d'origine.

**Preuve attendue (S4)** : ouvrir `parity-import-sound`, cliquer
`pick-import-file`, attendre `source_staged`, quitter l'application sans
fermer la modale, puis inspecter
`<profil>/cache/imports/source-*`. Si le fichier est encore là, P1 est prouvé
sur ce chemin. S'il est absent, noter quel `Drop` l'a supprimé : le chemin
statique n'est alors pas concluant.

**Variante changement de compte** : `LogoutConfirm` fait
`backend.dispatch(Action::Logout)` puis `self.overlay = None`
(`ui/dialogs.rs:851-862`) ; le `Deconnecte` qui suit ne peut plus retrouver
l'import, donc ne l'annule ni ne le supprime. Cette variante n'est toutefois
pas forcément atteignable à la souris : la modale d'import et le panneau
Compte sont deux surfaces modales. À vérifier par le harnais (focus/clavier)
avant de la classer comme défaut utilisateur ; la fermeture de fenêtre, elle,
est directement atteignable.

**Corrigé le 18 novembre 01:26** (`283a4533…`, docs/mesures §6 bis) :
`SionApp::drop` supprime synchroniquement les chemins exacts de
`import_temp_paths()` via `imports::discard_import_file_sync` (confinement
`local_import_file`, vignette du même nom, retry borné sur verrou Windows) ;
`Backend::shutdown` ferme en plus un registre `ImportTemps` des fichiers créés
par cette instance, ce qui couvre un résultat tardif. Quatre conditions S4
laissent la sentinelle seule (0 fichier d'import), original et sentinelle
inchangés ; le chemin WM_DELETE_WINDOW n'a pas pu être exercé sous Xvfb.

### P2 — Annulation ou échec après découpe/renommage : source stagée orpheline

**Impact : disque, jusqu'à 256 Mio par mème téléchargé. Confiance : fait statique.**

- Import audio URL : `download_audio_source` crée
  `cache/imports/source-<uuid>.ogg` (`imports.rs:601`), encode la plage
  (`603-613`), puis appelle `probe(job, &output)` (`615`). Si `probe` échoue
  (drapeau d'annulation levé, métadonnées illisibles), la fonction retourne
  `Err` avant de construire `BoardSource` (`629-641`). Aucun garde ne supprime
  `output`.
- Import vidéo URL : `download_video_source` prend la source adoptée
  (`imports.rs:676`, `chat_video.rs:45-62`), la renomme ou la copie vers
  `cache/imports/source-<uuid>.<ext>` (`684-688`), puis `probe` (`690`). Si
  `probe` échoue, la source stagée reste ; `BoardSource` n'existe qu'à `691`.
  `OwnedVideo::adopt` a déjà désarmé le garde de suppression.
- `BoardSource::drop` ne protège que les objets déjà construits
  (`imports.rs:499-505`). Le trou est donc entre la création du fichier et la
  construction du garde.
- Plafond URL : `MEME_URL_MAX_BYTES = 256 * 1024 * 1024`
  (`imports.rs:231`). `discard_import` ne supprime que les chemins qu'on lui
  donne, plus les vignettes `_apercu.webp/jpg` (`imports.rs:1163-1177`) ; un
  fichier orphelin dont le chemin n'est plus dans le brouillon n'est jamais
  balayé.

**Preuve attendue** : test ciblé avec un `MediaJob` annulé juste avant
`probe`, ou un `probe` forcé en erreur ; assertion : aucun `source-*` nouveau
dans `cache/imports`. Le contrôle existant
`build-scripts/check-gpui-imports.py:683-700` vérifie seulement l'absence de
`board-url-*` après annulation ; il ne cherche pas `source-*` et ne couvre pas
cette fenêtre.

**Corrigé le 18 novembre** : garde RAII `OwnedTemp` armé avant
`std::fs::copy`/`rename` dans `stage_source`, la découpe audio et
`adopt_video_source` (ex-`download_video_source`) ; le garde couvre aussi la
source adoptée du chat et une copie partielle. Test ciblé
`a_failed_video_probe_leaves_no_staged_source` (sonde en erreur sur un faux
MP4) : aucun `source-*`, source adoptée supprimée. Le clip préparé et la
vignette sont enregistrés dans `ImportTemps` après écriture.

### P3 — Fermeture de lecture : threads de décodage non joints

**Impact : threads/CPU/FD transitoires, chevauchement possible sur opens/closes rapides. Confiance : fait statique pour l'absence de join ; latence de sortie à mesurer.**

- `Player::start_audio` lance `sion-audio-native` et `sion-audio-output`
  (`sion-gpui/src/media.rs:395-443`) ; `start_video` lance
  `sion-video-native` (`463-510`). Les `JoinHandle` ne sont pas conservés dans
  `Player`.
- `Player::drop` ne fait que `self.stop()`
  (`media.rs:515-518`), qui lève `stopped` et retire la frame
  (`media.rs:378-384`). Il ne joint aucun thread.
- `stop_inline` retire le lecteur et les images de la surface
  (`ui/inline_player.rs:294-312`) ; `stop_player` arrête le lecteur de
  l'overlay et jette `player_image` (`ui/mod.rs:5160-5177`). La libération de
  la texture est donc faite, mais pas celle du thread de décodage.
- Le test `late-player` (`ui/preview.rs:163-192`) prouve que l'`Arc<Player>`
  est relâché ; il ne prouve pas que les threads natifs ont fini.

**Preuve attendue (S3)** : compter les threads et les noms de `/proc/<pid>/task/*/comm`
avant ouverture, pendant, puis 1 s et 2 s après fermeture. Une fermeture qui
laisse `sion-video-native` ou `sion-audio-*` au-delà de 2 s est un défaut de
libération (ou une latence à borner). Si les threads disparaissent, le coût est
transitoire et P3 n'est pas une fuite. Même forme pour la capture d'écran :
`Capture::drop` ne fait que lever `stop` et lancer l'arrêt audio
(`voice.rs:316-323`) ; `toggle_share`/`leave_inner` lèvent le drapeau et
abandonnent les tâches de session (`voice.rs:2757-2770`, `2881-2901`) sans
joindre le fil de capture. Sa sortie réelle dépend du captureur natif et ne se
mesure pas sans écran réel.

### P4 — Reconnexion vocale : partages et pompes périmés non balayés

**Impact : une frame GPU de 3,52 Mio (1280×720×4, arithmétique) et une pompe par flux disparu, si l'événement de retrait manque. Confiance : absence de balayage prouvée ; occurrence réelle à mesurer.**

- Les retraits sont déclenchés par `ParticipantDisconnected`
  (`voice.rs:1956-1958`), `TrackUnsubscribed` (`2044-2050`), `RemoveVideo`
  (`ui/mod.rs:5405-5420`) ou l'état sans salon (`ui/mod.rs:5314-5324`).
- `RoomEvent::Reconnected` resynchronise les participants
  (`voice.rs:2061-2091`) mais ne balaie ni `videos`/`VideoTasks` côté moteur,
  ni `self.videos`, `self.popouts`, `self.pips` côté UI. Les clés absentes du
  SFU après la coupure n'ont donc pas de suppression si LiveKit n'émet pas
  l'événement correspondant.
- `FrameMailbox` est vidé au départ (`voice.rs:2776`) et borné à 8 clés non
  présentées (`274-278`), mais les frames déjà affichées dans `self.videos`
  ne sont pas concernées.

**Preuve attendue** : couper puis rétablir la connexion LiveKit pendant un
partage, ou utiliser un hook de reconnexion synthétique ; lire `streams` dans
`preview-share-report.json`, puis les tailles de `videos`/`pips`/`popouts`.
Une clé conservée après la reconnexion, sans participant correspondant,
confirme P4. Le fixture `parity-share-stream` ne simule aujourd'hui que
`remove` et `leave` (`ui/share_preview.rs:63-68`), pas `Reconnected`.

### P5 — Préécoute du découpeur : drapeau d'annulation non branché

**Impact : décodage CPU qui continue après fermeture ; décodages concurrents si on relance vite. Confiance : fait statique.**

- `start_import_audition` crée `stop` (`ui/board_import.rs:1342`) et
  `keep = stop.clone()` (`1370`), mais le décodage reçoit un **nouveau**
  `AtomicBool::new(false)` (`1376`) qui n'est jamais levé. `keep` n'est lu
  qu'après le décodage (`1403`).
- `stop_import_audition` lève `audition.stop` (`board_import.rs:925-935`) ;
  ce drapeau n'atteint pas le décodeur.
- Conséquence : fermer la modale ou changer de source ne coupe pas
  `decode_audio` ; seule la lecture est supprimée après coup. Chaque nouvelle
  préécoute peut donc lancer un décodage complet concurrent.

**Preuve attendue** : préécouter une source de 25 s puis fermer ; observer le
CPU et les threads du processus jusqu'à la fin naturelle du décodage. Après
correction (passer `keep` au décodeur), la sortie doit être immédiate. Aucun
test actuel ne couvre ce chemin.

### P6 — Fermeture WM d'un popout/PiP : entrée obsolète jusqu'à la trame suivante

**Impact : petit (handle, état PiP) ; rétention de la fenêtre/atlas non prouvée. Confiance : absence de hook prouvée.**

- `VideoPopout::back_to_sion` retire les clés de `pips` et ferme la fenêtre
  (`ui/popout.rs:414-433`) ; `remove` retire la tuile et sa frame
  (`ui/popout.rs:159-181`).
- Aucun `on_window_should_close` ni observateur de fermeture n'est branché
  dans `sion-gpui/src` (recherche vide ; l'API existe dans
  `vendor/gpui/src/window.rs:4369`). L'application ne retire `pips`/`popouts`
  que si `handle.update` échoue sur une frame (`ui/mod.rs:5374-5398`) ou si
  l'état vocal devient sans salon (`5318`).
- Si le partage est masqué (`HideShare` → `ShareVideoVisible(false)`,
  `ui/mod.rs:3744-3754`), plus aucune frame n'arrive : une fenêtre fermée par
  le gestionnaire de fenêtres laisse son entrée et `pip_open` à `true`.
- Le contrôle `check-gpui-share-stream.py:195-225` ferme par `pip-back`, pas
  par une fermeture WM.

**Preuve attendue** : action de fixture `wm-close` qui appelle
`window.remove_window()` sur le handle, puis vérifie `pips`/`popouts` à zéro
et `cx.windows().len() == 1` dans la frame suivante. Aujourd'hui l'assertion
échouerait sans hook de fermeture ; c'est la petite instrumentation décrite
en §5.

### P7 — Image tardive après déconnexion : la cache est répue

**Impact : jusqu'à 32 Mio de cache, plus le dépassement d'une image ; pas d'affichage. Confiance : chemin non gardé prouvé ; timing à mesurer.**

- `Deconnecte` vide `images` et `image_requests`
  (`ui/mod.rs:1823-1827`).
- `Event::Image` insère ensuite sans vérifier la connexion, le compte ni une
  requête en cours (`ui/mod.rs:2653-2667`). `request_sized_image` peut très
  bien terminer après la déconnexion et envoyer cet événement
  (`backend.rs:3439-3472`).
- La clé est une URL `mxc://` ; rien ne la rattache au compte qui l'a demandée.
  Une réponse tardive de l'ancien compte reste donc en cache après le
  changement de compte, jusqu'à éviction LRU.

**Preuve attendue** : hook `disconnect` (§5) + serveur d'images qui retarde sa
réponse ; après déconnexion, `preview-images.json.loaded` doit rester à 0
lorsque la réponse arrive. Aujourd'hui il passera à 1.

### P8 — Budget d'images : dépassement d'une image, URL en échec non réessayée

**Impact : pic/plateau, pas fuite ; petite croissance de `image_requests`. Confiance : fait statique.**

- `ImageBudget::insert` exclut la clé nouvellement insérée des victimes
  (`sion-gpui/src/image_cache.rs:38-47`). Une image seule plus grosse que la
  limite ne peut pas être évincée. Limite 32 Mio (`image_cache.rs:11-14`),
  décodage plafonné à 4096 px (`media.rs:758-784`) : une image 4096² pèse
  64 Mio en RGBA (arithmétique), donc le budget peut dépasser 32 Mio d'une
  image. Ce n'est pas une fuite, mais il faut le savoir avant d'interpréter un
  plateau.
- `Event::Image { image: None }` ne retire pas l'URL de `image_requests`
  (`ui/mod.rs:2653-2668`). `watch_image` ne redemande que si
  `image_requests.insert(url)` retourne vrai (`ui/components.rs:20`) : une URL
  en échec n'est jamais réessayée pendant la session, et son entrée reste.
- `decode_image` a un plafond d'allocation de 128 Mio (`media.rs:763-767`) :
  le pic transitoire peut dépasser largement la résidence finale.

**Preuve attendue** : compteur d'évictions/échecs dans la trace, puis un lot
de 300 images distinctes. `loaded <= 256`, `bytes <= 32 Mio + 64 Mio`, et une
URL revenue après un 500 doit provoquer une nouvelle requête. Sans compteur,
seul `loaded`/`bytes` est observable (`preview-images.json`, `ui/mod.rs:2669-2675`).

### P9 — Caches de session non purgés au changement de compte

**Impact : mémoire texte/URL, pas de texture ; faible à moyen. Confiance : fait statique.**

- `Deconnecte` vide `rooms`, `timelines`, `pins`, `details`, `images`, etc.
  (`ui/mod.rs:1798-1827`), mais pas `link_previews` (`ui/mod.rs:684`,
  initialisé `1192`) ni `transcripts`/`transcript_sessions`
  (`ui/mod.rs:651-652` ; insertions `2119`, `5014`).
- `link_previews` est borné à 200 entrées (`ui/link_preview.rs:26-32`) ; il
  n'est vidé qu'en désactivant les aperçus
  (`ui/settings_parity.rs:510`). Les transcriptions n'ont pas de borne
  visible par salon.
- Après déconnexion, ces données de l'ancien compte restent accessibles en
  mémoire (pas nécessairement affichées) jusqu'à remplacement ou fermeture.

**Preuve attendue** : avec le hook `disconnect`, vérifier
`link_previews.is_empty()` et `transcripts.is_empty()` ; aujourd'hui ils
peuvent rester peuplés. À classer comme isolation de compte avant de parler
de mémoire.

### P10 — Sortie de salon avec une image ouverte : galerie couverte, overlay local non

**Impact : une texture d'image retenue avec son overlay. Confiance : fait statique ; atteignabilité à vérifier.**

- `select_room` ferme la galerie si elle appartient à un autre salon, annule
  le chargement en cours, appelle `stop_player` puis met `overlay = None`
  (`ui/mod.rs:2886-2893`). `stop_player` retire l'image de l'overlay et
  `player_image` de l'atlas (`ui/mod.rs:5160-5177`). `Event::Timeline` ferme
  aussi la galerie si l'image courante a disparu du fil
  (`ui/mod.rs:1906-1907`).
- En revanche, un overlay `Image` ouvert **sans galerie** (fichier local via
  `open_file`, `ui/mod.rs:5102-5125`) n'est pas fermé par `select_room` :
  `stop_player` n'est appelé que dans la branche `image_gallery.room != room`.
  Un changement d'espace ne fait que `stop_inline` s'il change
  (`ui/mod.rs:3914-3926`), pas `stop_player`.
- L'atteignabilité à la souris est douteuse (le fond modal bloque les rangées),
  mais `select_room` est aussi appelé par une notification
  (`ui/mod.rs:1759`) et par des actions de navigation ; à vérifier avec le
  harnais avant de classer.

**Preuve attendue** : ouvrir une image locale, déclencher `select_room` par le
hook de navigation ou une notification, vérifier que `image_viewer` est nul et
que la texture est retirée ; aujourd'hui l'overlay peut survivre. À intégrer
à S1 si le harnais peut déclencher le changement sans clic bloqué.

### Ce qui est déjà propre (à ne pas remettre en cause sans mesure)

Ces chemins ont été lus et sont cohérents ; ils expliquent pourquoi une
croissance globale ne doit pas être déduite d'un seul point :

- Remplacement d'image : l'ancienne texture est retirée avant l'insertion
  (`ui/mod.rs:2653-2657`), et l'éviction LRU appelle `window.drop_image`
  (`2662-2667`). `ImageBudget` compte les octets décodés et garde les images
  visibles récentes (`image_cache.rs:25-54`, test `61-75`).
- Fonds animés : les clés non revues sont arrêtées et leurs textures retirées
  à chaque frame (`ui/backgrounds.rs:108-127`), avec `background_seen` remis à
  zéro au début du rendu (`ui/mod.rs:5617`, `6142`).
- Lecture dans un message : frame et vignette de survol sont libérées à la
  fermeture (`ui/inline_player.rs:294-312`), la frame précédente est réutilisée
  quand c'est possible (`281-287`), et les réponses tardives sont testées
  (`preview.rs:163-232`).
- Popout/PiP : la frame précédente est retirée à chaque remplacement
  (`ui/popout.rs:139-153`) et à la suppression du flux (`159-181`) ; le
  contrôle `check-gpui-share-stream.py:107-125` borne les clés/textures des
  deux fenêtres à +2 pendant 120 frames et après des changements de taille.
- Fin d'appel : `VoiceEvent::State` sans salon vide `videos` et ferme
  `popouts`/`pips` (`ui/mod.rs:5314-5324`) ; `leave_inner` vide la mailbox et
  la session (`voice.rs:2738-2795`).
- Sous-processus d'import : `ChildTree` crée un groupe de processus
  (`process_output.rs:82-118`), tue le groupe (`49-57`, `120-152`) et la boucle
  de surveillance vérifie l'annulation toutes les 20 ms (`332-358`). Le test
  `inference_job.rs:101-145` prouve le reap avant réservation suivante.
- Fichiers d'import : `BoardSource::drop` supprime une source non adoptée
  (`imports.rs:499-505`) ; le choix local supprime sa copie si le probe échoue
  (`760-769`) ; la sortie sonore est supprimée sur erreur de conversion
  (`1013-1019`) ; `discard_import` refuse tout chemin hors `cache/imports`
  (`1160-1177`).
- Déconnexion : les QR, images, galerie, lecteur, fichiers du composeur et
  imports sont nettoyés lorsque l'overlay est encore présent
  (`ui/mod.rs:1773-1829`).

## 3. Passe de mesure isolée, exécutable

Objectif : mesurer les scénarios sans compte réel, sans GPU physique, sans
caméra et sans publier sur Matrix. Le rendu est celui de Xvfb + Lavapipe ;
les résultats ne vaudront ni pour un GPU réel ni pour Wayland.

**À exécuter seulement quand aucun autre contrôle graphique ni correction du
harnais ne tourne.** Le runner `build-scripts/run-gpui-headless.py` crée son
propre serveur X et son ICD logiciel ; ne pas lancer deux passes en parallèle.

### 3.1 Fixtures et données

| Scénario | Fixture | Ce qu'elle exerce réellement | Ce qu'elle ne prouve pas |
|---|---|---|---|
| Partage/popout | `parity-share-stream` | frames BGRA injectées par la vraie mailbox, vraie tuile, vraie fenêtre détachée, vrai PiP, `remove`, `leave` | capture d'écran réelle, portail Wayland, encodeur GPU |
| Images | `parity-image-load` + serveur HTTP local | 1600 cartes, chargements visibles, scroll, éviction LRU, textures | décodage d'images réelles variées (une seule WebP répétée) |
| Lecture | `parity-inline-video` + `build-scripts/fixtures/media/inline-320x180-40s.mkv` | décodage natif, frame dans le message, changement de salon, fermeture | audio réel, GPU réel |
| Import | `parity-import-sound` et `check-gpui-imports.py` + `build-scripts/fixtures/chat-video-ytdlp.py` | staging local, yt-dlp factice, enfant `sleep 60`, annulation, fichiers | réseau réel, publication Matrix |
| Déconnexion | **hook manquant** (§5) | à ajouter : `Event::Connection(Deconnecte)` dans le preview | session Matrix réelle |
| Caméra | aucune | — | périphérique réel, permission, pilote |

Le fixture partage expose déjà les compteurs utiles :
`preview-share-report.json` contient `main`, `popout`, `pip` avec
`keys`, `textures`, `pending`, `pending_bytes`, `size`, `streams`,
`windows`, `pip_open` (`ui/share_preview.rs:72-106`). Le fixture images écrit
`preview-images.json` (`requests`, `loaded`, `bytes`). Le fixture lecture
expose `inline` dans `preview-interactions.json` (`ui/mod.rs:6053`).

### 3.2 Scénario court de bout en bout (S0), avant tout lot

À jouer dans cet ordre, sur le binaire de référence, quand le harnais est
disponible :

```bash
cd /home/flamme/dev/Sion_Client
python3 build-scripts/run-gpui-headless.py -- python3 build-scripts/check-gpui-share-stream.py
python3 build-scripts/run-gpui-headless.py -- python3 build-scripts/check-gpui-inline-video.py
python3 build-scripts/run-gpui-headless.py -- python3 build-scripts/check-gpui-images.py
python3 build-scripts/run-gpui-headless.py -- python3 build-scripts/check-gpui-imports.py
```

Puis le contrôle atlas déjà existant, pour les transferts GPU :

```bash
python3 build-scripts/run-gpui-headless.py -- python3 build-scripts/check-gpui-atlas-stall.py
```

Critères de passage S0 : les contrôles terminent avec code 0 et leurs artefacts
sont datés ; aucun `[panic]` dans les journaux ; `check-gpui-share-stream`
borne les clés/textures ; `check-gpui-imports` ne laisse aucun `board-url-*`.
S0 ne prouve pas l'absence de fuite : il prouve seulement que le chemin
exercé fonctionne avant les lots.

### 3.3 Lots de cycles (S1–S3), puis repos

Trois lots identiques par scénario, puis une fenêtre de repos. Chaque scénario
commence par **un lot de chauffe** identique aux lots mesurés : ses
échantillons sont exclus de la comparaison (ils servent à remplir les caches et
à laisser l'allocateur se stabiliser). Avec le script §3.6, les cycles sont
numérotés dans l'ordre : pour `--cycles 40`, les cycles 0–9 sont la chauffe et
10–39 les trois lots mesurés ; pour les images, `--cycles 20` donne 0–4 en
chauffe et 5–19 en mesure. Noter ce découpage dans le rapport. Ne pas changer
la taille ou le nombre de cartes entre les lots.

- **S1 — partage/popout, 10 cycles par lot.**
  1. `frame` ×32 ;
  2. `detach` (fenêtre détachée), `frame` ×16 ;
  3. `pip`, `frame` ×16 ;
  4. `pip-back` (retour dans Sion) ;
  5. `remove` (fin du flux, fermeture de la fenêtre) ;
  6. `leave` (fin d'appel) puis `join` et `frame` ×8 pour réarmer.
  À chaque étape : lire `preview-share-report.json` et échantillonner.
- **S2 — images, 5 cycles de scroll par lot.**
  1. molette bas ×12 dans `memeboard` ;
  2. molette haut ×24 ;
  3. redimensionner 1200×780 puis revenir à la taille initiale.
  À chaque cycle : lire `preview-images.json` (requêtes, chargées, octets) et
  échantillonner. Vérifier `loaded <= 256` et `bytes <= 32 Mio + 64 Mio`
  (borne expliquée en P8), sans confondre ce plafond avec une fuite.
- **S3 — lecture, 10 cycles par lot.**
  1. cliquer `video-inline-file`, attendre `inline.request is None` et une
     frame ;
  2. lire 2 s ;
  3. fermer `inline-close-row`, attendre `inline is None` ;
  4. échantillonner 1 s puis 2 s après fermeture (threads/FD).
  Un cycle sur deux inclut le changement de salon du contrôle existant :
  pause, `channel-row-!preview-1:sion.test`, retour
  `channel-row-!preview-0:sion.test`, réouverture, fermeture.

**Repos** : après le dernier lot, ne plus toucher la fenêtre pendant 10 min
(passe courte) ou 15–30 min (avant soak). Échantillonner toutes les 10 s.
Le repos doit être dans le même processus que les cycles : un redémarrage
réinitialise l'allocateur et invaliderait la pente.

### 3.4 Import et fichiers (S4)

Deux volets, car ils ne mesurent pas la même chose :

1. **Correction/annulation** : `check-gpui-imports.py` (8 scénarios) exerce le
   vrai backend, la fixture yt-dlp hors ligne, l'annulation lente et la
   publication. Après la passe :

   ```bash
   pgrep -af 'chat-video-ytdlp.py|sleep 60' || true
   find sion-gpui/artifacts/imports-nov8 -maxdepth 2 -type f -name '*.log' -printf '%TY-%Tm-%Td %TH:%TM %p\n'
   ```

   L'assertion existante ne regarde que `board-url-*`
   (`check-gpui-imports.py:699-700`) ; ajouter l'inventaire des `source-*` et
   des `*.part`/`*.ytdl` après la passe. Aucun `sleep 60` ne doit survivre à
   l'annulation.

2. **Fermeture avec import stagé (P1)** : lancer une fois
   `parity-import-sound`, ouvrir la carte d'ajout, cliquer `pick-import-file`,
   attendre `source_staged`, puis quitter sans fermer la modale. Le profil
   d'aperçu est écrit dans le journal (`sion-preview-profile: …`) et reste
   sous `/tmp` ; après sortie du processus :

   ```bash
   profile=$(sed -n 's/^sion-preview-profile: //p' "$LOG" | tail -1)
   find "$profile/cache/imports" -maxdepth 1 -type f -printf '%s %p\n' | sort -n
   ```

   C'est une **observation attendue**, pas une assertion de succès : si
   `source-preview.wav` (ou `preview-clip.*`) est présent, P1 est confirmé sur
   ce chemin. Le script pilote §3.6 automatise ce volet.

### 3.5 Métriques et définitions

Mesurer pour le **processus et son arbre d'enfants** (le processus GPUI peut
avoir des enfants yt-dlp ; la caméra et la voix ont leurs propres threads) :

| Métrique | Source | Remarque |
|---|---|---|
| RSS courant / pic | `/proc/<pid>/status` `VmRSS`, `VmHWM` ; somme de l'arbre | le pic n'est pas une fuite |
| PSS | `/proc/<pid>/smaps_rollup` `Pss` ; somme de l'arbre | partage entre processus |
| Swap / Private_Dirty | `smaps_rollup` | utile pour distinguer cache fichier et mémoire anonyme |
| FD | nombre d'entrées `/proc/<pid>/fd` ; somme de l'arbre | comparer des deltas, pas des valeurs absolues |
| Threads | `/proc/<pid>/status` `Threads` ; noms `/proc/<pid>/task/*/comm` | un thread `sion-video-native` résiduel est un signal |
| Enfants | enfants récursifs via `/proc/<pid>/task/*/children` ou scan `stat` | compter et lister les `comm` |
| CPU | `utime+stime` de `/proc/<pid>/stat` (champs après `comm`), delta / temps | % d'un cœur |
| VRAM/GTT du processus | `/proc/<pid>/fdinfo/*` : `drm-driver`, `drm-pdev`, `drm-client-id`, `drm-memory-vram`, `drm-memory-gtt`, `drm-resident-vram` | dédupliquer par `(pdev, client_id)` ; `null` si absent, jamais 0 |
| Cache images | `preview-images.json` | `requests`, `loaded`, `bytes` |
| Atlas par fenêtre | `preview-share-report.json` | `main`, `popout`, `pip` ; clés/textures/pending |
| Fichiers temporaires | `cache/imports`, `cache/voice`, `cache/media`, `drafts`, `backgrounds` | octets + motifs `source-*`, `board-url-*`, `*.part`, `*.ytdl` |
| Journal interne | `<profil>/logs/sion-gpui.log` lignes `[resources]` | échantillon 60 s, `gpu_memory::sample()` |

Le parseur DRM doit reprendre les clés de `gpu_memory.rs:42-67` : les unités
sont `kB`/`KiB`, et `drm-memory-vram` n'est pas la VRAM de toute la carte.
`system_cards` (`/sys/class/drm/card*/device/mem_info_vram_used`) inclut les
autres applications et ne doit **jamais** servir de VRAM du processus.

Commandes de contrôle manuel (à titre de vérification, pas de substitut au
driver) :

```bash
pid=$(pgrep -n -f 'sion-gpui')
grep -E '^(VmRSS|VmHWM|Threads):' /proc/$pid/status
grep -E '^(Rss|Pss|Private_Dirty|Swap):' /proc/$pid/smaps_rollup
find /proc/$pid/fd -mindepth 1 -maxdepth 1 | wc -l
python3 - "$pid" <<'PY'
import sys
from pathlib import Path
pid = sys.argv[1]
fields = Path(f"/proc/{pid}/stat").read_text().rsplit(") ", 1)[1].split()
print("ticks", int(fields[11]) + int(fields[12]))
PY
for f in /proc/$pid/fdinfo/*; do
  grep -E 'drm-(driver|pdev|client-id|memory-vram|memory-gtt|resident-vram)' "$f" || true
done
```

### 3.6 Commande pilote et script de mesure

Le script ci-dessous s'exécute depuis le dépôt, mais écrit **uniquement** dans
le répertoire de travail passé en `--out` (utiliser le scratch Hermes, pas le
dépôt). Il réutilise `feedback.Fixture` et `ui.run_scenario`, donc il hérite du
profil d'aperçu isolé et de la fermeture Ctrl+Q du harnais.

```bash
SCAN="$HOME/.hermes/cache/scratch/audit-ressources-gpui-$(date +%Y%m%d-%H%M)"
mkdir -p "$SCAN"
# Copier le script de la section ci-dessous dans "$SCAN/mesure-ressources-gpui.py"
python3 build-scripts/run-gpui-headless.py -- \
  python3 "$SCAN/mesure-ressources-gpui.py" \
  --binary "$PWD/src-tauri/target/debug/sion-gpui" \
  --out "$SCAN/out" --scenarios share,inline,close-import --cycles 40 --rest 600
```

Pour le scénario images seul, utiliser
`--scenarios images --cycles 20` (5 cycles de chauffe + 3 × 5 cycles mesurés).

Le script (version courte, à copier tel quel) :

```python
#!/usr/bin/env python3
"""Mesure RSS/PSS/FD/threads/enfants/CPU/DRM d'un scenario GPUI isole."""
import argparse, importlib.util, json, os, statistics, subprocess, threading, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

ROOT = Path("/home/flamme/dev/Sion_Client")

def load(path, name):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module

feedback = load(ROOT / "build-scripts/check-gpui-feedback.py", "feedback")
ui = feedback.ui
FIXTURES = ROOT / "build-scripts/fixtures/media"

def kib(text):
    parts = text.split()
    if len(parts) != 2:
        return None
    try:
        value = int(parts[0])
    except ValueError:
        return None
    return value * 1024 if parts[1] in ("kB", "KiB") else value if parts[1] == "B" else None

def stat_fields(pid):
    text = Path(f"/proc/{pid}/stat").read_text()
    return text.rsplit(") ", 1)[1].split()

def tree(root):
    processes = {}
    for path in Path("/proc").glob("[0-9]*/stat"):
        try:
            pid = int(path.parent.name)
            fields = stat_fields(pid)
            processes[pid] = (int(fields[1]), int(fields[11]) + int(fields[12]))
        except (FileNotFoundError, PermissionError, ProcessLookupError, IndexError, ValueError):
            pass
    result, changed = {root}, True
    while changed:
        changed = False
        for pid, (parent, _) in processes.items():
            if parent in result and pid not in result:
                result.add(pid)
                changed = True
    return result, processes

def drm_clients(pid):
    clients = {}
    for path in Path(f"/proc/{pid}/fdinfo").glob("*"):
        try:
            text = path.read_text()
        except (FileNotFoundError, PermissionError):
            continue
        fields = {}
        for line in text.splitlines():
            key, sep, value = line.partition(":")
            if sep:
                fields[key] = value.strip()
        driver = fields.get("drm-driver")
        client = fields.get("drm-client-id")
        if not driver or not client:
            continue
        key = (fields.get("drm-pdev", ""), client)
        memory = {}
        for name, value in fields.items():
            if name.startswith(("drm-memory-", "drm-resident-", "drm-shared-")):
                size = kib(value)
                if size is not None:
                    memory[name] = size
        if memory:
            clients[key] = memory
    return clients

def snapshot(root):
    pids, processes = tree(root)
    rss = pss = peak = fds = threads = ticks = 0
    clients, missing = {}, []
    for pid in pids:
        try:
            status = Path(f"/proc/{pid}/status").read_text()
            for line in status.splitlines():
                key, _, value = line.partition(":")
                if key == "VmRSS" and (size := kib(value.strip())):
                    rss += size
                elif key == "VmHWM" and (size := kib(value.strip())):
                    peak += size
                elif key == "Threads":
                    threads += int(value)
            fds += len(list(Path(f"/proc/{pid}/fd").iterdir()))
            ticks += processes.get(pid, (0, 0))[1]
            rollup = Path(f"/proc/{pid}/smaps_rollup").read_text()
            for line in rollup.splitlines():
                if line.startswith("Pss:"):
                    pss += int(line.split()[1])
            clients.update(drm_clients(pid))
        except (FileNotFoundError, PermissionError, ProcessLookupError):
            missing.append(pid)
    vram = sum(m.get("drm-memory-vram", 0) for m in clients.values()) if clients else None
    gtt = sum(m.get("drm-memory-gtt", 0) for m in clients.values()) if clients else None
    return {
        "t": time.monotonic(), "rss_kib": rss, "pss_kib": pss, "peak_rss_kib": peak,
        "fds": fds, "threads": threads, "children": max(0, len(pids) - 1),
        "cpu_ticks": ticks, "drm_clients": len(clients),
        "vram_bytes": vram, "gtt_bytes": gtt, "missing_pids": missing,
    }

def sample(path, label, scenario, cycle, root):
    entry = {"label": label, "scenario": scenario, "cycle": cycle, **snapshot(root)}
    with path.open("a") as stream:
        stream.write(json.dumps(entry) + "\n")
    print(json.dumps({k: entry[k] for k in ("label", "rss_kib", "pss_kib", "fds", "threads", "children", "vram_bytes")}), flush=True)
    return entry

def run_share(f, path, cycles, rest):
    def command(action, **fields):
        report = f.profile / "preview-share-report.json"
        sequence = command.sequence = getattr(command, "sequence", 0) + 1
        temp = f.profile / "preview-share-command.tmp"
        temp.write_text(json.dumps({"action": action, "id": sequence, **fields}))
        temp.replace(f.profile / "preview-share-command.json")
        f.wait(lambda: f.load("preview-share-report.json")["id"] == sequence, action)
        return f.load("preview-share-report.json")
    f.wait(lambda: f.status().get("frame", 0) > 0, "partage non demarre")
    assert command("status")["streams"] >= 1
    for cycle in range(cycles):
        command("frame", count=32)
        sample(path, "share/frames", "share", cycle, f.process.pid)
        command("detach")
        time.sleep(0.3)
        opened = command("status")
        assert opened["windows"] == 2
        command("frame", count=16)
        report = command("status")
        assert report["popout"]["keys"] <= opened["popout"]["keys"] + 2, report
        sample(path, "share/popout", "share", cycle, f.process.pid)
        command("pip")
        time.sleep(0.3)
        opened = command("status")
        assert opened["windows"] == 3
        command("frame", count=16)
        report = command("status")
        assert report["pip"]["keys"] <= opened["pip"]["keys"] + 2, report
        sample(path, "share/pip", "share", cycle, f.process.pid)
        command("pip-back")
        time.sleep(0.2)
        assert command("status")["pip_open"] is False
        sample(path, "share/pip-back", "share", cycle, f.process.pid)
        command("remove")
        time.sleep(0.2)
        report = command("status")
        assert report["streams"] == 0 and report["windows"] == 1, report
        sample(path, "share/removed", "share", cycle, f.process.pid)
        command("leave")
        time.sleep(0.3)
        assert command("status")["windows"] == 1
        sample(path, "share/left", "share", cycle, f.process.pid)
        command("join")
        command("frame", count=8)
    for _ in range(max(1, rest // 10)):
        time.sleep(10)
        sample(path, "share/rest", "share", cycles, f.process.pid)

def run_images(f, path, cycles, rest):
    f.wait(lambda: "memeboard" in f.load("preview-layout.json"), "panneau images absent")
    f.wait(lambda: f.load("preview-images.json").get("loaded", 0) >= 5, "images non chargees")
    panel = f.bounds("memeboard")
    x, y = round(panel[0] + panel[2] / 2), round(panel[1] + 300)
    geometry = f.xdo("getwindowgeometry", "--shell", f.window)
    values = dict(line.split("=", 1) for line in geometry.splitlines() if "=" in line)
    width, height = int(values["WIDTH"]), int(values["HEIGHT"])
    for cycle in range(cycles):
        f.xdo("mousemove", "--window", f.window, x, y)
        f.xdo("click", "--repeat", 12, "--delay", 40, 5)
        time.sleep(0.6)
        f.xdo("click", "--repeat", 24, "--delay", 40, 4)
        time.sleep(0.6)
        f.xdo("windowsize", "--sync", f.window, 1200, 780)
        time.sleep(0.8)
        f.xdo("windowsize", "--sync", f.window, width, height)
        time.sleep(0.8)
        cache = f.load("preview-images.json")
        assert cache["loaded"] <= 257, cache
        assert cache["bytes"] <= 100 * 1024 * 1024, cache
        sample(path, "images/cycle", "images", cycle, f.process.pid)
    for _ in range(max(1, rest // 10)):
        time.sleep(10)
        sample(path, "images/rest", "images", cycles, f.process.pid)

def run_inline(f, path, cycles, rest):
    def state():
        return f.status().get("inline")
    def playing():
        value = state()
        return value and value.get("request") is None and value.get("frame")
    f.wait(lambda: "video-inline-file" in f.load("preview-layout.json"), "video absente")
    sample(path, "inline/before", "inline", 0, f.process.pid)
    for cycle in range(cycles):
        f.click("video-inline-file")
        f.wait(playing, "lecture non demarree")
        time.sleep(2)
        f.click("inline-close-row")
        f.wait(lambda: state() is None, "fermeture non appliquee")
        time.sleep(1)
        sample(path, "inline/closed+1s", "inline", cycle, f.process.pid)
        time.sleep(1)
        sample(path, "inline/closed+2s", "inline", cycle, f.process.pid)
    for _ in range(max(1, rest // 10)):
        time.sleep(10)
        sample(path, "inline/rest", "inline", cycles, f.process.pid)

class Images(BaseHTTPRequestHandler):
    data = (ROOT / "public/branding/demarrage-desktop.webp").read_bytes()
    def do_GET(self):
        self.send_response(200)
        self.send_header("Content-Type", "image/webp")
        self.send_header("Content-Length", str(len(self.data)))
        self.end_headers()
        self.wfile.write(self.data)
    def log_message(self, *args):
        pass

def run_close_import(out, binary):
    destination = out / "close-import"
    destination.mkdir(parents=True, exist_ok=True)
    def exercise(window, process, log, _):
        f = feedback.Fixture(window, process, log, destination)
        f.wait(lambda: "add-soundboard" in f.load("preview-layout.json"), "bouton Ajouter absent")
        f.click("add-soundboard")
        f.wait(lambda: "board-import-dialog" in f.load("preview-layout.json"), "carte import absente")
        f.click("pick-import-file", "board-import-dialog")
        f.wait(lambda: bool(f.load("preview-import-draft.json").get("source_staged")), "source non stagee")
        (destination / "staged.json").write_text((f.profile / "preview-import-draft.json").read_text())
        # Ne pas fermer : run_scenario quitte l'application apres l'exercice.
    ui.run_scenario(binary, destination, "parity-import-sound", exercise=exercise)
    logs = list(destination.glob("*.log"))
    profile = None
    for log in logs:
        for line in log.read_text().splitlines():
            if line.startswith("sion-preview-profile: "):
                profile = Path(line.split(": ", 1)[1])
    inventory = {}
    if profile:
        folder = profile / "cache/imports"
        if folder.is_dir():
            inventory = {str(p): p.stat().st_size for p in folder.iterdir() if p.is_file()}
    (destination / "leftovers.json").write_text(json.dumps(inventory, indent=2))
    print("leftovers", json.dumps(inventory), flush=True)

def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--binary", type=Path, default=ROOT / "src-tauri/target/debug/sion-gpui")
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--cycles", type=int, default=10)
    parser.add_argument("--rest", type=int, default=600)
    parser.add_argument("--scenarios", default="share,images,inline,close-import")
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    provenance = {
        "binary": str(args.binary),
        "sha256": subprocess.check_output(["sha256sum", str(args.binary)], text=True).split()[0],
        "size": args.binary.stat().st_size,
        "head": subprocess.check_output(["git", "-C", str(ROOT), "rev-parse", "HEAD"], text=True).strip(),
        "branch": subprocess.check_output(["git", "-C", str(ROOT), "branch", "--show-current"], text=True).strip(),
        "status_count": len(subprocess.check_output(["git", "-C", str(ROOT), "status", "--porcelain"], text=True).splitlines()),
    }
    (args.out / "provenance.json").write_text(json.dumps(provenance, indent=2) + "\n")
    server = None
    if "images" in args.scenarios:
        server = ThreadingHTTPServer(("127.0.0.1", 0), Images)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        os.environ["SION_GPUI_TEST_IMAGE_ORIGIN"] = f"http://127.0.0.1:{server.server_port}"
        os.environ["SION_GPUI_TEST_BOARD_ENTRIES"] = "1600"
    os.environ["SION_GPUI_PREVIEW_VIDEO"] = str(FIXTURES / "inline-320x180-40s.mkv")
    try:
        for scenario in args.scenarios.split(","):
            scenario = scenario.strip()
            if scenario == "share":
                out = args.out / "share"; out.mkdir(exist_ok=True)
                metrics = out / "metrics.jsonl"
                ui.run_scenario(args.binary, out, "parity-share-stream",
                                exercise=lambda w, p, l, d: run_share(feedback.Fixture(w, p, l, d), metrics, args.cycles, args.rest))
            elif scenario == "images":
                out = args.out / "images"; out.mkdir(exist_ok=True)
                metrics = out / "metrics.jsonl"
                ui.run_scenario(args.binary, out, "parity-image-load",
                                exercise=lambda w, p, l, d: run_images(feedback.Fixture(w, p, l, d), metrics, args.cycles, args.rest))
            elif scenario == "inline":
                out = args.out / "inline"; out.mkdir(exist_ok=True)
                metrics = out / "metrics.jsonl"
                ui.run_scenario(args.binary, out, "parity-inline-video",
                                exercise=lambda w, p, l, d: run_inline(feedback.Fixture(w, p, l, d), metrics, args.cycles, args.rest))
            elif scenario == "close-import":
                run_close_import(args.out, args.binary)
            else:
                raise SystemExit(f"scenario inconnu: {scenario}")
    finally:
        if server:
            server.shutdown(); server.server_close()

if __name__ == "__main__":
    main()
```

Points d'attention du script :

- `run_images` récupère la fenêtre par `xdotool search --pid` à chaque
  redimensionnement ; sous Xvfb il n'y a qu'une fenêtre Sion. Si le runner
  change, préférer `f.window`.
- `run_share` compte les identifiants de commande par fermeture ; chaque
  fichier `preview-share-report.json` porte `id`, donc une réponse tardive ne
  peut pas être prise pour la suivante.
- `snapshot` retourne `vram_bytes: null` si aucun client DRM n'est lisible. Ne
  pas remplacer par 0 : `null` signifie « métrique indisponible ».
- Le script ne fait aucun `assert` sur une pente : il collecte. Les assertions
  de bornes atlas et de fermeture sont celles déjà prouvées par les fixtures.
  Une pente se juge après la passe, pas dans la boucle.

### 3.7 Dépouillement et rapport

Pour chaque scénario, extraire de `metrics.jsonl` :

- moyenne et médiane de RSS/PSS par phase (`avant`, `cycle`, `repos`) ;
- pente PSS/RSS par minute sur les trois lots et sur le repos (moindres carrés
  simple, avec le nombre d'échantillons) ;
- min/max de FD, threads, enfants et VRAM ; toute valeur `null` signalée ;
- CPU moyen par phase et cadence implicite (ticks / temps) ;
- inventaire des fichiers temporaires et des enfants après chaque phase.

Règles de lecture, à appliquer sans les transformer en verdict :

- une croissance **monotone** de PSS/RSS sur les trois lots, avec FD ou threads
  qui montent aussi, est un lead à reproduire ; une croissance isolée sur un
  lot peut être l'allocateur, le cache d'images ou une mesure prise pendant un
  redimensionnement ;
- un plateau dans le bruit (±2 % sur les médianes, à documenter) sur trois lots
  et le repos signifie « pas de croissance détectée dans ce scénario », jamais
  « pas de fuite » ;
- une VRAM par PID qui monte alors que les clés/textures atlas restent bornées
  désigne plutôt l'allocateur/atlas de la fenêtre secondaire ou un cache de
  frames, à confirmer par les compteurs ;
- un thread résiduel après fermeture, un `source-*` après annulation ou un
  `sleep 60` après annulation sont des findings binaires, indépendants de la
  pente mémoire.

Ne remplir le tableau de résultats qu'avec les valeurs du `metrics.jsonl` de
la passe ; laisser les cellules vides tant que la passe n'a pas tourné.

## 4. Instrumentation minimale manquante et preuve attendue

Ces ajouts sont petits, debug-only, et ne changent aucun rendu. Ils sont
listés ici pour être planifiés, pas appliqués dans cette revue.

| # | Instrumentation | Emplacement | Preuve attendue |
|---|---|---|---|
| I1 | Commande preview `disconnect` / `reconnect` qui injecte `Event::Connection(EtatConnexion::Deconnecte)` puis restaure la fixture | `ui/preview.rs`, à côté de `preview_account_command` (`2402-2408`) | après `disconnect`, `images`, `image_requests`, `videos`, `popouts`, `pips`, `inline`, `overlay`, `link_previews`, `transcripts` à zéro ; une image retardée ne les repeuple pas |
| I2 | Commande `wm-close` dans le fixture partage, et champs `popouts`/`pips` dans le rapport | `ui/share_preview.rs:18-106` | `pips`/`popouts` à zéro et `windows == 1` dans la frame qui suit la fermeture, sans `pip-back` |
| I3 | Compteurs `evictions`, `failed`, `replaced` dans `preview-images.json` | `ui/mod.rs:2662-2675` | 300 images distinctes : `evictions > 0`, `loaded <= 256`, `bytes <= 32 Mio + 64 Mio` ; une URL en 500 suivie d'un succès provoque 2 requêtes |
| I4 | Champs `images`, `image_requests`, `popouts`, `pips`, `videos`, `background_players` dans `preview-interactions.json` | `ui/mod.rs:6041-6075` | après fermeture/déconnexion : valeurs de base, pas de croissance par cycle |
| I5 | Intervalle d'échantillonnage `SION_GPUI_RESOURCE_SAMPLE_SECS` (debug, min 5 s) et champs FD/threads/enfants dans `[resources]` | `diagnostic.rs:276-295`, `gpu_memory.rs:6-11` | lignes `[resources]` à la cadence demandée, valeurs cohérentes avec le sampler externe |
| I6 | Conserver et joindre les `JoinHandle` des threads `Player` (ou exposer leur nombre) | `media.rs:395-510`, `515-518` | après `inline-close-row`, `Threads` revient à la base en ≤ 1 s et aucun `sion-video-native` ne subsiste |
| I7 | (Optionnel) Commande preview d'ouverture/annulation d'import sans géométrie | `ui/board_import.rs:3114` | inventaire `cache/imports` avant/après, sans dépendre des clics X |

Sans I1 et I2, les scénarios « changement de compte » et « fermeture WM d'un
popout » resteront **documentaires** : le code sera lu, pas exercé. Sans I3/I4,
seuls `loaded`/`bytes` et les compteurs atlas existants sont disponibles.

## 5. Limites de preuve

- Le rendu Xvfb + Lavapipe ne prouve ni le GPU réel, ni Wayland, ni le
  compositeur, ni le pilote de l'utilisateur. Une VRAM par PID peut être
  absente ou non représentative ; le noter, pas la mettre à zéro.
- La caméra physique, la capture d'écran réelle (portail/VAAPI) et un appel
  LiveKit réel ne sont pas exercés : `parity-share-stream` injecte des frames
  et ne prouve pas le chemin de capture. Le test caméra existant est ignoré
  faute de périphérique (`docs/plan-qualite-gpui.md:72-75`).
- Le soak de 2 h n'est pas lancé. Les lots courts ne disent rien d'une
  croissance qui n'apparaîtrait qu'après plusieurs heures ou sur GPU réel.
- `docs/gpui-memory-validation.md` prouve le chemin `BufferBelt`/atlas qu'il
  décrit (3 × 2000 frames, compteurs atlas) ; sa conclusion « aucune fuite GPU
  active » ne couvre ni le RSS/PSS de l'application, ni les imports, ni les
  popouts, ni les comptes, et ses « conditions réelles » ne sont pas
  documentées par un artefact. Elle ne doit pas être citée comme preuve
  d'absence de fuite globale.
- Aucune mesure nouvelle n'a été produite ici : le tableau de résultats de la
  §3.7 doit rester vide jusqu'à l'exécution de la passe.

## 6. Renvois

- Plan et critères : `docs/plan-qualite-gpui.md` §2 (lignes 158-162) et §3
  (164-168).
- Référence binaire et journaux : `sion-gpui/artifacts/qualite-2026-11-17/`.
- Atlas et transferts : `build-scripts/check-gpui-atlas-stall.py`,
  `docs/gpui-memory-validation.md`.
- Partage/popout : `build-scripts/check-gpui-share-stream.py`,
  `sion-gpui/src/ui/share_preview.rs`.
- Lecture : `build-scripts/check-gpui-inline-video.py`,
  `sion-gpui/src/ui/inline_player.rs`, `sion-gpui/src/media.rs`.
- Imports : `build-scripts/check-gpui-imports.py`,
  `sion-gpui/src/imports.rs`, `crates/sion-inference/src/process_output.rs`.
- Instrumentation interne : `sion-gpui/src/diagnostic.rs`,
  `sion-gpui/src/gpu_memory.rs`.
