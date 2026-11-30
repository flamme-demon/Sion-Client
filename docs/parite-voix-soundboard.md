# Parité Voix de la Soundboard — Tauri 2.0.2 → GPUI

## État vérifié au 19 novembre 2026 15:43 (build 15:16:01)

Le formulaire **inline** est maintenant porté (`sion-gpui/src/ui/voice_panel.rs`, déclaré dans `ui/mod.rs`) et **exercé** par `check-gpui-voice-panel-flow.py` sur `parity-board-voices-280` FR et EN : clic réel sur une voix → formulaire inline (aucune modale), catalogue de modèles livré par le canal démo, **premier installé** sélectionné dans l'ordre du catalogue, mention `tts.notInstalled` peinte sous le champ fermé pour un choix manuel non installé, texte saisi au clavier, payload `tts-generate` figé, préécoute locale, `Retour` qui annule, réponse tardive ignorée. Prérequis de reproduction : `SION_VOICE_FLOW=1` **et** `SION_PREVIEW_VOICE_PANEL=1` (le second monte le canal `preview-voice-panel-command.json`). Deux sondes manquantes ont été ajoutées (`voice-form` dans le formulaire, `hover-badge-*` dans le survol) et les clés d'identité de `check-gpui-voice-badges.py` suivent désormais l'identité LiveKit exacte (`:PORTABLE`) ; aucun oracle retiré. Le scénario large de `check-gpui-board-voices.py` reste **rouge sur la seule présence des sondes de formulaire** (capture montre le formulaire ouvert, `preview-layout.json` sans sonde : purge `record_bounds` sur zone non repeinte) — voir `docs/suivi-gpui.md`, 15:43.

**Mise à jour du 20 novembre 2026 (build 10:49:50).** Déviation UI explicite demandée par l'utilisateur : une transcription déjà enregistrée n'est plus affichée par défaut. Elle reste chargée dans l'entrée et réutilisée telle quelle par `tts-generate`; un accès secondaire discret « Modifier la transcription » / « Edit transcription » permet une correction pour la génération en cours, sans réécriture des métadonnées. Le champ n'est ouvert d'office que si la transcription manquait à l'ouverture alors que le modèle l'exige, et il reste peint pendant la saisie (état d'ouverture figé, jamais déduit du contenu courant). `Générer` reprend le gabarit plein accent d'« Installer le modèle » (36 px, pleine largeur) et une variante calme sans clic ni survol quand il est désactivé ou en cours. Backend audio.cpp et client Tauri inchangés ; aucune synthèse réelle, aucun ASR. Preuves : `docs/suivi-gpui.md` (20 novembre) et `sion-gpui/artifacts/voice-panel-flow/reference/`.

**Mise à jour du 21 novembre 2026 (build 11:14:13).** L'extrait de référence de la voix ouverte est maintenant **écoutable dans le formulaire**, avant toute génération et sans dépendre d'un modèle installé : carte « Extrait de référence » avec « Écouter l'extrait » / « Pause » / « Reprendre » / « Réécouter », durée et curseur de lecture calculés sur le PCM réellement consommé (`Player::position_ms`), et « Modifier la transcription » placé à proximité, avant « Texte à prononcer ». Le lecteur reste visible et utilisable pendant l'édition ; Retour, changement de voix, de board, de compte ou de droits arrêtent le seul lecteur et annulent la requête média, sans son ni toast tardif. Le libellé `tts.text` n'est plus répété en pied quand le champ est vide (ni la transcription visible, le bandeau moteur ou la progression). Aucun `VoiceCommand::Play`, son, publication, RTC, ASR, source fichier/URL, édition serveur ni pipeline WAV T3. Preuves FR/EN sur le binaire : PCM **1240→2550 ms** / **1070→2170 ms**, pause stable **2900/2900 ms**, reprise **3180/3200 ms**, durée **4000 ms**, relecture, `reference-late`/`reference-failed` consommés sans erreur globale, extrait indisponible avec erreur locale et « Réessayer », `voice-reason` absent sur texte vide. Frontière remplacée dans le harnais : téléchargement Matrix de `mxc://sion.test/voice-1` → WAV synthétique public de 4 s (`SION_GPUI_TEST_VOICE_REFERENCE`), sortie audio → puits de test consommant les vrais échantillons via `Stream::output` à 48 kHz (`SION_GPUI_TEST_AUDIO_SINK`) ; le vrai décodeur et le vrai `Player` restent ceux du binaire. Limites : Xvfb/Lavapipe, aucun périphérique audio réel, aucun modèle/Matrix/réseau ; la lecture sur un vrai haut-parleur reste à confirmer. Détails et captures : `docs/suivi-gpui.md` (21 novembre) et `sion-gpui/artifacts/voice-panel-flow/extrait/`.

**Toujours non porté ou non prouvé** : génération par le moteur réel (`audio.cpp`/TTS), sauvegarde d'une édition de portrait, source locale de référence (fichier/URL/son), diffusion vers le Soundboard. Le verdict ci-dessous décrit l'audit initial du 19 novembre avant cette tranche ; il reste la référence pour ces points.


Audit du 19 novembre 2026, branche `feat/gpui-interface`, commit `de90e1c`.
**Audit lecture seule** : aucune compilation, aucun test, aucune mutation Matrix,
aucun run Tauri. La seule écriture est ce document.

Périmètre : l'onglet **Voix** de la soundboard — galerie des extraits de
référence, formulaire de génération, modèle/moteur, sources de référence,
transcription conditionnelle, préécoute du résultat, ajout/diffusion, édition,
suppression et portrait. Référence : `src/components/chat/VoicePanel.tsx` et
`SoundboardPanel.tsx` du client Tauri. Port : `sion-gpui/`.

Hors périmètre : `ListeMembres` (aucun rapport), le parcours **Ajouter** des
sons/mèmes (déjà audité dans `docs/parite-ajout-boards.md`), la galerie
d'images (`boards.rs` déjà déléguée).

## Verdict

La **galerie** existe et les portraits sont déjà rendus ; le **parcours** n'est
pas porté. GPUI ouvre aujourd'hui une **modale de saisie** (`FormKind::GenerateVoice`)
là où Tauri fait passer la carte vers un **formulaire inline avec Retour**, et
il ne reste du parcours que trois champs : nom, modèle en texte libre, texte.
Tout ce qui fait la différence — l'état du moteur, le choix du modèle installé,
la référence écoutée, la transcription conditionnelle, la préécoute du résultat,
l'ajout avec la bonne charge utile et la diffusion — est absent ou divergent.

Conséquence à écrire noir sur blanc : **il n'y a pas parité des fenêtres Voix**
et il n'y en aura pas sans les tranches 2 à 6 ci-dessous. La tranche 1 rend le
chemin réel (voix enregistrée → génération → résultat préécoutable → ajout) mais
laisse volontairement de côté les sources fichier/URL/son, l'édition, le
portrait et la diffusion.

## 1. Référence Tauri, écran par écran

### 1.1 Onglet et galerie (`SoundboardPanel.tsx:51,182,199,303,378-387`)

- Onglet `voices` affiché seulement si `canUpload` **et** hors Android
  (`:303`) ; `canUpload = canSendMessage(roomId)` (`:182`).
- Les voix sont des sons `kind === "voice"` dans la **même** room soundboard
  (`VoicePanel.tsx:178`) ; les sons jouables excluent ce type (`:179`).
- Carte : portrait 44 px (mxc résolu par `resolveAvatar`, `:198-213`) sinon
  emoji, badge **IA** (`tts.badge`), nom, sous-titre `tts.cardAction`, libellé
  du modèle utilisé (`TTS_MODEL_LABELS`, `:697-701`), actions **✎** et **×**
  révélées au survol avec `stopPropagation` (`:659-724`). Le dialogue
  d'édition, lui, écrit `tts.modelUsed` avec le modèle (`:615-619`).
- Carte « extrait local » en pointillés (`tts.useLocal` / `useLocalHint`,
  `:726-737`) : ouvre la génération sans passer par Matrix.
- Aucune voix : `tts.listEmpty` (`:653-657`).

### 1.2 Passage carte → formulaire inline (`:150-155,309-327,446-450`)

- Deux vues dans le **même panneau** : `view = "list" | "generate"`.
- `openVoice(v)` : mémorise la voix, **vide le résultat**, reprend
  `v.refText`, résout le son en `File` (téléchargement Matrix), et bascule la
  vue. Un échec de résolution reste dans la vue avec l'erreur (`:322-326`).
- `backToList()` **annule la génération en cours** puis vide le résultat.
- L'en-tête du formulaire porte `← tts.back` et `emoji + label` de la voix
  active (`:757-767`).

### 1.3 Moteur et modèle (`:196,215-220,257-268,461-473,793-818`)

- Au montage : `listTtsModels()` + `detectTtsEngine()`.
- Moteur absent → bandeau d'erreur `tts.engineMissing` avec bouton
  `tts.installEngine` et pourcentage (`tts.installing`) (`:768-791`).
- Sélecteur de modèle = liste du **catalogue** avec taille en Go et mention
  `tts.notInstalled` (`:798-810`) ; bouton `tts.install` avec la taille quand le
  modèle courant n'est pas installé (`:812-818`).
- `canGenerate` exige : modèle courant **installé**, moteur détecté, référence
  décodée, texte non vide, transcription si `needsReferenceText`, pas occupé
  (`:539-544`).
- Le repli CPU est signalé par l'événement `tts-cpu-fallback` et affiché
  (`:224-232,1064-1071`).

### 1.4 Référence : fichier, URL ou son (`:155,270-306,820-1005`)

- Trois sources exclusives (`tts.source.file|url|sound`, `:827-841`).
- **Fichier** : `pickLocal` refuse tout ce qui n'est pas `audio/*` et
  pré-remplit le nom depuis le fichier (`:270-283`).
- **URL** : `ExternalAudioImport` rend un `File` + titre (`:843-850`).
- **Son** : recherche par nom **ou catégorie**, liste bornée à 220 px avec
  compteur `tts.source.soundCount`, choix replié derrière
  `tts.source.changeSound` (`:852-922`).
- La référence est **écoutée, pas découpée** : `AudioPreview` affiche la forme
  d'onde et lit le clip, sans poignées ni région (`AudioPreview.tsx:14-24` ;
  aucun `AudioTrimmer` importé par `VoicePanel`). `encodeRefWav` sait encoder
  une plage, mais `selectionWav()` lui passe **tout le buffer**
  (`:236-240`, `ttsService.ts:217-240`).
- Durée hors 3–10 s : **avertissement seulement** via `checkRefDuration`
  (`:454-459`, `ttsService.ts:342-355`) ; la génération reste possible.
- L'extrait est ré-encodé en **WAV PCM mono 24 kHz** avant le moteur
  (`ttsService.ts:209-240`) puis écrit sur disque (`materializeRef`, `:242-252`).
- Bouton « enregistrer comme voix » sous la référence : portrait (cropper),
  emoji, nom 40 car., `tts.saveVoice` (`:960-1005`), catégorie `Voix`.

### 1.5 Transcription conditionnelle (`:1008-1035`)

- Champ affiché **seulement** si `current.needsReferenceText` (Higgs, Qwen3) ;
  Chatterbox n'a pas le champ.
- `autoTranscribe` transcrit **la sélection** avec l'ASR déjà embarqué et
  pré-remplit ; `busy` est traduit en `tts.transcribeBusy` (`:244-255`).
- Aide `tts.referenceTextHint`.

### 1.6 Texte, résultat, actions (`:1037-1095`)

- Compteur `text.length/500`, saisie tronquée à 500 (`MAX_TEXT`, `:28,1040-1047`).
- Erreur en bandeau, puis `AudioPreview` du résultat (forme d'onde + écoute).
- Trois boutons : `tts.generate` (désactivé par `canGenerate`), puis si
  résultat `tts.addToSoundboard` et `tts.playForAll` — ce dernier désactivé
  hors salon vocal avec l'infobulle `tts.playNeedsVoice` (`:1075-1095`).
- `publish(alsoPlay)` : `uploadSound(result, text.slice(0,60), GENERATED_CATEGORY,
  "🗣️", 1.0, undefined, ttsModel)` puis, si diffusion, lecture locale mesurée
  et `broadcastSound(mxc, emoji, measuredMs ?? duration)` (`:509-537`). La
  diffusion passe donc **par l'upload** : les pairs téléchargent le mxc.

### 1.7 Édition et suppression (`:336-397,564-648`)

- Édition : nom (60), emoji (8), **transcription**, portrait (cropper),
  mention du modèle d'origine en lecture seule ; `editSound` avec
  `{ refText, avatar? }` — `undefined` conserve, `null` efface
  (`soundboardService.ts:442-478`).
- Suppression : dialogue de confirmation `tts.deleteConfirm` avec le nom, car
  la room est partagée (`:632-648`).

## 2. Inventaire GPUI : ce qui existe déjà et s'utilise tel quel

| Besoin | Existant | Emplacement exact |
|---|---|---|
| Galerie des voix | cartes filtrées `kind == "voice"`, portrait `avatar_tile`, bouton « nouvelle voix » | `ui/boards.rs:968-1050` |
| Onglet Voix | `board_voice_tab` + `board_can_upload` | `ui/boards.rs:587`, `ui/mod.rs:873-874` |
| Droit d'écriture du board | `peut_ecrire` du **salon board**, événement `Event::Boards{can_upload}` | `backend.rs:3631-3655`, `ui/mod.rs:2350-2358` |
| Formulaire voix | `FormKind::GenerateVoice`, champs `name`, `model`, `text`, `reference`, `language` | `ui/dialogs.rs:411-453` |
| Soumission | injecte `engine` + `reference_mxc` puis `UiAction::Native("tts-generate", …)` | `ui/dialogs.rs:1082-1097` |
| Génération | `tts-generate` : mxc → fichier temporaire, sinon **sélecteur de fichier natif**, puis `tts_generate` | `inference.rs:54-100` |
| Annulation | `Action::CancelOperation(id)` → `cancel` de `gpui-native-{id}` | `backend.rs:1332-1340`, `inference.rs:40-45` |
| Publication | `tts-publish` : encode ogg/opus 64 k, `ajouter_son_dans`, catégorie `tts.settings.title` (= « Voix générées ») | `inference.rs:105-152` |
| Résultat | overlay `local_audio` : « Écouter » (`LocalPreview`) + « Ajouter au soundboard » | `ui/dialogs.rs:1669-1673` |
| Catalogue/installation | `Query::Models` → `inference_status` (id, installed, needs_reference_text, size_mb, tts_engine) ; commandes `tts-model`, `tts-engine`, `tts-pick-engine`, `tts-delete`, `tts-engine-delete` | `backend.rs:2071`, `inference.rs:25-43,170-275`, `ui/models.rs:283-335` |
| Progression | `Event::Progress { id, operation, percent }` | `inference.rs:10-19` |
| Moteur choisi | `Event::TtsEngine(path)` → `preferences.tts_engine` | `ui/mod.rs:2681-2684` |
| Lecture + badge + diffusion | `VoiceCommand::Sound(Son)` : lecture locale, `publish("sion-soundboard", …)`, badge local | `ui/mod.rs:5647-5656`, `voice.rs:2004-2035` |
| Salon vocal courant | `self.voice.room: Option<String>` | `ui/navigation.rs:906-910`, `voice.rs` |
| Découpeur audio | `Trimmer` (durée, min, max, région, lecture de sélection), `PeakEnvelope`, `Region` | `ui/audio_trim.rs:343-571`, usage `ui/board_import.rs:958,1121,1469-1493` |
| Recadrage d'image | `image_crop` (rect, zoom, offset, JPEG) + modale `open_crop_bytes`/`crop_confirm` | `image_crop.rs:44-186`, `ui/image_cropper.rs:233,288` |
| Métadonnées voix côté cœur | `Voix { ref_text, avatar }`, `ChampVoix = Option<Option<String>>` | `sion-matrix/src/sion.rs:216-219,267`, `fonctions_sion.rs:289-319,336-356` |

### 2.1 Ce que le cœur accepte déjà (ne pas réinventer)

- `ajouter_son_dans(cible, octets, nom, mime, durée, label, catégorie, emoji,
  gain, voix: Option<Voix>, modele: Option<&str>)` : `voix` non nul écrit
  `kind: "voice"`, `ref_text` et `avatar` (`sion.rs:246-254`).
  **Réservé aux extraits de référence.** Un résultat de génération ne doit
  jamais passer `Some(Voix)` : il deviendrait une voix, disparaîtrait de
  l'onglet Sons et emporterait une transcription privée dans le board.
- `modifier_son_dans(..., ref_text: ChampVoix, avatar: ChampVoix)` : `None`
  conserve, `Some(None)` efface, `Some(Some(v))` remplace (`sion.rs:267-300`).
- `supprimer_du_soundboard_dans(cible, event_id)`.
- **Manque** : aucun téléversement média générique public. `televerser` est
  privé (`fonctions_sion.rs:143`) et `coeur.rs:188` ne fait que télécharger.
  Poser un portrait (`Voix.avatar` = mxc) demande donc une petite primitive
  publique dans le cœur — c'est la seule vraie dépendance backend du portrait.

## 3. Écarts précis, avec preuve de chaque côté

1. **Structure d'écran.** Tauri : galerie ↔ formulaire inline, `Retour`
   (`VoicePanel.tsx:150-151,446-450,743-767`). GPUI : modale
   `FormKind::GenerateVoice` ouverte depuis la carte
   (`boards.rs:1009`, `dialogs.rs:58`). Il n'y a ni retour, ni carte « extrait
   local » (`boards.rs:1035-1049` n'a que « nouvelle voix »).
2. **Modèle imposé en texte libre.** GPUI saisit `model` à la main, défaut
   `chatterbox` (`dialogs.rs:426-437`), sans `installed`, sans taille, sans
   installation, sans `needs_reference_text`. Choisir `higgs_v3` sans
   transcription produit un échec **après** soumission (`tts.rs:605`), au lieu
   d'un champ exigé avant (`VoicePanel.tsx:1009`).
3. **Champ `language` en trop.** La référence n'en a pas : `generateSpeech`
   envoie toujours `"fr"` (`ttsService.ts:105-121`). GPUI l'expose et le rend
   obligatoire (`dialogs.rs:440-449`). Déviation à retirer ou à justifier.
4. **Référence non écoutée.** GPUI ne prend que le mxc de la voix cliquée ou
   ouvre un sélecteur au moment de générer (`inference.rs:54-99`) ; aucun
   aperçu, aucune durée 3–10 s, aucun nom de fichier, aucune source URL/son.
   `FormKind::GenerateVoice` sur une carte vide ne permet pas de choisir un
   fichier avant de cliquer « Générer ».
5. **Aucune limite de texte.** `MAX_TEXT = 500` est purement client
   (`VoicePanel.tsx:28,1044`) ; le cœur n'a pas de plafond. GPUI laisse passer
   un texte arbitraire.
6. **Résultat non conforme.** Préécoute par l'overlay lecteur
   (`UiAction::LocalPreview`), pas par un `AudioPreview` inline ; pas de
   bouton « Diffuser » ; pas de nom dérivé du texte.
7. **Publication : libellé et classement.** Tauri publie le résultat **sans**
   métadonnées de voix (`VoicePanel.tsx:509-522` : `uploadSound(result, …,
   undefined, ttsModel)`), avec `text.trim().slice(0,60)` en label et
   « Voix générées » en catégorie. GPUI publie bien avec `voix: None`
   (`inference.rs:136-149`, correct) mais prend le champ `name` saisi avant
   génération comme label, alors que Tauri n'a pas de champ nom dans ce
   parcours. **Ne pas « corriger » en passant `Some(Voix)`** : `sion.rs:246`
   classerait le résultat en voix de référence, le retirerait des Sons et
   dupliquerait une transcription privée. Le stockage d'une nouvelle référence
   est une étape explicite ultérieure.
8. **Édition/suppression inaccessibles.** Les voix sont exclues de la grille
   des sons (`boards.rs:207`) ; `FormKind::EditSound` ne s'ouvre que depuis
   cette grille (`boards.rs:797,848`). Aucun chemin n'édite `ref_text` ni ne
   supprime une voix. `Mutation::EditSound` envoie `None, None`
   (`backend.rs:2554-2571`), ce qui **conserve** les champs voix — correct,
   mais sans moyen de les modifier.
9. **Portrait impossible.** Le cropper existe mais `Target` ne connaît que
   compte/espace/salon (`image_crop.rs:44-51`) et il n'y a pas de téléversement
   média générique (cf. 2.1).
10. **Annulation non branchée.** La commande `cancel` existe
    (`inference.rs:40-45`) et `Action::CancelOperation(id)` l'envoie déjà pour
    `gpui-native-{id}` (`backend.rs:1332-1340`), mais aucun `UiAction` du volet
    Voix ne la déclenche : fermer la modale n'arrête pas la génération, et le
    résultat peut arriver après.
11. **Repli CPU invisible.** Émis comme événement Tauri
    (`crates/sion-inference/src/tts.rs:690-695`) ; le `Context` partagé
    n'expose que la progression (`inference.rs:8-19`).
12. **Transcription automatique absente.** Aucune commande native ne transcrit
    un fichier : `inference.rs` ne gère que l'ASR d'installation
    (`asr-model`, `asr-select`, `asr-delete`). `sion-asr` est aujourd'hui
    streamé pour les appels (`transcription.rs`), pas piloté par fichier.
13. **Diffusion absente du parcours Voix.** Le moteur sait lire et publier un
    `Son` (`voice.rs:2004-2035`) mais aucun bouton ne l'appelle depuis le
    résultat généré.

## 4. Choix d'état, sans casser la garde compte/salon/droit

Le formulaire inline ne doit **pas** passer par `overlay` : `overlay.request`
sert déjà aux modales et aux pages, et une génération inline écraserait la
requête d'une autre surface. L'état vit sur `SionApp`, à côté de
`board_voice_tab`, et il est déjà écrit dans `ui/voice_panel.rs` :

```rust
// ui/mod.rs, près de board_voice_tab / board_can_upload
voice_panel: voice_panel::VoicePanel,

// ui/voice_panel.rs
pub(super) struct VoicePanel {
    ouverte: Option<Ouverte>,        // contexte board+compte+voix, portrait, mxc
    modele: String,
    modeles: Modeles,                // Inconnu | Chargement | Pret{catalogue, moteur} | Erreur
    generation: Option<Generation>,  // snapshot : id, modèle, texte, libellé, engine
    publication: Option<Publication>,
    progression: Option<u64>,
    erreur: Option<String>,
    resultat: Option<Resultat>,      // chemin + libellé + modèle figés
    texte: Entity<InputState>,       // 500 caractères Unicode, tronqués à la saisie
    transcription: Entity<InputState>,
}
```

Règles :

- **Ouverture** seulement si `board_voice_tab && board_can_upload &&
  self.board.is_some()` — la garde de l'onglet (`boards.rs:587`). Refusée aussi
  pendant une publication en vol. Ouvrir une autre voix **annule** la
  génération remplacée par `Action::CancelOperation(id)`, jamais un
  `generation = None` silencieux. Aucune nouvelle condition sur compte ou salon
  actif : la voix appartient au board, pas au salon de chat.
- **Générer / Publier** revérifient le contexte (board + compte + voix) et le
  droit **juste avant** `Action::Native`, refusent si l'autre opération est en
  cours, et ferment la surface si le contexte a changé. Une seule opération à
  la fois.
- **Changement de board** (`select_room`/`Event::Boards` d'un autre board) :
  `voice_panel_invalider` ferme et rend l'id à annuler, comme `sounds.clear()`
  le fait déjà (`ui/mod.rs:3201-3206`).
- **Changement de compte** : `voice_panel_reinitialiser` ferme, vide texte et
  transcription, et rend l'id de génération à annuler. Le catalogue de modèles
  n'est pas lié au compte : il reste en place, et une requête de catalogue en
  vol garde son id pour que sa réponse ne retombe pas dans l'overlay.
- **Annulation** : `Action::CancelOperation(id)` — l'action existante, qui
  arrête `gpui-native-{id}` (`backend.rs:1332-1340`). Envoyée par `Retour`, par
  fermeture du panneau, et avant toute nouvelle génération. Ne pas inventer un
  `UiAction::Native("cancel", …)` : le backend ne connaît que cette action.
  L'id de génération n'est vidé que s'il correspond.
- **Routage des réponses** : intercepter `Event::Completed/Failed/Progress`
  dont l'id égale l'id suivi **avant** la logique d'overlay
  (`ui/mod.rs:2415`), puis rendre la main au chemin existant. Une réponse n'est
  acceptée que si board + compte + voix + id correspondent encore et si
  `board_can_upload` est vrai ; sinon elle est jetée et l'action annulée.
- **Charge utile** : `tts-generate` garde exactement
  `{ name, model, text, reference, language, engine, reference_mxc }`, avec
  `name` dérivé du texte **au moment de la soumission** et `reference` vide
  quand le modèle n'exige pas de transcription. La transcription n'a **aucun**
  plafond de 500 (la référence n'en a pas : `VoicePanel.tsx:1008-1035`), elle
  est seulement `trim()`. `tts-publish` reste **inchangé** : `voix: None`, pas
  de `ref_text`, pas d'avatar ; seul le label devient le texte pré-soumis
  (60 caractères) au lieu du champ `name`.

## 5. Tranche 1 — premier vrai chemin, exécutable tel quel

**But** : depuis une voix **déjà enregistrée**, produire un son, l'écouter,
l'ajouter — sans refaire l'import URL, sans toucher aux moteurs ni aux données.

Périmètre exact :

1. Clic sur une carte de `render_voice_library` (`boards.rs:1006-1033`) →
   `UiAction::VoicePanel(Commande::Ouvrir(event_id))` : renseigne la voix
   ouverte (label, emoji, portrait, mxc, contexte board+compte+voix), choisit
   le **premier modèle installé dans l'ordre réel du catalogue**, sinon la
   première entrée (non installée, son état affiché), catalogue vide → aucun
   choix inventé, charge la transcription de la voix dans le champ
   dédié, vide résultat et erreur, et **remplace la galerie par le formulaire
   dans le même conteneur** — comme `view` côté Tauri, pas une modale
   par-dessus. Le texte déjà saisi est conservé, comme `openVoice` côté Tauri.
   Si le catalogue n'est pas chargé, `Query::Models` part immédiatement.
2. `render_voice_library` rend, si `voice_panel.ouverte` est `Some`, l'en-tête
   `← tts.back` + portrait 28 px + label, puis :
   - menu des modèles alimenté par `Query::Models` (clés serde réelles :
     `id`, `family`, `size_mb`, `needs_reference_text`, `installed`) ; la
     légende est « Modèle » et le champ affiche le **modèle sélectionné**
     (nom + taille), pas un libellé invariant ;
   - champ texte (multiligne, compteur `n/500`, troncature à 500 **en
     caractères Unicode**, saisie et envoi) ;
   - champ transcription **seulement** si le modèle sélectionné porte
     `needs_reference_text`, **sans plafond** (la référence n'en a pas) ;
   - bouton `tts.generate` désactivé avec un motif visible (moteur absent,
     modèle non installé, texte vide, transcription exigée vide, requête en
     cours) ; le motif est une clé existante, pas un bouton muet ;
   - progression sous le bouton via `Event::Progress` ;
   - erreur en bandeau.
3. `Commande::Generer` : snapshot **au clic** du texte (tronqué à 500), de la
   transcription, du modèle, du moteur et du contexte ; `name` du payload =
   `etiquette(texte)` (60 caractères) ; puis
   `Action::Native { id, command: "tts-generate", fields }` dispatché
   **directement**, sans passer par `overlay.request`. Si une génération est
   déjà en vol, le bouton est désactivé et la commande ne fait rien.
4. Réponse : `local_audio` → `Resultat` qui fige `libelle` et `modele` du
   snapshot ; le `label`/`model` renvoyés par le moteur sont ignorés. Une
   réponse dont board, compte, voix ou id ne correspondent plus est jetée et
   `Action::CancelOperation(id)` est dispatchée.
5. Bloc résultat : `settings.cuePreview` (« Écouter » / « Preview », clé
   existante — ne pas en créer) → `LocalPreview` sur le WAV, et
   `tts.addToSoundboard` → `Action::Native("tts-publish", { local_audio,
   label: snapshot 60 car., model, board })`. **Aucune** métadonnée de voix,
   aucun `ref_text`, aucun portrait : `tts-publish` reste tel quel et
   `ajouter_son_dans` garde `voix: None`.
6. Sur succès de l'ajout : vider le **texte** et le résultat et rester dans
   l'éditeur. `tts-publish` recharge déjà le board et émet la notice
   (`inference.rs:146-151`) : le volet ne redispatch **pas** `Query::Boards` et
   ne double pas la notice. Aucune diffusion automatique : « Jouer pour tous »
   est une tranche séparée.

**Non inclus dans la tranche 1** : sources fichier/URL/son, aperçu de
référence, limite 3–10 s, installation de modèle/moteur, portrait,
transcription automatique, édition, suppression, diffusion, extrait local.

**Critères d'acceptation** (chacun observable dans le journal de scénario) :

- la carte ouvre le formulaire **dans le panneau**, `Retour` revient à la
  galerie sans perdre la liste ;
- `tts-generate` reçoit `reference_mxc` de la voix cliquée, le modèle choisi,
  le texte et `reference` **vide** quand `needs_reference_text == false` ;
- `Retour` pendant la génération dispatche `Action::CancelOperation(id)` avec
  l'id courant et aucun `local_audio` n'ouvre de résultat ensuite ;
- une deuxième génération après une première ne réutilise pas l'id précédent ;
- `tts-publish` porte `label` = 60 premiers caractères du texte **soumis**,
  `model` du snapshot, `board`, et **aucune** clé `ref_text`, `avatar` ni
  `voix` ; le son apparaît dans l'onglet Sons, catégorie « Voix générées » ;
- succès de l'ajout : texte et résultat vidés, éditeur toujours ouvert,
  aucune diffusion ;
- aucun accès réseau hors Matrix existant : la génération locale ne télécharge
  rien (moteur/modèle déjà présents), l'ajout reste l'appel board habituel.

## 6. Tranches suivantes (chacune livrable seule)

- **T2 — Modèle et moteur : livré dans le formulaire inline (build du
  19 novembre 2026 à 16:52:28, `6cfdfb71…`).** Catalogue avec taille et état,
  premier modèle installé par défaut, « Installer le modèle » sous le
  sélecteur et bandeau « Installer le moteur » si nécessaire ; progression
  et erreurs par demande, choix manuel valide préservé lors d'un retour du
  catalogue. La sélection d'un binaire reste dans les Paramètres, comme la
  distinction de surfaces l'exige. Le harnais `check-gpui-voice-panel-flow.py`
  passe en FR/EN à 280 px avec gestes réels et réponses simulées ; aucun
  téléchargement ni aucune synthèse réels. L'ancien chemin de l'extrait
  local et les sources de référence restent à traiter dans T3.
- **T3 — Sources de référence.** Segments `fichier | lien | son`, carte URL
  partagée (`ui/board_import.rs` a déjà le téléchargement et le staging),
  sélecteur de son filtré (nom + catégorie, liste bornée, compteur), aperçu
  forme d'onde + lecture + curseur (`AudioPreview`), **avertissement** 3–10 s,
  encodage WAV mono 24 kHz. Réutiliser `audio_trim::PeakEnvelope` pour les pics
  et la lecture de plage ; **ne pas** monter le `Trimmer` : la référence Tauri
  n'a pas de poignées, en ajouter serait une déviation.
- **T4 — Galerie conforme.** Badge IA, sous-titre `tts.cardAction`, modèle
  utilisé, actions ✎/× au survol (hauteur réservée), carte extrait local,
  portraits pour toutes les voix (mxc → `avatar_tile`), état vide.
- **T5 — Édition, suppression, portrait.** Étendre `FormKind::EditSound` (ou un
  `EditVoice`) avec `ref_text` et portrait ; `Mutation::EditSound` envoie
  `Some(Some(...))`/`None` selon présence ; cropper avec une cible `Voice`
  (`image_crop::Target`) ; primitive publique de téléversement média dans le
  cœur pour obtenir le mxc ; dialogue de confirmation de suppression.
- **T6 — Diffusion.** Bouton `tts.playForAll` actif seulement si
  `self.voice.room.is_some()`, infobulle `tts.playNeedsVoice` sinon ; après
  publication, construire le `Son` (event_id + mxc + durée + gain) et envoyer
  `VoiceCommand::Sound` — le moteur mesure la durée et publie le badge.
- **T7 — Transcription automatique.** Commande native « transcrire un extrait »
  (décodage via `sion-video`, PCM 16 kHz mono, `sion-asr` fichier), progression,
  `busy` → `tts.transcribeBusy`. Dépend d'un modèle ASR déjà installé.
- **T8 — Repli CPU.** Ajouter un callback au `Context` de `sion-inference`
  (comme la progression) au lieu de `app.emit("tts-cpu-fallback")`, puis
  afficher `tts.cpuFallback`. Changement de crate partagée : à grouper avec une
  autre raison de rebuild du cœur.

## 7. Scénarios FR/EN et gestes réels

Convention : scénarios `parity-voix-*` dans `ui/preview.rs`, suffixe `-en`
traité par le script de check. Audio **synthétique local** uniquement
(WAV générés : 1 s, 5 s, 12 s, silence, stéréo 48 kHz), **aucun réseau**.

| Scénario | Gestes réels | Preuve attendue |
|---|---|---|
| `parity-voix-galerie` / `-en` | clic sur la carte d'une voix, `Retour` | formulaire dans le panneau, en-tête avec label, retour à la liste intacte |
| `parity-voix-generation` / `-en` | saisir un texte, cliquer « Générer », attendre la réponse simulée | payload `tts-generate` (mxc de la voix, modèle, texte, `reference` vide), bouton occupé puis résultat |
| `parity-voix-annulation` / `-en` | « Générer » puis `Retour` pendant la requête | `CancelOperation` avec l'id courant, aucun bloc résultat après |
| `parity-voix-resultat` / `-en` | clic « Écouter », clic « Ajouter » | lecteur ouvert sur le WAV, puis payload `tts-publish` (label 60 car., sans `ref_text`) |
| `parity-voix-modeles` / `-en` | modèle non installé, moteur absent | « Générer » désactivé avec motif, bandeau moteur, bouton d'installation visible |
| `parity-voix-reference` / `-en` | choisir un WAV 1 s puis 12 s, lire, changer de source | forme d'onde, curseur, avertissement court/long, fichiers acceptés/refusés |
| `parity-voix-edition` / `-en` | ✎ sur une carte, modifier nom/emoji/transcription, changer le portrait (zoom + glisser + confirmer) | payload d'édition avec `refText` et avatar, carte mise à jour |
| `parity-voix-suppression` / `-en` | × sur une carte, confirmer puis annuler | confirmation nommée, suppression seulement après confirmation |
| `parity-voix-diffusion` / `-en` | hors appel puis en appel simulé | bouton désactivé avec infobulle, puis `VoiceCommand::Sound` émis |

Chaque scénario vérifie aussi la largeur du panneau en FR **et** EN : les
libellés longs (`tts.listHint`, `tts.referenceTextHint`) ne doivent ni rogner
le titre ni pousser les boutons hors du panneau.

## 8. Ce qui est réellement validable sans synthèse

Validable hors ligne, avec les WAV synthétiques :

- tout le **câblage d'état** : ouverture/retour, champs requis, compteur 500,
  désactivations, progression simulée, annulation, absence de résultat après
  annulation ;
- les **payloads** exacts de `tts-generate` et `tts-publish`, y compris
  `reference_mxc`, `reference` vide ou transcription selon le modèle, label
  60 caractères, catégorie et modèle, et l'**absence** de `ref_text`, `avatar`
  et `voix` à la publication ;
- l'**aperçu** d'un WAV injecté à la place de `local_audio` (hook de preview),
  la forme d'onde, le curseur et l'avertissement 3–10 s par décodage réel ;
- le **recadrage** du portrait (rect, zoom, offset, JPEG 256 px) sans upload ;
- les **droits** : voix/onglet absents sans `peut_ecrire`, formulaire refusé
  quand `board_can_upload` est faux ;
- la **diffusion** jusqu'à l'appel `VoiceCommand::Sound` (le moteur n'est pas
  lancé dans le harnais).

Non validable sans synthèse ou sans réseau, à déclarer comme tel :

- la génération audio réelle (moteur audio.cpp, VRAM, repli CPU) ;
- l'installation d'un modèle ou du moteur (téléchargement) ;
- l'ajout réel à la room soundboard (écriture Matrix) — on vérifie la charge
  utile et on s'arrête à la frontière du cœur ;
- la transcription automatique (modèle ASR à télécharger) ;
- l'upload du portrait (primitive à écrire, écriture Matrix) ;
- la réception du son chez un pair (deux clients, réseau).

## 9. Parité : état honnête

- **Galerie** : proche (portraits et cartes), mais badge IA, actions et carte
  « extrait local » manquent → T4.
- **Formulaire** : structure, modèle, référence, transcription, résultat,
  ajout et diffusion manquent → T1–T3, T6–T8.
- **Cycle de vie d'une voix** (édition, suppression, portrait) : absent → T5.
- **Aucune fenêtre Voix n'est complète** avant T2 (modèle/moteur) et T3
  (référence écoutée) ; T1 seule donne un chemin utilisable mais partiel, et
  T5 est nécessaire pour qu'une voix créée puisse être corrigée ou retirée.

## 10. Point d'entrée exact et interfaces pour l'exécutant

**État livré par ce sous-lot** :

- `sion-gpui/src/ui/voice_panel.rs` (nouveau) — état, règles pures, rendu du
  formulaire inline, payloads et tests. **Source seule : le module n'est pas
  encore déclaré dans `ui/mod.rs`, donc il ne participe pas au build GPUI et
  n'a pas été compilé par lui.** Les règles pures sont vérifiées séparément.
- `build-scripts/check-gpui-voice-panel.py` — extrait la section délimitée du
  fichier et la compile par `rustc --test` (sans Cargo, sans réseau, sans
  GPUI) : 9 tests, 0 échec. Ce n'est pas une couverture d'intégration.
- `build-scripts/check-gpui-voice-panel-flow.py` — harnais **futur**, jamais
  exécuté ni raccordé au build. Il passe par `check-gpui-ui.py::run_scenario`
  sur la fixture existante `parity-board-voices-280` (FR et EN), attend l'état
  Sons, clique Voix puis la vraie carte, et n'envoie le catalogue qu'après
  l'ouverture du formulaire. Le canal vit dans **le profil neuf du scénario** :
  `<profil>/preview-voice-command.json`, remplacement atomique, fichier supprimé
  par le hook après consommation ; trace via `Fixture.load`. Compteurs exacts
  `opened`/`closed`/`cancel`/`late` avant et après la seconde demande, sonde
  `player` pour la préécoute, WAV de tonalité fabriqué dans le profil, aucun
  `tts-publish`. Sondes à ajouter au hook : `player`, `late`, `closed`.

**Hooks à faire dans une tranche isolée** (aucun autre fichier n'est modifié
ici) :

1. `ui/mod.rs` : `mod voice_panel;`.
2. `ui/mod.rs` : champ `voice_panel: voice_panel::VoicePanel`, initialisé par
   `voice_panel::VoicePanel::new(window, cx)` (à côté de `board_voice_tab`,
   `mod.rs:873`).
3. `ui/mod.rs` : une variante `UiAction::VoicePanel(voice_panel::Commande)` et
   son bras `UiAction::VoicePanel(commande) =>
   self.voice_panel_commande(commande, window, cx)`.
4. `ui/mod.rs::receive` : router `Event::Completed` →
   `voice_panel_complete(id, &data, window, cx)`, `Event::Failed { id: Some(id), .. }`
   → `voice_panel_failed(id, &message)`, `Event::Progress { id, percent, .. }`
   → `voice_panel_progress(id, percent)`, **avant** la logique d'overlay
   (`mod.rs:2415`), et court-circuiter le traitement d'overlay si `true`.
   `voice_panel_complete` notifie lui-même ; après `failed`/`progress`, appeler
   `cx.notify()` quand la méthode rend `true`.
   Appeler `voice_panel_invalider(self.board_can_upload)` dans `select_room` et
   au traitement d'`Event::Boards` ; dispatcher `Action::CancelOperation(id)`
   sur l'id retourné. Au changement de compte (`Event::Profile` d'un autre
   utilisateur), appeler `voice_panel_reinitialiser(window, cx)` et annuler son
   id. Ajouter les clés `voice-*` à la purge des préfixes volatils de
   `render()` : sans cela un `record_bounds` fermé garde son ancien rect.
5. `ui/boards.rs` : en tête de `render_voice_library`
   (`boards.rs:968`), `if self.voice_panel.ouverte.is_some() { return
   self.render_voice_form(cx); }` ; l'action de carte devient
   `UiAction::VoicePanel(voice_panel::Commande::Ouvrir(voice.event_id.clone()))`.
   Le bouton « nouvelle voix » (`boards.rs:1035-1049`) **garde** son ancienne
   action `Form(GenerateVoice, "")` tant que T3 n'a pas livré le sélecteur
   local : aucune entrée morte.

Aucun changement de `dialogs.rs` ni d'`inference.rs` dans cette tranche :
`tts-publish` reste tel quel (`voix: None`), seule la valeur du `label` change.

**Interfaces produites (signatures exactes)** :

```rust
impl VoicePanel {
    pub(super) fn new(window: &mut Window, cx: &mut Context<SionApp>) -> Self;
    pub(super) fn fermer(&mut self) -> Option<u64>; // id à annuler
}

impl SionApp {
    pub(super) fn voice_panel_commande(
        &mut self, commande: Commande, window: &mut Window, cx: &mut Context<Self>);
    pub(super) fn render_voice_form(&mut self, cx: &mut Context<Self>) -> AnyElement;
    pub(super) fn voice_panel_complete(
        &mut self, id: u64, data: &Value, window: &mut Window, cx: &mut Context<Self>) -> bool;
    pub(super) fn voice_panel_failed(&mut self, id: u64, message: &str) -> bool;
    pub(super) fn voice_panel_progress(&mut self, id: u64, percent: u64) -> bool;
    pub(super) fn voice_panel_invalider(&mut self, droit: bool) -> Option<u64>;
    pub(super) fn voice_panel_reinitialiser(
        &mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<u64>;
}

#[derive(Clone)]
pub(super) enum Commande {
    Ouvrir(String), Retour, ChoisirModele(String), Generer, Publier,
}
```

```rust
// champs exacts envoyés au moteur (ne pas renommer)
// tts-generate
{ "name": String /* 60 car. du texte soumis */, "model": String,
  "text": String, "reference": String /* vide si non requis */,
  "language": "fr", "engine": Option<String>, "reference_mxc": String }
// tts-publish — inchangé, jamais de métadonnées de voix
{ "local_audio": PathBuf, "label": String, "model": String,
  "board": Option<String> }
```

**Comparaison UI à vérifier au branchement** : le formulaire est son propre
viewport (`flex_1().min_h_0().overflow_y_scroll()` + `with_scrollbar`
« voice-form »), donc à 280 px et avec le bandeau bas il doit garder le bouton
`Retour` et le bouton `Générer` atteignables ; les deux boutons du résultat
sont en `flex_wrap`. `record_bounds` est posé sur `voice-back`, `voice-model`
(+ `voice-model-label` via `panel_select`), `voice-text`, `voice-transcription`,
`voice-generate`, `voice-listen`, `voice-publish`, `voice-result` et
`voice-form` : le check doit lire ces clés, puis vérifier après `Retour`
qu'elles ont disparu (purge des préfixes `voice-*`).

**Ordre recommandé** : T1 → T2 → T4 → T6 → T3 → T5 → T7 → T8. T2 avant T4
parce que la galerie affiche le modèle utilisé et l'état installé ; T3 après T6
parce que la diffusion ne dépend pas des sources.

**Checks autorisés pour l'exécutant** (jamais dans cet audit) :
`bash build-scripts/run-gpui.sh --check`, puis
`bash build-scripts/run-gpui.sh --test -- --test-threads=1`, puis le scénario
graphique dédié. Aucun `git add -A`, aucun stash, aucun checkout.
