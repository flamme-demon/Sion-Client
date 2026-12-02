# Parité de l'ajout Soundboard / Memeboard — Tauri 2.0.2 → GPUI

Audit du 17 novembre 2026, branche `feat/gpui-interface`. **Audit initial en
lecture seule** ; le **lot 1** (orchestration et staging) a ensuite été
implémenté le même jour — voir la checklist de clôture pour les preuves.

Périmètre : le parcours **Ajouter** des deux boards (fichier, URL, découpe,
préécoute, métadonnées, progression, annulation, publication), puis l'édition et
les droits qui décident de l'affichage des actions. Référence : le client
Tauri/React (`v2.0.2`). Port : `sion-gpui/`. L'onglet **Voix** de la soundboard
(`VoicePanel`, extraits de référence TTS) a son propre parcours d'ajout et n'est
pas traité ici.

Méthode : lecture croisée des composants React, des services/stores, des
commandes Tauri et du port GPUI, puis vérification des captures GPUI présentes.
Aucun run Tauri, aucune mutation Matrix, aucun envoi réel.

## Verdict

Le port GPUI n'est pas « l'ajout Tauri avec quelques champs en moins » : c'est
un **formulaire de saisie de bornes**. Le cœur du parcours Tauri — choisir une
source, la **découper à l'œil et à l'oreille**, l'écouter avant d'envoyer — est
absent des deux boards. Les règles de source, de nom, de droits et de
publication divergent aussi.

Les six écarts structurants, prouvés par le code :

1. **Aucun découpeur visuel.** Tauri monte `AudioTrimmer` (deux pistes de
   waveform, poignées, curseur, zoom) et `MemeTrimmer` (image vidéo au curseur,
   deux pistes, lecture sur place). GPUI ne propose que deux champs texte
   `Début`/`Fin`, et un bouton `Modifier l'extrait` qui oblige à sortir de
   l'état préparé pour changer la moindre borne. **Son : corrigé au lot 3B**
   (pistes, zoom, poignées, curseur, préécoute) ; le mème reste au lot 4.
   Les autres écarts de cette liste sont l'état de l'audit initial : les lots 1
   et 2 ont livré les modes exclusifs, la carte URL partagée et les deux
   plages.
2. **Fichier et URL ne sont pas des modes.** Tauri choisit l'un **ou** l'autre
   (URL dans une seconde modale). GPUI affiche les deux en permanence ; si les
   deux sont remplis, l'URL gagne silencieusement (`imports.rs:172-221`).
3. **Une seule paire début/fin, pour deux fonctions.** Tauri a une plage de
   **téléchargement** (obligatoire au-delà de 5 min) puis une fenêtre de
   **découpe** ≤ 20 s / 10 s. GPUI n'a qu'une paire, appliquée après avoir
   téléchargé **tout** le média : impossible de borner un téléchargement long.
4. **Le parcours URL de référence existe déjà dans GPUI, mais pas pour les
   boards.** `ui/chat_video.rs` fait détection/installation de yt-dlp, formats,
   plage > 5 min, progression et annulation. L'ajout des boards utilise à la
   place `imports.rs` (`--dump-single-json`) : pas d'installation, pas de
   formats, pas de progression.
5. **La publication et l'édition ne ferment pas la modale.** Les dialogues
   génériques affichent `overlay.success`, mais `board_import.rs` et
   `board_editor.rs` ne le lisent pas ; `publish_import` renvoie `Null`, donc la
   modale reste ouverte, sans confirmation. Un second clic échoue sur un
   fichier déjà supprimé.
6. **Les droits et les limites ne sont pas ceux de Tauri.** GPUI réserve
   l'édition/suppression à l'auteur ou à `can_manage()`, et `can_manage()` lit
   le niveau du **salon actif**, pas celui du salon des boards. Tauri laisse
   tout rédacteur éditer un son, et éditer un mème ; seule la suppression d'un
   mème est réservée à l'auteur/modérateur.

## Preuves et limites de l'audit

- **Aucune capture Tauri de la modale d'ajout** n'est présente dans le dépôt.
  `sion-gpui/artifacts/reference/soundboard.png` et `memeboard.png` montrent les
  panneaux, pas l'ajout. Les lignes visuelles de ce document sont donc tirées du
  **code et des styles Tauri**, pas d'une capture Tauri ; elles ne pourront être
  cochées qu'après une capture Tauri fournie par l'utilisateur ou produite par
  un run Tauri.
- Captures GPUI fraîches, regardées :
  `sion-gpui/artifacts/imports-nov8/import-soundboard-ready.png` et
  `import-memeboard-ready.png` (17 novembre, 01:54-01:55). Elles montrent :
  titre, limite, ligne fichier, ligne URL, nom+emoji, catégorie, `Début`/`Fin`
  numériques, volume (son), puis `Extrait prêt` et le pied
  `Annuler / Modifier l'extrait / Tester / Ajouter à la bibliothèque`. Aucune
  waveform, aucune timeline, aucune lecture dans la modale ; le mème n'a qu'une
  vignette statique.
- Les captures `sion-gpui/artifacts/parity/import-*.png` datent du 6 novembre
  et affichent encore « 15 secondes » pour la vidéo alors que le code courant
  borne à 10 s : **ne pas s'en servir comme preuve de l'état actuel**.
- Aucun test sur le serveur réel, aucun envoi réel : les critères ci-dessous
  sont vérifiables par tests purs et par le harnais de prévisualisation, pas par
  une mutation Matrix.

## Tableaux de parité

Légende : `Présent` = comportement et règle conformes ; `Partiel` = présent mais
incomplet ; `Absent` = non porté ; `Écart` = présent avec une règle différente ;
`Visuel` = structure ou copie différente.

### 1. Ajout d'un son (Soundboard)

| # | Comportement Tauri | Tauri (fichier:ligne) | GPUI (fichier:ligne) | État / écart | Critère vérifiable |
|---|---|---|---|---|---|
| S1 | Bouton Ajouter dans le champ de recherche, seulement si l'utilisateur peut écrire dans le salon de la soundboard ; ouvre la modale. | `src/components/chat/SoundboardPanel.tsx:182`, `:394-397`, `:545-552` | `sion-gpui/src/ui/boards.rs:228-235`, `:262-275` ; `sion-gpui/src/backend.rs:3314-3318` | `Présent`, mais le `+` GPUI n'a ni infobulle ni libellé accessible. | `add-soundboard` présent si `peut_ecrire`, absent sinon ; infobulle FR/EN = `soundboard.upload`. |
| S2 | Titre « Ajouter un son à la soundboard » (ou « Éditer le son »). | `SoundboardUploadModal.tsx:179-181` | `sion-gpui/src/ui/board_import.rs:151-160` ; `board_editor.rs:175-179` | `Visuel` : GPUI affiche « Ajouter un son », sans « à la soundboard ». | Le titre rend exactement `soundboard.uploadTitle` dans les deux catalogues. |
| S3 | Rappel de limite : « 20 s au plus, découpé et allégé automatiquement si nécessaire. » | `SoundboardUploadModal.tsx:187` | `board_import.rs:162-166` ; clé `gpui.importLimitsSound` | `Visuel` : GPUI expose « 1 Mio maximum » et omet la découpe/allègement automatique. | Le texte est exactement `soundboard.limits`, sans mention d'octets. |
| S4 | Deux modes exclusifs : « Depuis un fichier » / « Depuis un lien ». Le mode lien ouvre une **seconde modale de 500 px** ; la modale principale devient `inert`/`aria-modal=false`. | `SoundboardUploadModal.tsx:174`, `:185-211`, `:354-366` | `board_import.rs:167-217` ; `imports.rs:172-221` | `Absent` : fichier et URL sont toujours visibles ; si les deux sont remplis, l'URL gagne sans le dire. | Un seul mode visible ; changer de mode vide l'autre source ; carte URL 500 ± 2 px ; aucun envoi ne peut partir sur une source ambiguë. |
| S5 | Le sélecteur n'accepte que `audio/*`, rejette le reste avec un message localisé, refuse les entrées > 30 Mo et remet l'input à zéro. | `SoundboardUploadModal.tsx:111-128`, `:202-208` | `imports.rs:97-101` | `Absent` : `rfd` sans filtre, aucun contrôle de type ni de taille, erreur générique du sondeur. | Choisir un `.txt` ou un `.mp4` affiche `soundboard.errorNotAudio` et laisse `source` vide ; un fichier > 30 Mo est refusé avant décodage. |
| S6 | Nom du fichier affiché, tronqué, avec le nom complet en infobulle. | `SoundboardUploadModal.tsx:197-201` | `board_import.rs:182-195` | `Partiel` : troncature OK, pas d'infobulle avec le chemin complet. | Ellipse visible ; survol affiche le nom complet. |
| S7 | À la sélection : efface l'ancienne région et l'ancien aperçu, puis préremplit le nom depuis le fichier (sans extension, **60** caractères) seulement si le nom est vide. | `SoundboardUploadModal.tsx:123-127` | `imports.rs:113-122` ; `ui/mod.rs:2239-2243` | `Écart` : GPUI préremplit sur **40** caractères pour le son. | Un nom de fichier de 70 caractères donne 60 caractères, et un nom déjà saisi n'est jamais écrasé. |
| S8 | Champ Nom (ajout et édition) limité à **60** caractères. | `SoundboardUploadModal.tsx:218-224` | `board_import.rs:218-228` ; `board_editor.rs:190-197` ; `imports.rs:343-346` ; `sion-matrix/src/sion.rs:110-112` | `Écart` : GPUI accepte jusqu'à 128, puis le cœur tronque silencieusement à 60. | La saisie s'arrête à 60 (ou est refusée) ; aucune troncature silencieuse à l'envoi. |
| S9 | Bouton emoji (défaut 🔊, sélecteur ancré de 300 px, bouton × pour effacer. | `SoundboardUploadModal.tsx:226-249`, `:340-352` | `board_import.rs:229-256` ; `board_editor.rs:98-123` | `Partiel` : sélecteur présent, **pas de × dans l'ajout** ; libellé « Emoji » codé en dur (`board_import.rs:235`). | Après choix, × revient à 🔊 ; le libellé vient d'une clé FR/EN ; le panneau est ancré sous le bouton, hauteur 300 px. |
| S10 | Catégorie libre avec suggestions (`datalist`) des catégories existantes, **voix exclues**. | `SoundboardUploadModal.tsx:252-264` ; `SoundboardPanel.tsx:547` | `board_import.rs:258-262`, `:101-113` ; `board_editor.rs:37-42` | `Partiel` : liste déroulante au lieu d'un `datalist` ; GPUI alimente les suggestions avec **tous** les `sounds`, y compris `kind == "voice"`. | Taper une nouvelle catégorie l'accepte ; la liste propose les catégories existantes ; aucune suggestion « Voix » ; le cœur normalise `A / B` en `A/B`. |
| S11 | Pour un son généré (TTS), badge « TTS » + modèle affiché dans l'éditeur. | `SoundboardUploadModal.tsx:266-277` | `board_editor.rs:166-208` (aucun badge) | `Absent` : `Son.tts_model` existe (`sion-matrix/src/sion.rs:47`) mais n'est pas rendu. | Une fixture avec `ttsModel` affiche le badge et le libellé du modèle, dans les deux langues. |
| S12 | Découpeur audio : waveform vue d'ensemble 600×80, zoom ±10 s quand le fichier est plus long, curseur, clic pour positionner, glisser le corps/les poignées, Lire/Pause, Lire la sélection, Fixer le début/la fin, minimum 0,3 s, maximum 20 s, readout. | `SoundboardUploadModal.tsx:279-287` ; `AudioTrimmer.tsx:122-374` | `board_import.rs:263-281` (champs texte seulement) | `Absent` : c'est le cœur du parcours Tauri. | Sonde `board-sound-trimmer` ; deux pistes 600×80 sur un fichier long ; glisser la poignée gauche change `start` ; le zoom apparaît sur un long fichier ; le readout affiche `0:00–0:20 · 20.0 s / 20 s max` ; une sélection < 0,3 s est refusée/clampée. |
| S13 | Volume 0–3 par pas de 0,05, pourcentage, et bouton Tester qui écoute avec ce gain. | `SoundboardUploadModal.tsx:289-323` | `board_import.rs:282-303` ; `board_editor.rs:209-247` | `Partiel` : le slider existe, mais la préécoute n'arrive qu'**après** préparation et ouvre le lecteur plein écran (`listen_import`) ; un slider + champ texte permettent une valeur hors bornes (refusée seulement à l'envoi). | Slider 0–3, pas 0,05, readout % ; Tester auditionne la fenêtre choisie avec le gain, avant tout encodage, sans quitter la modale. |
| S14 | Envoi autorisé si `(édition ou fichier) && nom non vide && !busy`. | `SoundboardUploadModal.tsx:161` | `board_import.rs:59-72`, `:385` | `Écart` : GPUI exige en plus une plage valide et une source **ou** une URL ; l'URL l'emporte si les deux sont remplies. | `Préparer` est désactivé sans source ; aucune source ambiguë ; `Ajouter` désactivé sans nom. |
| S15 | À l'envoi : si la fenêtre couvre tout le fichier, dure ≤ 20 s et le fichier ≤ 1 Mio, **garder l'original** (format/qualité) ; sinon découper et réencoder en Opus. | `SoundboardUploadModal.tsx:136-152` ; `src/services/audioTrim.ts:40-79` | `imports.rs:269-282` (toujours `encode_audio` Opus 64 kbit/s) | `Écart` : GPUI réencode toujours, même un petit MP3 complet ; perte de qualité et changement de format. | Test pur : un clip complet ≤ 20 s/≤ 1 Mio publie les octets et le mime d'origine ; un clip hors fenêtre publie un Opus. |
| S16 | Après succès : fermer la modale et rafraîchir la liste. | `SoundboardUploadModal.tsx:153-154` ; `SoundboardPanel.tsx:550` | `imports.rs:425-427` ; `backend.rs:2275` ; `ui/mod.rs:2266-2267` ; `board_import.rs` (aucun rendu de `success`) | `Absent` : la modale reste ouverte, sans confirmation ; un second clic échoue sur le fichier déjà supprimé. | Après publication, `board-import-dialog` absent sous 1 s, liste +1, aucun second événement possible. |
| S17 | Erreur affichée sous le formulaire, effacée à la tentative suivante. | `SoundboardUploadModal.tsx:328` | `board_import.rs:344-346` | `Présent`. | Message localisé visible, puis absent après nouvelle tentative. |
| S18 | Pendant l'envoi : bouton « … », tous les contrôles désactivés. | `SoundboardUploadModal.tsx:332-337` | `board_import.rs:396-415` | `Partiel` : libellé « Préparation… » et `Noop`, pas de spinner. | Tous les champs/boutons sont désactivés ; le bouton cliqué montre l'activité. |
| S19 | Si yt-dlp manque : bouton « Installer yt-dlp » avec pourcentage, puis analyse possible. | `ExternalAudioImport.tsx:42-68`, `:109-124` | `imports.rs:131-149` (erreur seulement) ; `sion-gpui/src/tools.rs:107` (installateur existant, non utilisé) | `Absent` : l'utilisateur reçoit « yt-dlp doit être installé » sans bouton. | yt-dlp absent → bouton Installer ; progression 0–100 ; après installation, Analyser fonctionne. |
| S20 | URL : champ + Analyser (Entrée), titre et durée affichés, **téléchargement seulement après analyse**, sonde annulée si l'URL change ou à la fermeture. | `ExternalAudioImport.tsx:70-87`, `:126-147`, `:163-168` | `imports.rs:131-149` ; `board_import.rs:198-217` ; `ui/dialogs.rs:446-462` | `Écart` : GPUI remplit le nom et la fin mais n'affiche ni titre ni durée ; **Entrée déclenche `Submit` (Préparer), pas Analyser** ; **Préparer est possible sans Analyser** ; aucune annulation au changement d'URL (la fermeture annule via `CancelOperation`). | Entrée dans le champ URL lance Analyser ; titre + durée visibles ; Préparer désactivé tant que l'URL n'est pas analysée ; modifier l'URL annule la sonde. |
| S21 | Au-delà de 5 min : plage de téléchargement explicite obligatoire, analyse `ss`/`mm:ss`/`hh:mm:ss`, téléchargement de la seule section, garde 40 Mo. | `ExternalAudioImport.tsx:8`, `:89-92`, `:149-161` ; `src-tauri/src/lib.rs:2301-2338` | `imports.rs:150-152`, `:211-220` ; `ui/chat_video.rs:87-95`, `:296-347` | `Écart majeur` : une seule paire début/fin, appliquée après téléchargement **complet** ; pas de seuil 5 min, pas de plage de téléchargement, pas de garde 40 Mo. | > 300 s : plage grossière exigée avant téléchargement ; fenêtre de découpe ≤ 20 s séparée ; téléchargement refusé sans plage valide ; garde 40 Mo. |
| S22 | Barre de phase (analyse/téléchargement), erreur, annulation réelle à la fermeture. | `ExternalAudioImport.tsx:94-107`, `:137-170` | `ytdlp.rs:27-59`, `:93-99` ; `imports.rs:186-220`, `:271` ; `backend.rs:1269-1273` | `Partiel` : les callbacks de progression existent mais sont passés à `None` ; la fermeture annule yt-dlp, **pas l'encodage audio** (drapeau local `AtomicBool`). | Progression 0–100 pendant le téléchargement ; fermer pendant le téléchargement supprime le `.part` ; fermer pendant l'encodage s'arrête < 1 s et supprime la sortie. |
| S23 | La modale URL fait 500 px. | `SoundboardUploadModal.tsx:356` | `board_import.rs:426` (560 px pour tout) | `Visuel`. | Carte URL 500 ± 2 px. |
| S24 | Le fond ne ferme pas ; Annuler ferme et nettoie. | `SoundboardUploadModal.tsx:164-171`, `:333` | `board_import.rs:418`, `:353-358` | `Présent`. | Clic sur le scrim sans effet ; Annuler ferme et supprime le clip temporaire. |

### 2. Ajout d'un mème (Memeboard)

| # | Comportement Tauri | Tauri (fichier:ligne) | GPUI (fichier:ligne) | État / écart | Critère vérifiable |
|---|---|---|---|---|---|
| M1 | Bouton Ajouter seulement si l'utilisateur peut écrire (et hors Android). | `MemeboardPanel.tsx:409-413` | `ui/boards.rs:262-275` | `Présent` sur desktop ; pas d'infobulle sur le `+`. | `add-memeboard` présent pour un rédacteur, absent en lecture seule ; infobulle FR/EN. |
| M2 | Titre « Ajouter un meme » ; limite « 10 s au plus, découpé et allégé automatiquement. Il apparaîtra par-dessus l'écran de tout le salon vocal. » | `MemeboardPanel.tsx:652-655` | `board_import.rs:156-166` ; clé `gpui.importLimitsMeme` | `Visuel` : GPUI omet la phrase sur l'overlay et expose « 3 Mio maximum ». | Texte exact `memeboard.limits`. |
| M3 | Deux modes « Depuis un fichier » / « Depuis un lien » ; le fichier accepte `video/*`, `image/gif`, `image/webp`. | `MemeboardPanel.tsx:657-671` | `board_import.rs:167-217` | `Absent` : pas de modes, pas de filtre d'acceptation. | Modes exclusifs ; le sélecteur filtre les trois types ; un `.txt` est refusé avec un message localisé. |
| M4 | À la sélection : **copier** la source dans le dossier média, analyser la durée, poser la région 0–min(10 s, durée), préremplir le nom (40 car.), ignorer une analyse périmée. | `MemeboardPanel.tsx:590-611` ; `src/services/memeboardService.ts:253-269` | `imports.rs:97-129` ; `ui/mod.rs:2222-2235` | `Écart` : GPUI garde le chemin d'origine (pas de copie) et n'affiche pas « Analyse de la vidéo… ». | Après sélection, la source est sous `cache/imports` en 0600 ; supprimer l'original ne casse pas la préparation ; le texte d'analyse s'affiche. |
| M5 | Nom (ajout et édition, max **40**), emoji défaut 🎬, sélecteur + bouton ×. | `MemeboardPanel.tsx:73-152` | `board_import.rs:218-256` ; `board_editor.rs:190-197` | `Écart` : pas de maximum 40, pas de × dans l'ajout. | 41e caractère refusé ; × revient à 🎬. |
| M6 | Catégorie libre avec suggestions. | `MemeboardPanel.tsx:156-166`, `:675` | `board_import.rs:258-262` | `Partiel` : liste déroulante au lieu de `datalist`. | Saisie libre acceptée ; suggestions présentes. |
| M7 | Découpeur vidéo : image au curseur, vue d'ensemble + zoom, glisser la sélection/les poignées, clic pour le curseur, Lire/Pause, Fixer début/fin, flèches ±1/10/100 ms + Home/End, minimum 500 ms, maximum 10 s. | `MemeboardPanel.tsx:680-690` ; `MemeTrimmer.tsx:62-312` | `board_import.rs:263-281` | `Absent`. | Sonde `board-meme-trimmer` ; l'image change quand on déplace le curseur ; les pistes font 240 px ; une sélection < 500 ms ou > 10 s est clampée ; les flèches ajustent la borne. |
| M8 | « Tester chez moi » prépare puis lit le clip **dans la modale** (zone 240 px), sans perdre le formulaire. | `MemeboardPanel.tsx:621-633`, `:680-690` ; `MemeTrimmer.tsx:281-285` | `board_import.rs:451-475` (`start_player_gain` → overlay Player plein écran) | `Écart majeur` : Tester remplace la modale par le lecteur plein écran ; retour obligatoire pour envoyer. | Tester lit dans la zone du découpeur, la modale reste ouverte, la lecture s'arrête à la fermeture. |
| M9 | Le clip préparé est gardé pour la même source/région : Tester puis Envoyer n'encodent qu'une fois. | `MemeboardPanel.tsx:572-573`, `:613-619` | `board_import.rs:451-475` ; `build-scripts/check-gpui-imports.py:83` | `Présent` (mtime inchangé entre Test et Envoi). | Le fichier préparé n'est pas réencodé par Tester ; `mtime` identique. |
| M10 | Affiche la durée **et le poids** du clip préparé. | `MemeboardPanel.tsx:692-699` | `board_import.rs:336-342` | `Écart` : GPUI n'affiche que la durée. | Ligne `2.5 s · 1.2 Mo`, valeurs issues du JSON préparé. |
| M11 | Envoi : nom facultatif (défaut « meme »), emoji/catégorie, fichier + vignette ; après succès, fermer et rafraîchir. | `MemeboardPanel.tsx:635-645` ; `memeboardService.ts:301-340` ; `:543` | `imports.rs:343-346`, `:362-364` ; (fermeture : cf. S16) | `Écart` : GPUI **exige** un nom non vide et ≤ 128 (Tauri accepte vide → « meme », max 40) ; ne ferme pas. | Nom vide publie « meme » ; 41e caractère refusé ; modale fermée après succès. |
| M12 | Lien : modale `ExternalVideoImport` avec installation yt-dlp, résolutions + tailles, limite serveur, note de compression, progression, annulation ; le téléchargement n'est possible qu'après analyse. | `MemeboardPanel.tsx:715-724` ; `ExternalVideoImport.tsx:79-132`, `:191-260` | `imports.rs:191-220` ; `board_import.rs:198-217` | `Écart majeur` : pas de formats ni de tailles, pas de choix de qualité (720p fixe), pas de progression, pas d'installation ; Préparer peut télécharger sans analyse. | Analyser affiche les résolutions/tailles ; choisir 360p passe `height=360` à yt-dlp ; barre de progression ; bouton Installer si absent ; Préparer désactivé avant analyse. |
| M13 | Textes de phase « Analyse de la vidéo… », « Préparation… », « Envoi… ». | `MemeboardPanel.tsx:677-679`, `:607`, `:629`, `:642` | `board_import.rs:396-415`, `:344-346` | `Visuel` : un seul « Préparation… ». | Chaque phase a son libellé, visible dans la capture. |
| M14 | Modale de 560 px. | `MemeboardPanel.tsx:651` | `board_import.rs:426` | `Présent`. | Largeur 560 ± 2 px. |

### 3. Édition, droits et limites

| # | Comportement Tauri | Tauri (fichier:ligne) | GPUI (fichier:ligne) | État / écart | Critère vérifiable |
|---|---|---|---|---|---|
| E1 | Édition d'un son : préremplit nom, catégorie, emoji, gain. | `SoundboardUploadModal.tsx:53-56` | `ui/dialogs.rs:342-376` | `Présent`. | Les quatre champs sont préremplis depuis `Son`. |
| E2 | Édition d'un son : pas de fichier, pas d'URL, pas de découpeur. | `SoundboardUploadModal.tsx:185` | `board_editor.rs:166-208` | `Présent`. | Aucun bouton fichier/URL dans l'éditeur. |
| E3 | Édition d'un son : Enregistrer reste actif même sans changement. | `SoundboardUploadModal.tsx:161` | `board_editor.rs:32-36` | `Écart` : GPUI exige `changed` pour les deux types. | Modifier puis revenir à la valeur initiale laisse Enregistrer actif pour un son. |
| E4 | Édition d'un mème : Enregistrer exige un changement. | `MemeboardPanel.tsx:176-177` | `board_editor.rs:32-36` | `Présent`. | Sans changement, bouton désactivé. |
| E5 | Badge TTS dans l'édition d'un son. | `SoundboardUploadModal.tsx:266-277` | `board_editor.rs:166-208` | `Absent`. | Fixture `ttsModel` → badge + modèle. |
| E6 | Largeur 560 (son) / 420 (mème). | `SoundboardUploadModal.tsx:177` ; `MemeboardPanel.tsx:193` | `board_editor.rs:308` | `Présent`. | `board-edit-dialog` 560/420 ± 2 px. |
| E7 | Actions de carte son : édition **et** suppression pour tout rédacteur. | `SoundboardPanel.tsx:503-508` | `ui/boards.rs:79-95` (`sender == moi` ou `can_manage`) | `Écart de règle` : GPUI restreint à l'auteur/modérateur. | Fixture d'un son d'un autre auteur, utilisateur rédacteur non modérateur → crayon et corbeille visibles (comportement Tauri). |
| E8 | Actions de carte mème : édition pour tout rédacteur ; suppression pour l'auteur ou un modérateur. | `MemeboardPanel.tsx:329-334`, `:476`, `:510-512` | `ui/boards.rs:79-95` (même restriction auteur/modérateur pour les deux) | `Écart de règle` : le crayon disparaît pour le mème d'un autre. | Mème d'un autre auteur, rédacteur non modérateur → crayon visible, corbeille absente. |
| E9 | Le niveau de modération est celui du salon des boards. | `MemeboardPanel.tsx:330` (`getMemberPowerLevel(roomId, moi)`) | `ui/mod.rs:2759-2765` (`can_manage` lit `active_room`) | `Écart + bug` : un modérateur du board peut ne voir aucune action si le salon actif est un autre salon. | Fixture : modérateur du board, salon actif sans droits → actions visibles. |
| E10 | Libellés d'édition : « Enregistrer », « Enregistrement… » (mème), « Envoyer » (son). | `MemeboardPanel.tsx:200-202` ; `SoundboardUploadModal.tsx:334-336` | `board_editor.rs:270-292` (`channels.save`, `memeboard.saving` pour les deux) | `Visuel` : le son utilise le libellé de busy du mème ; pas de clé dédiée. | Libellé et état busy conformes aux clés Tauri, pour chaque type. |
| E11 | Après une édition réussie : fermer la modale et rafraîchir la liste. | `SoundboardPanel.tsx:563-570` ; `MemeboardPanel.tsx:546-552` | `board_editor.rs:252-294` ; `ui/mod.rs:2266-2267` (`success` non rendu, pas de fermeture) | `Absent` : la modale d'édition reste ouverte, sans confirmation. | Après Enregistrer, `board-edit-dialog` absent sous 1 s et la carte reflète la nouvelle valeur. |

### 4. Visuel et structure

| # | Comportement Tauri | Tauri (fichier:ligne) | GPUI (fichier:ligne) | État / écart | Critère vérifiable |
|---|---|---|---|---|---|
| V1 | Carte 560 px (son, mème), 500 px (URL son et URL mème), padding 20, rayon 16, gap 12, max-height viewport−32, corps défilant, pied à droite. | `boardImportStyles.ts:9-15` ; `SoundboardUploadModal.tsx:177`, `:356` ; `MemeboardPanel.tsx:651` ; `ExternalVideoImport.css:12-16` | `board_import.rs:426-447` | `Partiel` : 560 partout, pas de carte URL 500 ; le corps défile dans une zone de hauteur viewport−76. | Largeurs 560/500/560 ± 2 ; padding/rayon/gap vérifiés au pixel ; pied contenu. |
| V2 | Champs : padding 8/10, rayon 10, texte 13 px ; boutons 8/14, rayon 10, semibold 13 px ; désactivé à 0,5. | `boardImportStyles.ts:17-28` | `board_import.rs:82-100`, `:5-25` | `Visuel` : champs GPUI plus compacts (`py(4)` + `Input` naturel), pas de placeholder ; boutons proches. | Hauteur de champ ≥ 32 px, placeholder visible, contraste et rayon conformes à la capture Tauri. |
| V3 | Ordre : limite → modes fichier/lien → nom+emoji → catégorie → découpeur → gain (son) / analyse+découpeur (mème) → erreur → pied. | `SoundboardUploadModal.tsx:183-330` ; `MemeboardPanel.tsx:653-712` | `board_import.rs:147-417` | `Visuel` : ordre GPUI = fichier → URL → nom+emoji → catégorie → début/fin → gain → aperçu → pied ; deux lignes de source au lieu d'une rangée de modes. | Capture côte à côte : même ordre de blocs que Tauri ; aucune ligne URL permanente en mode fichier. |
| V4 | Pied son : Annuler + Envoyer. Pied mème : Annuler + Tester + Envoyer. | `SoundboardUploadModal.tsx:332-337` ; `MemeboardPanel.tsx:704-711` | `board_import.rs::render_board_import` (pied) | `Présent` : Envoyer est toujours au pied (un clic prépare+publie, libellés `importPreparing`/`importPublishing`), Tester mème toujours au pied avant lui ; « Modifier l'extrait » ne reste qu'une fois un clip préparé (échec/Tester). Voie debug `Préparer l'extrait` en aperçu seulement. | Pied = 2 boutons (son) / 3 (mème) aux libellés Tauri ; aucun bouton de préparation visible en production. |
| V5 | Aperçu son : waveform 80 px (vue d'ensemble + zoom si long). Aperçu mème : image vidéo 240 px, mise à jour au curseur. | `AudioTrimmer.tsx:19`, `:308-344` ; `MemeTrimmer.tsx:22`, `:279-286` | `board_import.rs:305-342` (vignette statique 130 px) | `Absent` : aucune surface de découpe ; seule une vignette statique apparaît après préparation. | Waveform 600×80 (son) ; zone vidéo 240 px (mème) ; l'image change au déplacement du curseur. |
| V6 | Le sélecteur d'emoji est ancré sous le bouton, 320×300 px, et se ferme au clic extérieur. | `SoundboardUploadModal.tsx:75-86`, `:340-352` | `ui/emoji.rs` (cible `BoardField`) | `À vérifier` : mécanisme présent, pas de preuve pixel dans cet audit. | `board-import-emoji` ouvre un panneau 320×300 contenu dans la fenêtre, fermeture au clic extérieur. |
| V7 | Textes : titre, limite, « Envoyer », « Tester chez moi », « Depuis un fichier/lien ». | `SoundboardUploadModal.tsx:179-195`, `:334` ; `MemeboardPanel.tsx:652-659`, `:707` | `board_import.rs:156-166`, `:384`, `:373` | `Visuel` : titre son raccourci, limite différente, `soundboard.upload` au lieu de `uploadTitle`, « Tester » au lieu de « Tester chez moi ». | Comparaison de chaînes avec les catalogues Tauri, aucune chaîne codée en dur. |
| V8 | La carte mème affiche l'emoji choisi devant le nom. | `MemeboardPanel.tsx:503-505` | `ui/boards.rs:554-558` (préfixe `🎬` codé en dur) | `Visuel` : un mème importé avec 😂 reste affiché avec 🎬. | Fixture mème avec emoji 😂 : la carte commence par 😂, pas par 🎬. |
| V9 | La carte son affiche le badge TTS et le modèle quand le son en porte un. | `SoundboardPanel.tsx:484-498` | `ui/boards.rs:544-567` (aucun badge) | `Absent` : `Son.tts_model` n'est pas rendu sur la carte. | Fixture son avec `tts_model` : badge « TTS » + modèle visibles, FR/EN. |

## Lots séquentiels

Chaque lot doit laisser l'arbre **compilable** et les tests verts. Commandes de
sortie :

```sh
bash build-scripts/run-gpui.sh --check
bash build-scripts/run-gpui.sh --test -- --test-threads=1
```

Rappels : pas de `ffmpeg`/`ffprobe` en processus (bibliothèque `sion-video`
uniquement) ; pas de `git add -A`, pas de `stash`, pas de `checkout` d'un fichier
entier ; ne pas toucher aux fichiers pins/chat/rich_text/components surveillés
par l'autre exécuteur (barre de défilement).

### Lot 1 — Orchestration et règles d'import

**But** : un seul modèle d'import, des règles Tauri, une publication qui ferme.

Fichiers : `sion-gpui/src/imports.rs`, `sion-gpui/src/ui/dialogs.rs`,
`sion-gpui/src/ui/mod.rs`, `sion-gpui/src/backend.rs`,
`sion-gpui/assets/locales/{fr,en}.json`, tests dans `imports.rs`.

- Créer un état `ImportDraft` dans `overlay.data` : `source_staged`, `url`,
  `title`, `duration`, `download_range`, `clip_range`, `prepared_key`, `phase`,
  `progress`, `cancel`. Le formulaire ne porte plus que les métadonnées.
- Copier le fichier choisi dans `cache/imports/source-<uuid>.<ext>` (0600),
  sonder la copie, puis supprimer **la copie stagée** à la fermeture — jamais le
  fichier d'origine de l'utilisateur.
- Règles de plage : minimum 0,3 s (son) / 0,5 s (mème), maximum 20 s / 10 s,
  `end > start`, `end ≤ durée source` ; tests purs sur les bornes et les valeurs
  non finies.
- Règle « garder l'original » du son : fenêtre complète + durée ≤ 20 s +
  taille ≤ 1 Mio → publier les octets/mime d'origine ; sinon encoder en Opus.
- Passer `job.cancellation()` à `encode_audio` (remplacer le drapeau local
  `imports.rs:271`) et supprimer la sortie partielle sur annulation.
- Après publication, renvoyer un marqueur (`import_published`) et faire fermer
  la modale par `ui/mod.rs` ; afficher un toast, supprimer le clip préparé,
  ignorer un second clic.
- Limites de nom : 60 (son) / 40 (mème) dans le formulaire et à la publication ;
  auto-nom 60/40 ; normalisation de catégorie par le cœur (déjà faite).
- Remplacer « Emoji » codé en dur et les textes de titre/limite par les clés
  FR/EN.

**Critère de sortie** : `--check` vert ; `--test` vert ; `check-gpui-imports.py`
vert ; tests `range`, `keep_original`, `name_limit` ajoutés.

### Lot 2 — Panneau URL partagé (fichier/lien, yt-dlp, progression)

**But** : le parcours URL de Tauri, réutilisé des deux côtés, sans réécrire
yt-dlp.

Fichiers : nouveau `sion-gpui/src/ui/external_import.rs` (ou `board_url.rs`),
`sion-gpui/src/ui/chat_video.rs` (extraire/réutiliser `Info`, `Step`,
détection/installation), `sion-gpui/src/imports.rs`,
`sion-gpui/src/ui/board_import.rs`, locales.

- Réutiliser `chat_video::Info` (`title`, `duration`, `options`, `preferred`,
  `range`) et les étapes `Detect`/`Install`/`Probe` ; ne pas dupliquer
  l'installateur ni le parseur de formats. Pour le mème, `Download` peut être
  repris tel quel ; pour le son, remplacer la partie vidéo par `ytdlp::audio`
  (audio seul, garde 40 Mo).
- Ajouter un vrai choix de mode `Fichier | Lien` ; en mode lien, masquer les
  champs fichier et ouvrir une carte de 500 px (comme les deux modales URL de
  Tauri).
- Afficher titre, durée et, pour le mème, les résolutions/tailles + qualité
  choisie ; pour le son, `ytdlp::audio` avec garde 40 Mo.
- Plage de téléchargement séparée : si durée > 300 s, exiger `start`/`end`
  avant tout téléchargement ; afficher l'aide `extAudio.longHint`. Ne pas
  utiliser `--download-sections` (ffmpeg interdit) : télécharger puis couper
  avec `sion-video`, et le dire dans l'UI.
- Brancher la progression (`PercentCallback`) sur une barre 0–100 et
  l'annulation sur `CancelOperation`/`CancelChatVideo` ; fermer pendant le
  téléchargement doit tuer le processus et supprimer le `.part`.
- Entrée dans le champ URL = Télécharger (même geste, sonde et gardes
  internes) ; la vidéo garde « Choisir la qualité… » comme sonde seule.

**Critère de sortie** : fixture `chat-video-ytdlp.py` ; absence de yt-dlp →
bouton Installer ; probe → options ; > 300 s → plage exigée ; progression
visible ; annulation propre ; `--check`/`--test` verts.

### Lot 3 — Découpeur audio + modale son

**But** : le parcours son de Tauri, à l'identique.

Fichiers : nouveau `sion-gpui/src/ui/audio_trim.rs`,
`sion-gpui/src/ui/board_import.rs`, `sion-gpui/src/ui/mod.rs`,
`sion-gpui/src/media.rs` si la lecture d'une plage manque.

- Décoder les peaks par `Decoder::decode_audio` (mono/stéréo 48 kHz) avec une
  borne de durée/taille ; fonction pure `peaks(samples, buckets, range)` +
  tests (600 buckets, plage vide, écrêtage).
- Deux pistes `WaveLane` 600×80 : vue d'ensemble et zoom ±10 s ; sélection
  peinte, parties hors sélection assombries, curseur ambre.
- Interactions : glisser le corps, les poignées, clic pour recentrer/placer le
  curseur, Lire/Pause (curseur), Lire la sélection, Fixer le début/la fin ;
  minimum 0,3 s, maximum 20 s, clamp pendant le geste.
- Remplacer les champs `start`/`end` du son par le découpeur (la valeur reste
  la source de vérité) et supprimer l'étape « Modifier l'extrait ».
- Brancher le gain 0–3 sur la préécoute de la sélection ; Tester doit
  auditionner **avant** tout encodage.
- Ajouter le bouton × de l'emoji et les libellés localisés.

**Critère de sortie** : `board-sound-trimmer` mesuré ; glisser la poignée
gauche change `start` et le readout ; le clip complet ≤ 20 s/≤ 1 Mio n'est pas
réencodé ; check visuel son vert.

### Lot 4 — Découpeur vidéo + modale mème

**But** : le parcours mème de Tauri, avec image au curseur et essai sur place.

Fichiers : nouveau `sion-gpui/src/ui/meme_trim.rs`,
`sion-gpui/src/ui/board_import.rs`, `sion-gpui/src/ui/mod.rs`,
`sion-gpui/src/video_loader.rs` (helper « première image à t »).

- Extraire une image à `t_ms` par `Decoder::video` avec `offset_ms` et arrêt
  après la première trame ; debounce 120 ms ; conversion en `RenderImage`.
- Zone 240 px : image au curseur ou lecteur intégré pour l'essai ; deux pistes
  (vue d'ensemble + zoom), sélection, poignées, curseur, clavier
  ±1/10/100 ms + Home/End, minimum 500 ms, maximum 10 s.
- « Tester chez moi » : préparer puis lire **dans la zone du découpeur** (pas
  l'overlay Player plein écran), arrêter à la fermeture, conserver le clip
  préparé pour Envoyer.
- Afficher durée + poids du préparé ; envoyer puis fermer/rafraîchir comme au
  lot 1.
- Réutiliser les formats/qualités du lot 2 pour le lien.

**Critère de sortie** : `board-meme-trimmer` mesuré ; l'image change au
déplacement ; Test reste dans la modale ; 10 s/500 ms clampés ; poids affiché ;
check visuel mème vert.

### Lot 5 — Édition, droits et copie

**But** : ce que l'utilisateur voit et peut faire sur une carte existante.

Fichiers : `sion-gpui/src/ui/board_editor.rs`, `sion-gpui/src/ui/boards.rs`,
`sion-gpui/src/ui/mod.rs`, locales.

- Badge TTS + modèle dans l'édition d'un son (fixture `tts_model`).
- Règle de changement : son → Enregistrer actif sans changement ; mème →
  changement obligatoire.
- Droits : calculer le niveau de puissance **du salon des boards** (ne plus
  lire `active_room`) ; reproduire Tauri — son éditable/supprimable par tout
  rédacteur ; mème éditable par tout rédacteur, supprimable par l'auteur ou un
  modérateur. Si l'utilisateur préfère garder la restriction actuelle, le dire
  explicitement et cocher l'écart comme assumé.
- Libellés : titres, limites, « Envoyer », « Tester chez moi », « Enregistrer »,
  busy du son distinct de celui du mème ; infobulles des `+`.

**Critère de sortie** : fixtures deuxième auteur + modérateur ; crayon/corbeille
conformes ; badge TTS visible ; chaînes FR/EN exactes.

### Lot 6 — Vérifications et clôture

**But** : prouver le contrat, pas seulement compiler.

Fichiers : `build-scripts/check-gpui-imports.py`,
`build-scripts/verify-gpui-chat-appearance.sh` (branche `--imports-only`),
`sion-gpui/src/ui/preview.rs` (fixtures), `docs/parite-ajout-boards.md`.

- Étendre le check : modes exclusifs, filtre de fichier, installation yt-dlp,
  analyse (Entrée), plage > 5 min, progression, annulation, drag des deux
  découpeurs, aperçu son/mème, poids du préparé, × emoji, limites 60/40,
  fermeture après publication, absence de double envoi, droits, badge TTS.
- Ajouter `--imports-only` à `verify-gpui-chat-appearance.sh` et le faire
  tourner en FR **et** EN.
- Vérifier `check-gpui-translations.py`, `check-gpui-warnings.py` via
  `--check`, zéro `[panic]` dans les logs, captures regardées aux tailles
  1440×900 et 720×1137.
- Capturer la modale Tauri (son + mème + lien) avant de cocher les lignes
  `Visuel` ; sans cette capture, les laisser « à comparer ».
- Mettre à jour ce document (cases cochées, preuves, binaire daté) et
  `docs/suivi-gpui.md` en tête, sans toucher aux autres docs.

**Critère de sortie** : suite complète verte, zéro avertissement, captures
revues, chaque ligne du tableau cochée ou explicitement marquée « écart assumé »
avec son mécanisme.

## Checklist de clôture

- [x] **Lot 1** — orchestration : source stagée, plages, garde l'original,
  annulation, publication qui ferme, limites 60/40. Livré le 17 novembre :
  brouillon `ImportDraft` par compte/salon/job (`mode`, `source_staged`, `url`,
  `download_range`, `clip_range`, `prepared_key`, `phase`, `progress`,
  `cancel`), modes fichier/lien exclusifs, copie privée
  `cache/imports/source-<uuid>.<ext>` (0600) supprimée à la fermeture sans
  toucher à l'original, plages 0,3–20 s (son) / 0,5–10 s (mème) distinctes de
  la plage de téléchargement, règle « garder l'original » (fenêtre complète,
  ≤ 20 s, ≤ 1 Mio), `encode_audio` annulable par `job.cancellation()` et sortie
  partielle supprimée, publication qui renvoie `import_published` et ferme la
  modale en supprimant les temporaires, édition qui ferme au succès, limites de
  nom 60/40. Preuves : `imports::tests` (9 tests, dont `range`,
  `keep_original`, `name_limit`, staging 0600), `check-gpui-imports.py` FR
  (mème + son), `run-gpui.sh --check` 0 avertissement,
  `--test -- --test-threads=1` 317 passed. Restent au lot 2 : UI de la plage
  de téléchargement > 5 min et installation/analyse yt-dlp.
- [x] **Lot 2** — URL partagée : modes fichier/lien, installation yt-dlp,
  formats, plage > 5 min, progression, annulation, Entrée = Analyser. Livré le
  17 novembre : modes exclusifs avec carte URL de 500 px ; détection et
  installation de yt-dlp (`chat_video::detect`, `tools::install_ytdlp`) ;
  analyse `--dump-json` avec titre, durée, résolutions/tailles et estimation
  audio (`video_import_formats::resume` → `audio_size`) ; Entrée dans le champ
  URL lance Analyser, jamais Préparer ; au-delà de 300 s la plage de
  téléchargement est exigée avant tout téléchargement (aide `longHint`) ;
  progression 0–100 et annulation réelle (yt-dlp tué, `.part` supprimé) ;
  garde **40 Mio** sur le son, par estimation avant téléchargement puis par
  `--max-filesize 40M` sur le fichier ; aucun `--download-sections` : le média
  long est téléchargé **entier** puis découpé localement par `sion-video`.
  Preuves : `check-gpui-imports.py` 6 scénarios verts (URL son FR+EN, URL
  mème, yt-dlp absent) — estimation `huge-audio` 50 000 000 > 40 Mio, bouton
  inerte, aucune source stagée ; journal yt-dlp de `http://a/long` :
  `--max-filesize 40M`, **aucun** `--download-sections`, puis source `.ogg`
  stagée de 9,5–10,5 s (téléchargement intégral + découpe locale) ;
  `check-gpui-video-import.py` FR et EN vert, y compris une sonde réelle
  annulée par un changement d'URL : appel `--dump-json` dans le journal, pid
  vivant au changement, processus disparu, `request=None`, et 5,2 s après le
  début (fixture à 5 s) aucun résultat tardif (`late_results` inchangé,
  `info`/`error` nuls, URL intacte), puis une vraie analyse du chat réussit.
  `run-gpui.sh --check` → 0 avertissement ; `--test -- --test-threads=1` →
  **328 passed, 0 failed, 5 ignored** ; `video_import_formats` 7/7 côté GPUI
  et 7/7 côté `sion-client` ; traductions 1199 clés ; binaire du 17 novembre
  **21:12:38**. Limites : la garde 40 Mo n'est prouvée que par l'estimation
  (la fixture ne produit jamais un fichier > 40 Mio, le refus
  `--max-filesize` n'est pas exercé) ; le téléchargement intégral d'une source
  longue coûte sa bande passante (l'UI l'annonce) ; harnais Xvfb/Lavapipe,
  aucun réseau, GPU ni envoi Matrix réels ; le scénario vidéo EN ne couvre que
  les formats (la branche FR exécute l'annulation de sonde). Diagnostic du
  faux échec `Champ vidéo non mis à jour : video-url` : le champ contenait
  exactement l'URL, `focus.url=true`, 79 événements de frappe, mais les 32
  caractères mettaient ~8,45 s à être traités (une trame par frappe, ~2,3
  trames/s sous Lavapipe) et le délai fixe de 8 s expirait ; les échecs
  `Contrôle instable` venaient des écritures partielles de
  `preview-layout.json` (`video-import-dialog`, enregistré en dernier,
  manquait dans 44/80 échantillons alors que la modale était ouverte, focalisée
  et `ready`). Harnais corrigé par clics vérifiés par effet et attente de la
  valeur exacte, sans retirer d'assertion.
- [x] **Lot 3** — son : waveform + zoom, poignées/curseur, Lire/Sélection,
  Fixer début/fin, gain et préécoute avant encodage. Livré le 17 novembre
  (lot 3B) : `ui/audio_trim.rs` est déclaré et branché (`36` tests purs) ;
  `render_sound_trimmer` remplace les champs `Début`/`Fin` du son et l'étape
  « Modifier l'extrait » par deux pistes de 80 px (vue d'ensemble + zoom
  sélection ±10 s), une forme d'onde calculée en une passe bloquante
  (`Decoder::decode_audio` borné, enveloppe `PeakEnvelope` 8 kHz, hors thread
  UI et annulable), les poignées et le corps glissables, le curseur ambre, le
  readout, « Fixer le début/la fin », « ▶ Lire (curseur) » / « ⏸ Pause »,
  « ▶ Sélection », le gain 0–3 au pas de 0,05 et « Tester » qui auditionne
  **avant** tout encodage. La région du `Trimmer` est la source de vérité : les
  champs texte masqués sont resynchronisés à chaque geste, avant `ImportStage`
  et avant la publication, qui réécrit les bornes depuis la sélection ;
  `apply_import_preview` rejette un résultat préparé pour une autre fenêtre et
  toute modification de sélection annule le job et supprime le clip préparé.
  La préécoute passe par `media::play_short_audio` (sortie locale : CPAL hors
  appel, registre de rendu/AEC pendant un appel — jamais le micro ni Matrix ;
  `play_clip`, qui supprime son entrée, n'est pas utilisé), gain appliqué une
  seule fois dans la couche de lecture. Corrélation et arrêt sur changement de
  source, de mode, d'URL, de compte, à la réinitialisation et à la fermeture
  (`apply_import_metadata`, `set_import_mode`, `import_url_back`,
  `import_url_changed`, `reset_import_preview`, `cleanup_import_temps`,
  `finish_import_success`, `UiAction::Close`). Preuves : `check-gpui-imports.py`
  **8 scénarios verts**, dont `parity-import-sound-trimmer` et `-en` (sonde
  `board-sound-trimmer` visible, deux pistes, clic zoom + « Fixer le début »,
  glisser de la poignée gauche qui change `start`, le readout, les champs et le
  payload publié, préécoute locale avant préparation sans aucun clip encodé,
  Lire/Pause, Tester, gain 0,55 appliqué à la préécoute, sélection modifiée qui
  supprime le clip préparé, re-préparation/publication avec `start`/`end` =
  sélection, fenêtre étroite **760×620** mesurée — modale **[101, 18, 558, 584]**
  contenue et recentrée (101 px de chaque côté), pistes **518×80** à
  **[121, 355]** et **[121, 482]** dans la modale, état `start=0`/`end=20`/
  `peaks=ready` conservé, puis retour **1440×900** et modale **[441, 43, 558,
  814]** ; harnais corrigé après cette passe (lectures de rectangle stabilisées
  sur deux frames, assertions inchangées) et suite rejouée **8/8**, original
  intact par empreinte SHA-256, source stagée et clip supprimés au succès) ;
  la branche URL son
  prouve en plus le clip complet de 10 s conservé octet pour octet
  (`is_full_window`/`keep_original`) puis une découpe 0→8,94 s publiée.
  `run-gpui.sh --check` → **0 avertissement** ; `--test -- --test-threads=1` →
  **375 passed, 0 failed, 5 ignored** ; traductions **1212 clés** FR/EN ;
  aucun `[panic]` dans les journaux ; captures FR/EN (`import-sound-trimmer-*`,
  suffixe `-en`) et étroite regardées. Limites : harnais Xvfb/Lavapipe sans
  périphérique audio (la préécoute est prouvée par son intention locale
  `preview-sound-audition.json` et l'absence d'encodage, pas par un son capturé) ;
  `keep_original` est prouvé par les tests purs et la copie d'octets de la
  fixture, pas par l'encodeur natif en mode graphique ; pas de capture Tauri de
  la modale pour comparer les lignes visuelles ; « Tester » et « ▶ Sélection »
  partagent volontairement la même routine d'audition (le libellé Test reste
  l'affordance de volume de Tauri).
- [ ] **Lot 4** — mème : image au curseur, deux pistes, clavier, essai dans la
  modale, poids du préparé.
- [ ] **Lot 5** — édition/droits/copie : badge TTS, règle de changement, niveau
  du salon des boards, libellés et infobulles.
- [ ] **Lot 6** — vérifications : `check-gpui-imports.py` étendu, FR/EN,
  `--imports-only`, zéro avertissement, zéro `[panic]`, captures Tauri
  disponibles pour les lignes visuelles.

## Écarts assumés / points bloquants

- **Pas de `--download-sections`** : yt-dlp le fait avec ffmpeg, interdit ici.
  Le port télécharge le média puis coupe avec `sion-video` (déjà le
  comportement de `chat_video`). Il doit donc afficher une plage grossière
  explicite pour les longues sources, et non prétendre télécharger une section.
- **Pas de capture Tauri de l'ajout** : les lignes visuelles restent non
  prouvées côté référence jusqu'à ce que l'utilisateur en fournisse une.
- **Pas d'envoi réel** : les fixtures valident le payload et les fichiers, pas
  la publication Matrix ni les droits d'un vrai salon.
- **Android** : le mode URL du son est masqué chez Tauri ; le port GPUI est
  desktop, cet écart n'est pas actionnable ici.

## Correctif du 18 novembre — origine affichée, première page et survol

Constat utilisateur : après un téléchargement depuis un lien, la modale affichait
« Depuis un fichier » actif **et** un second bouton « Choisir un fichier » avec le
nom technique `…webm`, alors que la source venait d'un lien. À la réouverture,
« Depuis un fichier » était déjà actif et les champs vides étaient peints.

Deux notions séparées désormais :

- **Origine affichée** (`ImportOrigin` + `origin_url`, `origin_title`) : vide,
  fichier local ou lien. Elle seule décide du bouton marqué, du titre peint et
  de l'infobulle (titre entier + adresse, jamais le chemin de la copie cache).
- **Mode technique** (`SourceMode`) : après un téléchargement il redevient
  `File` avec une seule copie stagée et `draft.url = None` ; le payload de
  préparation/publication ne porte jamais URL et copie ensemble. Aucune seconde
  source backend n'est réintroduite.

Première page alignée sur Tauri :

| # | Comportement | Implémentation |
|---|---|---|
| S4 | Deux **actions** neutres : « Depuis un fichier » ouvre directement le sélecteur, « Depuis un lien » ouvre la carte 500 px. Aucun mode présélectionné à l'ouverture. | `board_import.rs::render_board_import` ; bouton fichier = `ImportStage("choose")`, bouton lien = `ImportMode(Url)` ; `pick-import-file` supprimé. |
| S6 | Le nom de la source est sur la ligne des actions ; titre du lien si téléchargé, nom du fichier si local ; infobulle avec le titre entier et l'URL. | sonde `board-import-origin`, sonde `preview-import-origin.json` (titre + texte). |
| S14 | Sans source : **aucun champ** (nom, emoji, catégorie, bornes, découpeur) ; pied `Annuler` + `Envoyer` désactivé (`Tester` désactivé pour un mème). Une source prête n'offre qu'**Envoyer** (un clic prépare puis publie) ; un mème garde `Tester chez moi` au pied. `Préparer l'extrait` n'existe plus qu'en aperçu (voie technique). | `has_source` = origine non vide **et** copie stagée ; `send_board_import` (`ImportIntent::Send`) ; boutons pleins via `import_filled_button`. |
| V3/V4 | Ordre Tauri : titre, limite, actions d'origine, puis champs seulement après sélection ; pied à droite. | captures `import-soundboard-empty(-en)`, `import-memeboard-empty`, `import-soundboard-local`, `import-url-origin-*`. |

Survol : `import_button` reste sur `control()` (neutre). Les actions pleines
(`board-url-download`, `prepare-import`, `publish-import`) passent par
`filled_control`/`import_filled_button` — le survol assombrit l'accent au lieu
de le remplacer par `p.high` ; désactivées, elles perdent survol et clic.
`import_mode_button` est bâti sur la même base ; le découpeur utilisait déjà
`bare_control` + teinte propre et n'a pas été modifié.

Annulation : le sélecteur réel rend la main sans fichier (fixture
`SION_GPUI_TEST_IMPORT_CANCEL`) ; l'origine, les champs et le pied restent
identiques. Un vrai choix remplace la copie stagée (ancienne supprimée) et un
nom saisi survit. Catégorie : saisie libre conservée ; la liste de suggestions
est bornée par gpui-component (`min(50 % fenêtre, 450 px)`, défilement vertical),
donc 30 catégories ne débordent pas — aucun changement nécessaire.

Preuves : `check-gpui-imports.py` **10 scénarios** FR/EN (dont annulation,
envoi en un **seul** clic, `Tester` mème local sans publication),
`run-gpui.sh --check` 0 avertissement, `--test -- --test-threads=1`
**390 passed / 5 ignored**, `--build-only` rc 0 (binaire 18 nov. 10:36:28,
sha256 `a670105d…`). Limites : harnais Xvfb/Lavapipe, aucun envoi Matrix réel ;
les échecs de préparation/publication ne sont pas injectés — la reprise sans
réencodage et le clip conservé sur échec sont prouvés par lecture du code
(`import_failed`, `prepared_clip_matches`).

## Téléchargement en un clic — 18 novembre

Demande utilisateur : « au moment du lien on clique sur télécharger le fichier
sans être obligé de faire l'analyse ». Le geste unique remplace l'enchaînement
Analyser → Télécharger ; `Analyser` (et Entrée dans le champ URL) reste
disponible pour consulter les formats et les poids, sans jamais télécharger.

| # | Comportement | Implémentation |
|---|---|---|
| S20 | Un clic `Télécharger` avec une adresse HTTP(S) et yt-dlp détecté lance lui-même la sonde, puis le téléchargement avec `Info::preferred` (le même choix qu'après Analyser), sans second clic. | `import_url_download` → `dispatch_url_download_probe` écrit `UrlDownloadIntent { job, url }` **avant** l'envoi ; `board_url_result` branche `Info` consomme l'intention et appelle `start_url_download(&info, false, cx)`. |
| S20 | Les gardes restent celles de la voie analysée : > 5 min sans plage, audio > 40 Mo ou erreur → titre, formats, champs et raison sont affichés, aucun gros téléchargement. | `start_url_download` est le **seul** départ (clic analysé `surface = true`, reprise `surface = false`) ; mêmes `url_download_range`/`url_sound_size_allowed`/`url_needs_range`. |
| S22 | Affichage exact : « Analyse… » pendant la sonde, sans barre ni pourcentage fictif, puis « Téléchargement… ». | libellé du pied indexé sur `ImportPhase::Analyzing` ; `progress = None` en `Analyzing` ; barre seulement en `Downloading`/`Cutting`. |
| S20 | Aucune continuation parasite : analyse manuelle, adresse modifiée, annulation, échec de sonde, portée périmée. | `take_download_intent(job, url)` ne rend l'intention qu'à sa sonde et à l'adresse courante, une fois ; `prepare_url_probe`/`clear_prepared`/branche `Err` l'effacent ; `start_url_download` re-vérifie `import_scope_valid`. |
| M12 | Mème : le format par défaut est `Info::preferred` (1080p dans la fixture), `Analyser` reste pour choisir une autre qualité. | `draft.height = info.preferred(u64::MAX)` (règle déjà utilisée après analyse) puis `BoardUrlStep::DownloadVideo`. |
| S14/S6 | Après adoption, l'origine lien reste affichée avec son titre et son adresse ; le payload backend ne porte que la copie stagée. | branche `Source` inchangée (`origin = link`, `draft.url = None`), vérifiée aussi sur le parcours en un clic. |

Preuves : `check-gpui-imports.py` **10/10 scénarios**, 25 `OK`, EXIT 0
(sonde + un téléchargement dans le journal pour le clic direct, refus 40 Mo et
plage > 5 min sans téléchargement, échec puis nouvel essai, annulation pendant
`delayed-probe`, analyse manuelle sans téléchargement, mème 1080p par défaut,
FR et EN) ; `--test -- --test-threads=1` **391 passed / 5 ignored** ;
`--check` **0** avertissement ; binaire du 18 novembre **11:20:46**, sha256
`c68d02e2…`. Limites : Xvfb/Lavapipe, fixture yt-dlp hors ligne, aucun envoi
Matrix ; changement de compte/board pendant la sonde prouvé par lecture de
`import_scope_valid`, pas par un scénario graphique.

## Plus d'action Analyser, pied séparé et son de 20 s accepté — 18 novembre

Demande utilisateur : « Toujours le bouton analyser ? Le texte est collé au
bouton … j'ai pris la valeur max permis par les sélecteurs et je suis bloqué »
(captures 12:07–12:08 : carte lien vide avec champ + Analyser collé au pied,
barre de téléchargement au contact d'Annuler, découpeur à 20,0 s / 20 s max
refusé à l'envoi). Cette section remplace le geste « Analyser » du lot
précédent : la consultation seule n'existe plus pour un son ; elle survit pour
la vidéo sous « Choisir la qualité… ».

| # | Comportement | Implémentation |
|---|---|---|
| S20 | La carte lien n'a plus de bouton `Analyser` : le champ URL prend toute la largeur et Entrée déclenche **le même geste** que `Télécharger` (une sonde, les gardes, un seul job, jamais de publication). | `board_import.rs::render_board_url_card` (champ seul) ; `ui/dialogs.rs` `PressEnter` → `UiAction::ImportUrlDownload` (champ et `submit_form`). |
| M12 | Plus de bouton « Choisir la qualité… » : le lien collé est sondé puis téléchargé seul dans la qualité par défaut (`Info::preferred`). Les qualités s'affichent quand l'analyse s'arrête avant le téléchargement : plage > 5 min obligatoire, ou connexion Instagram par navigateur, où la liste **remplace** le choix du navigateur une fois l'analyse réussie, comme dans l'import vidéo du chat. | `browser_panel_visible(login_required, analysed, error)` ; ligne `board-url-browser-using` (« Analyse via … ») ; lignes `board-url-quality-<h>` ; action `ImportUrlAnalyze` et clé `gpui.importChooseQuality` retirées. |
| S23/S24 | Le corps seul défile ; le pied est séparé par **14 px réservés** dans la hauteur de la carte et reste peint. `flex_1`/`min_h_0` remplacent le `max_h` du corps, qui rognait la fin au petit viewport. | carte `flex().flex_col().max_h(viewport−32)` ; corps `flex_1().min_h_0()` + `overflow_y_scroll` ; espaceur `flex_shrink_0().h(14 px)` ; sondes `board-url-body` et `board-url-footer`. |
| S15/S21 | Un extrait de **exactement 20 s** est accepté : la limite porte sur la durée **audible** (samples décodés bornés à 21 s), plus sur l'enveloppe Ogg/Opus (≈ 20 006 ms pour une coupe de 20 000 ms, refusée par `ajouter_son_dans` > 20 000). Un son réellement > 20 s reste refusé, à l'identique pour un original conservé. | `imports.rs::audible_duration_ms` (`decode_audio` 48 kHz mono, PCM au callback, fin bornée) et `sound_publish_duration` ; `publish_import` transmet cette valeur, mème inchangé. |

Preuves : voir le point daté en tête de `docs/suivi-gpui.md` (RED réel sur la
conversion : 20 006 ms transmis puis refusé, vert à 20 000 ; harnais imports
avec géométrie corps/pied et captures FR/EN).

## Fichiers chauds / coordination

Un autre exécuteur travaille sur `pins`, `chat`, `rich_text` et `components`
(barre de défilement). Ne rien y modifier. `ui/mod.rs`, `ui/dialogs.rs` et les
catalogues de locales sont partagés : y ajouter des hunks sans jamais annuler
les siens, et séquencer les lots plutôt que les lancer en parallèle sur ces
fichiers.
