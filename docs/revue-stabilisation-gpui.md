# Revue indépendante — stabilisation GPUI et palier RAM du soak S1

**Cadre.** `feat/gpui-interface`, `HEAD` `de90e1c`, arbre sale (245 entrées),
revue **strictement en lecture seule** : aucun build, aucun test, aucune mesure
nouvelle, aucun correctif. Les findings ci-dessous sont des lectures de code et
de traces existantes ; les reproductions sont à exécuter par la passe intégrée.

**Verdict court.** Le mécanisme `OwnedTemp` / `ImportTemps` protège
correctement les chemins **déjà enregistrés** (sentinelle et original compris).
Deux angles morts subsistent à la fermeture : une sortie de préparation non
encore enregistrée, et les suppressions asynchrones/Windows qui précèdent la
libération du fichier. Côté harnais, le règlement post-molette réduit la course
sans la prouver. Le soak est valide et ne montre **pas** de fuite par cycle ; la
marche de +27 MiB est réelle, privée, unique en épisode, et reste inexpliquée.

## Findings produit

### 1. Ctrl+Q pendant `prepare` peut laisser une sortie non enregistrée — P2

- **Fichiers** : `sion-gpui/src/imports.rs:1015` (préparation dans
  `spawn_blocking`), `:1216-1224` (`register` seulement après le retour de la
  conversion), `sion-gpui/src/backend.rs:3484` (`close_import_temps` au début de
  `shutdown`), `:3497-3509` (la tâche de fermeture n'annule pas les imports
  média), `sion-gpui/src/ui/mod.rs:6349-6352` (le `Drop` ne voit que les chemins
  du brouillon), `sion-gpui/vendor/gpui/src/app.rs:56,698-717` (les callbacks
  `on_app_quit` ne disposent que de **100 ms**), `sion-gpui/src/main.rs:382-387`.
- **Effet** : `prepare` écrit `sound-*.ogg` (son) ou `meme_*.mp4` +
  `_apercu.webp` (mème) dans `cache/imports` *avant* que le chemin soit confié au
  registre. Si l'application quitte pendant la conversion, `close_import_temps`
  ne connaît pas encore ces chemins ; la tâche asynchrone est annulée avant
  `register`, et le `Drop` de `SionApp` ne peut pas les voir (`prepared_key` est
  encore nul, et l'overlay peut être dans `previous_overlay`). La garantie P1
  « quitter avec la modale ouverte ne laisse rien » n'est donc prouvée que
  lorsque `prepare` a **déjà répondu**.
- **Reproduction minimale** : profil jetable, importer un fichier assez long
  pour que la conversion dure (vidéo de mème), lancer « Préparer », puis Ctrl+Q
  avant l'aperçu ; inspecter `cache/imports`. Sur `parity-import-sound`, envoyer
  `prepare-import` puis Ctrl+Q sans attendre `import_preview`.
- **Limites** : non observé dans les artefacts 6 bis (les conditions quittent
  après préparation terminée) ; fenêtre étroite, dépend de l'annulation de la
  tâche au moment du départ. À qualifier par une passe chronométrée avant de
  parler de fuite : c'est un défaut de nettoyage à la fermeture, pas une
  croissance en fonctionnement.

### 2. `discard_import` oublie le chemin avant une suppression asynchrone sans retry — P2 (Windows)

- **Fichiers** : `sion-gpui/src/imports.rs:1370-1388` (`forget` aux lignes
  1378-1379, puis `tokio::fs::remove_file` aux lignes 1384/1388, résultat
  ignoré), à comparer à `remove_import_file` `:545-561` (3 essais, 25 ms, utilisé
  seulement par les chemins synchrones).
- **Effet** : si la suppression échoue (fichier ouvert par un autre processus,
  antivirus/indexeur, partage Windows), le chemin a déjà été retiré de
  `ImportTemps` ; `close_import_temps` ne le retentera pas. Sous Linux, `unlink`
  d'un fichier ouvert réussit et masque le problème. La suppression « prise en
  charge par le brouillon » dépend donc à nouveau d'une tâche asynchrone, ce que
  le correctif P1 voulait éviter.
- **Reproduction minimale** : sous Windows, garder `cache/imports/source-*.wav`
  ouvert en lecture dans un autre processus (ou pendant un scan), fermer la
  modale d'import, puis quitter ; le fichier reste. Variante : supprimer le
  fichier pendant que le lecteur de mème le tient ouvert.
- **Limites** : spécifique à Windows et aux verrous transitoires ; aucun artefact
  Windows dans le dépôt, donc non mesuré ici. Le chemin Linux n'est pas affecté
  par le semantics d'unlink.

### 3. Ctrl+Q pendant l'écoute d'un mème préparé : le lecteur tient le fichier quand les deux nettoyages passent — P2 (Windows)

- **Fichiers** : `sion-gpui/src/ui/mod.rs:6349-6352` (suppression des imports)
  avant `:6364-6372` (arrêt des lecteurs) ; `sion-gpui/src/ui/board_import.rs:2936-2938`
  (`listen_import` déplace l'overlay d'import dans `previous_overlay` et ouvre un
  `Player`) ; `import_temp_paths` `:554-569` ne lit que `self.overlay` ;
  `sion-gpui/src/backend.rs:3484` ferme le registre avant la destruction des
  fenêtres.
- **Effet** : sous Windows, `close_import_temps` tente de supprimer le mp4 alors
  que le lecteur natif l'a ouvert ; l'essai échoue et le registre est vidé.
  `SionApp::drop` ne voit plus le brouillon (overlay = `Player`) et ne supprime
  donc rien ; il arrête le lecteur **après** les tentatives, sans nouvel essai.
  Le fichier préparé reste dans `cache/imports`. Sous Linux, l'unlink pendant
  lecture réussit, ce qui explique que les passes 6 bis (Linux) ne le voient pas.
- **Reproduction minimale** : sous Windows, préparer un mème, cliquer
  « Écouter » (lecteur ouvert), puis Ctrl+Q ; inspecter `cache/imports`.
  Le fixture de preview ne l'exerce pas : `listen_import` retourne avant
  `start_player_gain` en mode preview (`board_import.rs:2932-2935`).
- **Limites** : même réserve que le point 2 (aucune passe Windows) ; le lecteur
  doit encore tenir le fichier au moment du quit, ce qui est le cas normal
  pendant la lecture.

### Constat hérité, hors correctif

`Backend::shutdown` renvoie un `JoinHandle`, mais GPUI ne l'attend que 100 ms
(`vendor/gpui/src/app.rs:56,710-717`). La partie **synchrone** ajoutée par ce lot
(`close_import_temps`) est donc la seule garantie de nettoyage ; le flush des
préférences, `voice.leave` et `core.fermer()` peuvent être abandonnés au-delà.
Ce n'est pas une régression du lot, mais cela plafonne ce que « sortie propre,
code 0 » prouve.

## Findings harnais

### 4. Le règlement post-molette ne prouve pas une frontière de frame — P2 harnais

- **Fichiers** : `build-scripts/check-gpui-feedback.py:85-97` ; la source de la
  course est `sion-gpui/src/ui/mod.rs:5610-5615` (le compteur
  `preview-frame-count` est écrit **au début** de `render`) et
  `sion-gpui/src/ui/desktop.rs:1270-1288` (les bornes ne sont écrites qu'au
  **paint**, plus tard dans la même frame).
- **Effet** : la condition `previous[0] < frame and previous[1] == current` peut
  être satisfaite par la paire « frame N-1 + anciennes bornes », puis « frame N +
  anciennes bornes avant le paint ». Elle croit avoir franchi une frontière
  alors que la nouvelle géométrie n'est pas encore publiée : le clic peut encore
  partir de l'ancienne ordonnée. Le correctif réduit la fenêtre, il ne la ferme
  pas. C'est exactement la classe de la panne « bouton publié 102 px plus haut »
  du rattachement d'espace.
- **Reproduction minimale** : injecter des notches de molette, puis ralentir le
  paint (ou multiplier les passes) ; le clic peut viser l'ancien rectangle. Le
  scénario `spaces` actuel ne défile pas à cette étape, donc il n'exerce pas ce
  chemin (limite déjà notée dans `plan-qualite-gpui.md`).
- **Correctif de harnais suggéré** : après le dernier notch, attendre **deux**
  incréments de frame (comme `settle()` de `check-gpui-disposition.py:64-72`),
  ou lire les bornes puis exiger un compteur de frame postérieur avant de les
  accepter. Une lecture de `preview-frame-count` qui tombe sur le fichier
  tronqué (`std::fs::write`) lève en plus `ValueError` au lieu de réessayer
  (`feedback.py:88`) ; le délai de 3 s sort silencieusement sans assertion.

### 5. `attendre_frappe` peut échouer sur une frame lente — P3 harnais

- **Fichier** : `build-scripts/check-gpui-controls.py:50-77`, seuil `immobile >= 6`
  à 200 ms (lignes 69-72), soit **1,2 s sans progrès**.
- **Effet** : sous charge, une frame Lavapipe (ou un blocage du thread UI) peut
  dépasser 1,2 s entre deux caractères ; le contrôle échoue « bloqué à N/28 »
  alors que la saisie reprendrait. L'ancien délai fixe de 5 s était trop court
  pour 28 caractères à ~250 ms/caractère, mais le nouveau seuil troque un
  timeout contre un faux rouge. Un seuil de 3 s, ou une absence de progrès
  mesurée en frames, garderait la détection de touche perdue sans ce risque.
- **Limites** : non reproduit dans cette revue (aucun run) ; la mesure de la
  passe (13 car/s) donne une marge de 15×, mais les échecs sensibles à la charge
  sont déjà documentés dans l'audit.

## F1 — Disposition FR/EN

Aucun défaut trouvé dans la branche courte :

- `check-gpui-disposition.py:227-248` conserve les quatre garanties annoncées
  (replié par défaut, position sous `advanced-purge-card`, trois cartes,
  containment des trois sélecteurs et libellés à 280 px) ; la branche FR
  (`:250-337`) garde les huit gestes.
- Le troisième sélecteur n'est prouvé que par son rectangle, pas par la capture
  `haut` : c'est déjà écrit dans `docs/audit-tests-gpui.md`.
- Le fichier est **non suivi** (`git status` : `??`) : l'état « F1 appliqué »
  n'est pas reproductible depuis `HEAD` sans l'arbre de travail. Ce n'est pas un
  défaut du lot, mais une limite de provenance à mentionner si la passe intégrée
  doit être rejouée.

## Palier RAM du soak S1 — qualification

Les chiffres de `docs/mesures-ressources-gpui.md` §11 sont vérifiés sur les
fichiers : 9 901 échantillons, 903 relevés de garde, 163 lots × 10 = 1 630
cycles, 8 408,3 s actives, 600 s de repos, code 0, `guard_stop = null`.

**Ce qui est solide**

- Avant la marche, le palier `share/removed` est plat : 301,1–301,8 MiB RSS /
  207,6–208,2 MiB PSS sur les lots 1–55 (pente ≈ −0,013 MiB/min).
- Après la marche, 1 060 cycles supplémentaires ne montrent **aucune croissance
  par cycle** : 328,3 MiB au lot 58, 324,7 MiB au lot 163, pente ≈ −0,045
  MiB/min (dominée par une petite baisse vers le lot 90, pas par une dérive).
  FD 34–35, threads 26 (30 en PiP), profil +128 Ko, imports 0, cgroup
  `high/max/oom = 0`, aucun enfant. Le repos de 600 s est parfaitement plat
  (328,1 MiB RSS / 233,6 MiB PSS, 34 FD, 25 threads).
- Ce n'est donc **pas une fuite par cycle** dans cette charge.

**Ce que la marche est, et n'est pas**

- Elle est réelle et localisée : début au cycle 548 (lot 55), fin au cycle 569
  (lot 57), soit ~41,6 → 43,3 min de phase active — pas « ≈ 38 min ». Elle procède par **cinq paliers** de +1,8 à +12 MiB (cycles 548,
  551, 553, 555, 569), pas par une allocation unique. Total : +27,15 MiB RSS,
  +27,15 MiB PSS, +25,34 MiB `private_dirty`.
- Le fait que RSS et PSS montent du même montant, avec `private_dirty` qui suit,
  pointe vers de la mémoire **privée anonyme** (tas/allocateur ou texture
  logicielle), pas vers un mapping partagé. Cela n'identifie pas la cause : un
  aréna d'allocateur, un atlas/pipeline Lavapipe ou un cache borné restent
  possibles. La mention « atlas X11 ? » du document est une hypothèse, pas un
  résultat ; les données ne permettent pas de l'affirmer.
- Bruit X11 : 144 `window not found` et 494 WARN `calloop` sur 2 h 20, répartis
  régulièrement (36–58 lignes par tranche de 10 min) ; aucun pic au moment de la
  marche. Ils ne l'expliquent pas.
- VRAM/GTT : `null`, `drm_clients = 0` (Lavapipe) ; aucune preuve GPU réel,
  Wayland, Windows ni compte Matrix. Le repos est **flux armé** (`streams = 1`) :
  le checkpoint propre reste `share/removed` (324,7/230,2), pas le repos.

**Conclusion endurance** : palier réel, pas de fuite par cycle sur 1 630 cycles ;
la marche unique de ~27 MiB est un événement privé non expliqué, à rejouer sur
GPU réel et à comparer au soak S3. Ne pas la présenter comme une cause (atlas)
ni comme une fuite tant qu'une croissance par cycle n'est pas observée.

## Points vérifiés sans finding

- `ImportTemps` : double contrôle `closed` avant/après insertion, drain sous
  verrou, `forget` des deux formes de chemin ; les tests
  `closing_the_import_registry_removes_only_its_own_paths` et
  `a_synchronous_discard_stays_inside_the_import_folder` couvrent sentinelle,
  autre job et original hors dossier. Le confinement
  `local_import_file` (`imports.rs:699-706`) refuse bien un chemin hors
  `cache/imports`.
- `OwnedTemp` : `keep()` transfère la propriété, le `Drop` supprime les copies
  partielles ; les branches d'erreur de `stage_source`, `adopt_video_source` et
  `download_audio_source` sont couvertes par construction. Le trou identifié au
  point 1 est la fenêtre **après** le retour de la conversion, pas les gardes
  locales.
- `SionApp::drop` et `Backend::shutdown` n'effectuent aucun balayage de
  `cache/imports` : seuls les chemins connus sont visés. La sentinelle
  `sentinelle-autre-job.bin` et l'original `drafts/original-sentinelle.wav` des
  passes 6 bis restent intacts.
- Aucun `[panic]` dans les journaux consultés ; la garde du soak n'a pas
  déclenché et la sortie est un Ctrl+Q code 0.
