# Audit de la couverture et du coût des tests GPUI

> Audit initialement en lecture seule, 18 novembre 2026 ; **seule exception : l'application de F1 (§5.1)**, mesurée le 18 novembre entre 01:50 et 02:01 sur le binaire combiné du 18 nov. 01:44:56 (sha256 `283a4533…`), sans build. Aucun autre test, workflow ni code produit modifié. Les durées de référence citées proviennent de la campagne des 17–18 novembre (`sion-gpui/artifacts/qualite-2026-11-17/`), sur le binaire du 17 nov. 23:29:18 (284,6 MiB), en Xvfb + Lavapipe. Elles ne valent ni pour un GPU réel, ni pour Wayland, ni pour un runner CI ; les nouvelles mesures sont datées et séparées.

Références : `docs/plan-qualite-gpui.md` §1 (référence et audit de la suite), `sion-gpui/artifacts/qualite-2026-11-17/{test.log,areas/summary.txt,retry/summary.txt,verify-chat.log}`, `.github/workflows/ci.yml`, `build-scripts/verify-gpui-chat-appearance.sh`.

## 1. Niveaux et conventions de lecture

| niveau | sens dans ce document | preuve associée |
|---|---|---|
| **pur** | règle testée sans fenêtre (`#[test]` du crate `sion-gpui`) | `run-gpui.sh --test` |
| **graphique** | gestes réels sur Xvfb/Lavapipe, rectangles `record_bounds`, pixels | `check-gpui-*.py` |
| **intégration** | fenêtres natives réelles, cadre vidéo, sous-processus yt-dlp, décodeur, paquet | `check-gpui-share-stream.py`, `check-gpui-native-video.py`, `check-gpui-video-import.py`, `check-gpui-package.py` |
| **service réel** | caméra, réseau Instagram/YouTube, serveur Matrix jetable | tests `#[ignore]` |

« Mesurée » = temps mural relevé dans `areas/summary.txt` ou `retry/summary.txt` pour ce binaire. « nm » = non mesurée dans la campagne ; aucune extrapolation n'est présentée comme une mesure.

## 2. Inventaire

### 2.1 Suite unitaire — 375 tests, 10,70 s, 5 ignorés

`test.log:439` : `375 passed; 0 failed; 5 ignored; finished in 10.70s`. Répartition par module (nombre de tests) :

| module | n | ce qu'il couvre réellement |
|---|---:|---|
| `ui` | 163 | `matrix_html` (11), `audio_trim` (36), `room_settings` (14), `admin_menu` (14), `spaces` (9), `desktop` (9), `pins` (2), `unread` (6), `albums` (3), `poll` (7), `share_options` (3), `layout_settings` (2), `navigation` (7), `rich_text`, `scroll`, `shares`, `popout`, `emoji`, `image_viewer`, `chat`, `chat_video`, `transcripts`, `theme`… |
| `voice` | 29 | badge Soundboard (durée, son tardif, minuteur plus court), ADM, partage d'écran, préférences |
| `call_witness` | 21 | protocole témoin d'appel |
| `imports` / `chat_video` | 13 / 13 | staging, annulation, URL, découpe, remux |
| `media`, `config`, `backend` | 10 / 10 / 10 | décodage, préférences, orchestration (1 test backend ignoré) |
| `screenshare_options` | 8 | règles d'options de partage |
| `webrtc_log`, `cursor_overlay`, `meme_overlay` | 7 / 7 / 6 | tri de logs, overlay curseur/mème |
| reste (liens, layout, crop, vidéo, admin, modèles, tools, notifications, i18n, diagnostic, audio, raccourcis, cache, etc.) | ~78 | règles pures diverses |

Les 5 ignorés (`test.log:66,100,101,114,115`) exigent : serveur Matrix jetable (`SION_GPUI_TEST_SERVER`/`SION_GPUI_TEST_TOKEN`), caméra V4L2 réelle, machine réelle pour l'encodage, réseau Instagram et YouTube. Ils ne peuvent pas être verts en CI sans service.

**Avis :** aucun doublon franc dans cette suite ; 10,70 s pour 375 tests ne justifie aucune coupe. Les 36 tests de `audio_trim` se répartissent en propriétés distinctes (taux, multicanaux, dernière cellule partielle, plage hors piste), pas en répétitions.

### 2.2 Contrôles graphiques — 46 scripts de contrôle, 26 exécutés dans la campagne

Durées mesurées par zone (`areas/summary.txt`, `retry/summary.txt`). Un « échec précoce » signifie que le temps mural couvre l'abandon, pas la passe complète.

#### Chat et rendu

| script | scénarios | garde | durée |
|---|---|---|---|
| `check-gpui-chat.py` | 2 (`overflow`, `voice-roster`) | blocs Markdown, débordement, participants vocaux | 16 s |
| `check-gpui-formatted.py` | FR/EN | `formatted_body` → HTML autorisé, mentions | 5 s |
| `check-gpui-chat-media.py` | documents, historique, 3 visionneuses | bulles document/code, réactions couleur, fit/zoom | 19 s + 15 s |
| `check-gpui-chat-images.py` | 1 | vignettes compactes, légendes, menu média | nm (vert avant l'abandon) |
| `check-gpui-albums.py` | 2 | lignes d'album, mosaïque, galerie, historique | 4 s (échec harnais) |
| `check-gpui-chat-grouping.py` | 2 | avatar/nom par suite, album groupé | nm |
| `check-gpui-scroll-down.py` | FR/EN | flèche « aller en bas », butée | 19 s |
| `check-gpui-large-room.py` | 3 | 1500 membres, historique vide, photos différées | 7 s |
| `check-gpui-inline-video.py` | 1 | lecteur natif dans le message | 25 s |
| `check-gpui-composer.py` | 2 | collage externe, fichiers, envoi | 26 s (échec) |
| `check-gpui-autocomplete.py` | FR/EN | mentions `@`, emojis `:` | 24 s |
| `check-gpui-emoji.py` | 5 | popovers aux bords, cibles réelles | 7 s |
| `check-gpui-poll.py` | 2 (carte, formulaire) | création, votes, dépouillement | 37 s |
| `check-gpui-link-preview.py` | 3 | carte OG locale, silence E2EE | 12 s |
| **`check-gpui-pins.py`** | 5 | cartes, menu, aperçu à portée de requête, annulation, rapports | **217 s** |
| `check-gpui-modals.py` | 5 | occlusion : molette, survol, clic derrière | 104 s |
| `check-gpui-images.py` | 1 | grande planche d'images | nm |
| `check-gpui-members.py` | 3 | bande de membres compacte | nm |
| `check-gpui-unread.py` | 2 | pastille d'espace = somme du rail | nm |
| `check-gpui-voice-badges.py` | 3 | anneau + pastille Soundboard/Memeboard | 12 s |

#### Panneaux, paramètres, compte

| script | scénarios | garde | durée |
|---|---|---|---|
| `check-gpui-panels.py` | FR/EN | titres entiers, pastille à droite | 32 s |
| `check-gpui-settings.py` | FR + EN | cinq onglets, containment 280 px, ordre Tauri | nm |
| `check-gpui-advanced.py` | 1 | diagnostic, yt-dlp, purge, modèles, ordre des cartes | nm |
| **`check-gpui-disposition.py`** | FR + EN court | mode/côté du menu, navigation, tailles, modules, reset | **592 s** ; après F1 (18 nov.) : EN 57,7 s, FR 229,4 s mesurés (§5.1) |
| `check-gpui-layout.py` | 3–4 | glisser de modules, pile, partage flottant | nm |
| `check-gpui-account.py` | FR + EN court | appareils, nom, QR, déconnexion | 92 s |
| `check-gpui-image-cropper.py` | 6 (3 surfaces × FR/EN) | cadre, zoom, glisser, payload, annuler/Échap | nm |
| `check-gpui-language.py` | 1 | choix EN/FR/système persisté | nm |
| `check-gpui-controls.py` | 4 | éditeurs de cartes, raccourcis, survol du rail | 9 s (échec) |
| `check-gpui-feedback.py` | 3 | compte/rail, vague vocale, arrière-plan | nm |
| `check-gpui-admin.py` | 3 (2 FR + EN court) | jetons, salons, membres, création, filtre fédéré | nm |
| `check-gpui-remainder.py` | 5 | droits admin, 7 fonds, états de modèles | nm |

#### Partage, boards, imports, vidéo, plateforme

| script | scénarios | garde | durée |
|---|---|---|---|
| `check-gpui-share-stream.py` | 1 | 120 trames, PiP, curseur, son, géométrie | 64 s |
| `check-gpui-share-settings.py` | FR/EN | carte Partage de Canal, plafonds conditionnels | 66 s |
| `check-gpui-share-options.py` | FR/EN | modal Démarrer/Annuler/Appliquer, badge sans son | 45 s |
| `check-gpui-imports.py` | 8 (dont 2 EN) | modes exclusifs, staging, trimmer, URL, annulation | nm |
| `check-gpui-video-import.py` | 2 (FR + EN court) | import URL natif hors ligne | 127 s (retry complet) |
| `check-gpui-memes.py` | fenêtres natives | overlays mème | 8 s |
| `check-gpui-board-rights.py` | 2 | crayon/corbeille selon droits du board | 8 s |
| `check-gpui-native-video.py` | autonome | pixels/PCM, seek, boucles, LiveKit | nm |
| `check-gpui-atlas-stall.py` | 1 | contre-pression GPU | nm |
| `check-gpui-package.py` | archive | sept bibliothèques, aucun ffmpeg | nm |
| `check-gpui-translations.py` | — | 1212 clés FR/EN, jetons `{{ }}` | < 1 s |

**Niveau.** `check-gpui-translations.py` est statique (lecture des catalogues). Tous les autres scripts de la campagne sont graphiques (Xvfb/Lavapipe), sauf les tests d'intégration : `share-stream` (fenêtres et PiP réels), `memes` (fenêtres natives), `native-video` (décodeur + LiveKit), `video-import` (sous-processus yt-dlp hors ligne), `atlas-stall` (contre-pression GPU) et `package` (archive). `admin` est graphique mais sert ses logos par un serveur HTTP local, jamais par un compte réel.

### 2.3 Le script d'entrée ne couvre pas la suite

`verify-gpui-chat-appearance.sh` n'appelle que **14 contrôles graphiques** par défaut (lignes 16–115) et s'arrête au premier échec (`set -euo pipefail`). La campagne a dû rejouer 26 zones séparément : c'est la conséquence directe de `verify-chat.log:54-70`, où `check-gpui-albums.py` fait tomber le script au 2e contrôle. Aucun contrôle des onglets de **Paramètres** (`check-gpui-settings.py`, `check-gpui-advanced.py`), ni imports, mèmes, droits des cartes, contrôles, admin, membres, langue n'est atteignable depuis ce script. 17 scripts sur 48 ne sont pas cités ; 15 sont de vrais contrôles (dont la vérification de paquet), les deux autres étant le lanceur (`check-gpui-ui.py`) et la garde d'avertissements.

## 3. Coût mesuré

Somme des 26 zones exécutées : **1 512 s ≈ 25,2 min** (plancher : plusieurs zones ont échoué tôt).

Après application de F1, la passe EN de disposition tombe de 238,7 à 57,7 s (mesure du 18 nov., §5.1), soit **181,0 s de moins** que la contribution de cette zone à la somme ci-dessus ; les autres zones n'ont pas été rejouées dans cette passe.

| zone | durée | part | remarque |
|---|---:|---:|---|
| disposition | 592 s | 39 % | FR ≈ 338 s, EN ≈ 254 s (40 % de la zone) |
| pins | 217 s | 14 % | **197 s dans le seul scénario `parity-pins`** ; les 4 autres finissent en 19 s |
| share (3 scripts) | 175 s | 12 % | stream 64 s, settings 66 s, options 45 s |
| modals | 104 s | 7 % | 5 surfaces, occlusion |
| account | 92 s | 6 % | FR ≈ 85 s, EN ≈ 5–7 s (passes courtes) |
| room-settings | 140 s | 9 % | FR ≈ 133 s, EN ≈ 7 s (passes courtes) |

Deux causes distinctes expliquent les deux plus gros postes :

1. **Pins** : 11 blocs lourds exécutés dans `parity-pins` — `long_message()` ×3 (dont 720×1137), `report_preview()` 2 formats × 2 tailles, `thread_report()` 2 formats × 2 tailles (`check-gpui-pins.py:544-563`). Chaque bloc redimensionne la fenêtre, fait 20 crans de molette, mesure des pixels et vérifie les bornes de défilement.
2. **Disposition** : la même séquence de ~12 sélections déroulantes était rejouée à l'identique en FR et en EN (`check-gpui-disposition.py:312-313`, avant F1). Chaque `choose()` paie un clic, 0,8 s, 0,35 s, les flèches, puis un `settle()` de 2 trames ; chaque `show()` fait défiler le panneau de 280 px cran par cran. **F1 (18 nov.) supprime cette répétition** : l'EN s'arrête après le repli/dépliage et le containment, le FR garde les gestes (§5.1).

### 3.1 Coût de cadence, par usage

Somme des temps muraux, lancements d'application compris. Le « coût CI » ajoute la compilation et, pour le graphique, Xvfb + Lavapipe ; il n'a pas été mesuré sur un runner.

| usage | contenu | mesuré ici | coût CI |
|---|---|---:|---|
| boucle d'édition | `--check`, `--test`, traductions | 10,7 s + < 1 s | type-check et compilation debug |
| PR rapide | §6.2 | 548 s + ~110 s estimées | build debug + Xvfb/Lavapipe (non mesuré) |
| avant merge (layout/paramètres) | §6.3 | 442 s | idem |
| nightly | tout le reste | ≥ 522 s, hors zones nm (imports, settings, advanced, cropper, admin, native-video) | idem, fenêtres natives en plus |

Le point dur n'est pas la somme : c'est que la CI actuelle ne compile même pas le binaire debug avec ses tests (`--check` s'arrête aux métadonnées). Tant que ce pas n'existe pas, aucune des durées ci-dessus n'est reproductible en CI.

## 4. Recouvrements et doublons

### 4.1 Doublons à corriger

| # | assertion | où | preuve | verdict |
|---|---|---|---|---|
| D1 | Toute la séquence de disposition (mode, côté, navigation, tailles, modules, reset) | `check-gpui-disposition.py:221-292` (avant F1), rejouée pour `parity-settings` **et** `parity-settings-en` (ligne 312) | le script n'a aucune assertion dépendante de la langue : `language` ne sert qu'aux noms de captures (lignes 32, 97) | **doublon pur**, **corrigé par F1** : l'EN court mesure 57,7 s contre 238,7 s pour l'EN plein le même jour (§5.1) |
| D2 | Les 11 étapes de « Gérer l'Espace » (créer, rejoindre avec `via`, rattacher, retirer, bibliothèque, rôles, invitation, conservation, départ, accepter/refuser) | `check-gpui-spaces.py:26-398`, rejouées en EN par `main("-en", "parity-spaces-en")` (lignes 419-428) | aucune branche de langue dans `exercise()` ; `suffixe` ne sert qu'aux captures | **doublon pur** ; l'EN ne prouve rien de plus que le FR |
| D3 | Valeurs par défaut des aperçus de liens : `link_previews=True`, `preview_source="server_then_client"`, `previews_in_encrypted_rooms=False`, et présence des trois contrôles | `check-gpui-share-settings.py:157-164` **et** `check-gpui-settings.py:404-414`, même fixture `parity-settings` | les trois clés sont assertées deux fois au même niveau | **doublon** ; le propriétaire naturel est `check-gpui-settings.py` |
| D4 | « Disposition avancée » repliée, en bas de l'onglet Avancé | `check-gpui-disposition.py:190,199-204`, `check-gpui-advanced.py:224-226`, `check-gpui-settings.py:516-518` | trois scripts, même assertion, même fixture | **doublon** ; le propriétaire est `check-gpui-disposition.py`, l'EN de `settings.py` garde sa variante de largeur |
| D5 | Géométrie du logo de salon (36 px, carré, badge ancré en bas à droite) | `check-gpui-room-settings.py:294-308` **et** `check-gpui-image-cropper.py:237-253` | mêmes clés (`room-avatar`, `room-avatar-badge`, `roomdlg-header`) | **doublon** ; `image-cropper` est propriétaire |
| D6 | « L'avatar du compte ouvre le recadreur, Échap ne l'envoie pas » | `check-gpui-account.py:209-217` **et** `check-gpui-image-cropper.py:178-235` | même fixture `parity-account`, mêmes clés | **doublon** ; le point d'entrée est déjà prouvé par le propriétaire |
| D7 | Containment des contrôles de `share-settings-card` et `share-dock-card` | `check-gpui-settings.py:44` (table) + boucle `audit_tab`, **et** `check-gpui-share-settings.py:167-176,226-235` | mêmes clés, même état | **doublon partiel** : `settings.py` ajoute la bande de 280 px et le panneau, que `share-settings` n'assert pas pour la carte de réglages |

### 4.2 Recouvrements légitimes à conserver

| assertion | où | pourquoi ce n'est pas un doublon |
|---|---|---|
| Payload exact des mutations de salon | `ui/room_settings.rs:3944` (unit) vs `check-gpui-room-settings.py:342-345,361-371,401-444,508` | l'unitaire prouve la **règle** (`room_overrides`) ; le graphique prouve que le texte saisi et le bouton Enregistrer y arrivent |
| Somme des non-lus d'espace | `ui/unread.rs:396,422` (unit) vs `check-gpui-unread.py:31-62` | l'unitaire prouve l'arithmétique et l'exclusion du Soundboard ; le graphique prouve la pastille peinte et son ancrage |
| Plafonds de partage conditionnels | `ui/settings_parity.rs:1435` (unit) vs `share-settings:177,190-208` et `share-options:140-149` | la règle est unique, mais **deux surfaces** doivent la rendre (carte Paramètres et modal) ; parité oblige |
| Occlusion des modales | `check-gpui-modals.py:37-43` vs chaque contrôle de surface | le contrôle de surface prouve le contenu ; `modals` prouve que molette, survol et clic ne traversent pas |
| Droits admin | `ui/admin_menu.rs` (unit) vs `check-gpui-admin.py:504-533` et `remainder.py:43-44` | règle de métadonnées vs absence réelle des contrôles dans l'UI |
| Audit des cinq onglets | `check-gpui-settings.py` vs `check-gpui-advanced.py:95-98,237-245` | l'un balaie toutes les cartes ; l'autre prouve l'ordre Tauri et la fenêtre étroite |
| Passe EN courte | `room-settings.py:695-748`, `account.py:410-444`, `image-cropper.py:268-328`, `check-gpui-disposition.py` (F1, 57,7 s mesurées) | **modèle à suivre** : 5–7 s de captures et de clés, contre 133 s pour le FR ; aucune mutation rejouée |

### 4.3 Cas particulier : les rapports dans `check-gpui-pins.py`

Les 11 blocs de rapport ne sont pas des doublons : ils protègent des bugs utilisateur réels (tableaux qui gonflent la hauteur à ~149 400 px, bloc de code vide, aperçu qui ne s'arrête pas à la butée). Ils sont **mal rangés** : ils vivent dans le contrôle des épingles et représentent 91 % de la zone pins. Ils doivent rester, mais dans une passe lourde dédiée.

### 4.4 Préparation dupliquée et harnais recopiés

- `check-gpui-colored-buttons.py` rouvre les trois surfaces de `account`, `room-settings` et `share-options` (lignes 210-212) pour une assertion qui n'existe nulle part ailleurs : le contraste ≥ 3:1 au survol, la teinte d'erreur et la stabilité des bornes. Les trois lancements (~30 s) ne peuvent pas être supprimés sans perdre cette assertion ; une fusion dans les trois scripts hôtes ferait gagner ~30 s mais coupleraient la mesure pixel à leurs fixtures. **À garder tel quel**, après correction de la course sur les clés volatiles (échec `KeyError: 'device-remove-PHONE'`).
- 13 scripts réimplémentent leur propre stabilisation de `preview-layout.json` (`bounds()` avec deux lectures identiques, `stable_layout()`, `snapshot()`), avec des temporisations différentes (0,03 à 0,06 s, 5 à 8 s de budget). C'est la cause commune des échecs `colored-buttons` et de la classe « clé purgée à chaque frame ». Centraliser `bounds()`, `snapshot()` et `assert_absent()` dans `check-gpui-feedback.Fixture` supprimerait cette famille d'échecs sans toucher aux assertions.

## 5. Fusions et retraits proposés

Chaque proposition conserve la garantie par un test de régression nommé. Aucune suppression de couverture.

### F1 — Passe EN courte pour Disposition (± 254 s mesurées)

- **Fichier** : `build-scripts/check-gpui-disposition.py`.
- **État (18 novembre 2026) : appliqué.** La séquence et les assertions FR sont inchangées (seuls le champ `mode` et le message final ont été ajoutés) ; la branche `language == "en"` s'arrête après le containment, avant les gestes. Le JSON EN porte `"mode": "english-short"` et quatre contrôles ; le JSON FR porte `"mode": "french-exhaustive"` et ses huit contrôles.
- **Retiré** : l'exécution des gestes 221–292 pour `parity-settings-en` (liste ligne 312).
- **Remplacé par** un contrôle EN court dans la même fonction (branche `language == "en"`), sur le modèle de `room-settings.py:695-748` : onglet Avancé, section repliée absente au départ, en bas après `advanced-purge-card`, dépliée → trois cartes, et **containment des trois sélecteurs + libellés** dans `settings-disposition-card` (l'assertion 213-216, qui protège le bug `panel_select` et reste le cas limite en EN).
- **Garantie** : toutes les assertions retirées sont indépendantes de la langue et restent dans la passe FR ; la seule assertion dépendante de la longueur des libellés (containment) est conservée en EN. `check-gpui-settings.py:511-527` couvre déjà repli/dépli et la colonne de 280 px en anglais.
- **Régression à garder** : passe FR complète de `check-gpui-disposition.py`, plus `check-gpui-layout.py layout-stack` (déjà lancé par `--disposition-only`).

#### F1 appliqué — mesure et carte des assertions (18 novembre 2026)

Mesure sur le binaire combiné du **18 nov. 01:44:56**, 298 412 904 o, sha256 `283a4533cabc0c37c9f63b30f1455a52d13dd2477ad8d34218605c853406ed52`, **sans build** (seul le `.py` change) :

```sh
systemd-run --user --scope --quiet -p CPUQuota=400% -p MemoryHigh=6G \
  -p MemoryMax=12G -p IOWeight=10 nice -n 15 \
  python3 build-scripts/run-gpui-headless.py -- \
  python3 build-scripts/check-gpui-disposition.py parity-settings-en   # avant F1
# même commande après F1, puis:
  python3 build-scripts/check-gpui-disposition.py parity-settings      # FR exhaustif
```

| passe | code | temps mural | fenêtre | journal |
|---|---:|---:|---|---|
| EN plein, avant F1 | 0 | **238,7 s** | 01:50:49→01:54:48 | `avant/en-plein.stdout.log` |
| EN court, après F1 | 0 | **57,7 s** | 01:55:13→01:56:11 | `apres/en-court.stdout.log` |
| FR exhaustif, après F1 | 0 | **229,4 s** | 01:57:13→02:01:03 | `apres/fr.stdout.log` |

Gain EN : **181,0 s (75,8 %)** ; la zone FR+EN passe de 468,1 s à 287,1 s (**−38,7 %**), hors `check-gpui-layout.py layout-stack`. Les trois passes ont tourné seules, dans les mêmes limites et le même rendu (Xvfb + Lavapipe, `LP_NUM_THREADS=1`) ; aucune autre exécution graphique concurrente. La passe FR n'a pas été modifiée : ses 229,4 s du jour ne se comparent pas aux 338 s de la campagne (charge et état machine différents). Sorties brutes et provenance : `sion-gpui/artifacts/disposition-f1-2026-11-18/` (`provenance.txt`, journaux, PNG, JSON, layout final).

Carte des assertions retirées de l'EN — aucune n'est supprimée :

| assertion retirée de l'EN | où elle survit |
|---|---|
| mode du menu plein → rail → plein | FR, `checks` « sidebar mode full/rail » |
| côté du menu droite → gauche | FR, « sidebar side » |
| navigation des espaces haut → bas | FR, « space navigation » |
| panneau droit +20 px puis 360 | FR, « panel size step and reset » |
| largeur du menu 280 puis 260 | FR, « menu width step and reset » |
| module Membres : croix focalisée, Échap, focus rendu | FR, « Escape closes the focused module and returns focus » |
| modules Membres + Épinglés, ordre Épinglés avant Membres | FR, « module visibility and order » |
| reset global : positions vidées, modules et mode conservés | FR, « global reset scope » |

Conservé dans les deux passes : panneau à 280 px, absence de `page-disposition` dans Général, en-tête replié par défaut, position sous `advanced-purge-card`, trois cartes au dépliage, et containment des trois sélecteurs + libellés dans `settings-disposition-card`. Rects relevés après la passe EN courte (`apres/parity-settings-en.final-layout.json`) : panneau `[1148, 12, 280, 876]`, carte `[1164, 679, 248, 334]`, sélecteurs `[1180, …, 216, 36]`, libellés `[1195, …, 172, 16]` — les trois libellés tiennent dans leur champ et les trois champs dans la carte. Le containment des autres cartes en anglais reste couvert par `check-gpui-settings.py` (`audit_tabs`, non rejoué dans cette passe), qui n'est pas appelé par `verify-gpui-chat-appearance.sh` (limite déjà notée §2.3, inchangée).

**Limites** : rendu logiciel uniquement, une passe par condition, pas de GPU réel, Wayland, Windows ni endurance. La capture EN `haut` ne montre que les deux premiers sélecteurs (le troisième tombe sous le viewport) ; le troisième n'est prouvé que par son rect asserté. Aucun échec localisé, aucun `[panic]`, aucun orphelin ; l'instance utilisateur PID 460925 n'a pas été touchée.

### F2 — Passe EN courte pour « Gérer l'Espace » (durée non mesurée)

- **Fichier** : `build-scripts/check-gpui-spaces.py`.
- **Retiré** : les mutations des étapes 5 à 11 pour `parity-spaces-en` (création, `via`, rattachement, retrait, bibliothèque, rôle, invitation, conservation, départ, acceptation/refus).
- **Remplacé par** : ouverture de la fenêtre admin, parcours des six onglets avec `space-tab-*` + `dedans()` + capture, ouverture de « Choisir des salons » avec présence/absence des badges, vue d'invitation, capture.
- **Garantie** : chaque payload retiré reste asserté à l'identique dans la passe FR (lignes 261-353) ; l'EN ne fait que rejouer les mêmes clés d'état.
- **Régression à garder** : passe FR intégrale ; `check-gpui-image-cropper.py space_english` pour le logo d'espace en EN.

### F3 — Scinder `check-gpui-pins.py` en rapide / rapports (197 s → ~20 s estimées)

- **Fichier** : `build-scripts/check-gpui-pins.py`.
- **Ajout** : un drapeau `--no-reports` (jeu rapide) et `--reports-only` (jeu lourd), autour du bloc `check-gpui-pins.py:544-563`.
- **Jeu rapide conservé** : liste virtualisée et ses 6 lignes, `verify()`, clic sur l'épinglé courant, menu ⋯, ouverture d'un ancien épinglé, portée de requête (mauvais id / mauvais salon ignorés), annulation, erreur + retry, réponse à l'ancien message, édition, image et vidéo anciennes, ordre des actions.
- **Jeu lourd conservé** : `long_message()` ×3, `report_preview()` ×4, `thread_report()` ×4 — tableaux, blocs de code, butée de défilement à 718×1150 et 1440×900, fil virtualisé.
- **Garantie** : aucun code d'assertion n'est supprimé ; le même scénario `parity-pins` est simplement exécuté deux fois avec des sous-ensembles. La couverture des rapports reste identique dans la passe lourde.

### F4 — Retirer le bloc « aperçus de liens » de `check-gpui-share-settings.py` (± 5 s, non mesuré)

- **Retiré** : lignes 157-164 (trois défauts + trois `show()` + capture `link-previews`).
- **Garantie** : `check-gpui-settings.py:404-414` assert les mêmes clés, les mêmes défauts et les bascules sur la même fixture `parity-settings` ; `check-gpui-link-preview.py` garde la règle de confidentialité E2EE.
- **Régression à garder** : `check-gpui-settings.py` bloc aperçus de liens, et `check-gpui-link-preview.py` (3 scénarios).

### F5 — Un seul propriétaire pour le recadreur et la section repliée (± 5 s, non mesuré)

- **Retiré** : `check-gpui-account.py:209-217` (ouverture/Échap du recadreur) et `check-gpui-room-settings.py:294-308` (géométrie du logo), déjà couverts par `check-gpui-image-cropper.py:178-235,237-253`.
- **Conservé** dans `room-settings.py` : l'absence de badge et de recadreur **sans droits** (lignes 554-559), qui est une règle de droits et non de géométrie.
- **Retiré** : la triple assertion « section repliée en bas » de `check-gpui-advanced.py:224-226` ; propriétaire `check-gpui-disposition.py:199-204` (+ variante EN dans `settings.py`).
- **Régression à garder** : `check-gpui-image-cropper.py` (6 scénarios), `check-gpui-disposition.py`, `check-gpui-settings.py` EN.
- **Non recommandé** : retirer les clés de partage de la table `check-gpui-settings.py:44`. `share-settings` n'assert pas aujourd'hui la carte dans le panneau ni la bande de 280 px ; il faudrait d'abord y ajouter `contains(panel, share-settings-card)`, sinon la garantie de colonne est perdue.

## 6. Jeu rapide et contrôles séparés

Les durées sont celles du binaire de référence. « + build » signifie que le binaire debug et les dépendances sont déjà compilés ; à froid, la CI annonce ~10 min pour `--check` (`ci.yml:281-287`), non mesuré ici.

### 6.1 Boucle d'édition — ~45 s après compilation

```sh
bash build-scripts/run-gpui.sh --check
bash build-scripts/run-gpui.sh --test -- --test-threads=1
python3 build-scripts/check-gpui-translations.py
```

10,70 s mesurées + < 1 s + type-check (~30 s à chaud selon le skill). C'est le seul jeu qui devrait tourner à chaque édition.

### 6.2 Jeu rapide — ~9,1 min mesurées, ~11 min avec les trois zones à mesurer

| contrôle | durée |
|---|---:|
| `check-gpui-chat.py` | 16 s |
| `check-gpui-formatted.py` | 5 s |
| `check-gpui-chat-media.py` (documents + 3 visionneuses) | 34 s |
| `check-gpui-scroll-down.py` | 19 s |
| `check-gpui-large-room.py` | 7 s |
| `check-gpui-panels.py` | 32 s |
| `check-gpui-account.py` | 92 s |
| `check-gpui-room-settings.py` (FR + EN court) | 140 s |
| `check-gpui-share-settings.py` (FR/EN) | 66 s |
| `check-gpui-share-options.py` (FR/EN) | 45 s |
| `check-gpui-autocomplete.py` | 24 s |
| `check-gpui-emoji.py` | 7 s |
| `check-gpui-poll.py` | 37 s |
| `check-gpui-link-preview.py` | 12 s |
| `check-gpui-voice-badges.py` | 12 s |
| **sous-total mesuré** | **548 s** |
| `check-gpui-pins.py --no-reports` (F3) | ~20 s estimées |
| `check-gpui-albums.py`, `check-gpui-composer.py` après correction du harnais | ~90 s estimées |
| **total** | **~11 min** |

Commandes :

```sh
bash build-scripts/verify-gpui-chat-appearance.sh --formatted-only   # exemple d'entrée par zone
SION_GPUI_HEADLESS=1 python3 build-scripts/run-gpui-headless.py -- \
  python3 build-scripts/check-gpui-pins.py parity-pins --no-reports
```

### 6.3 Jeu ciblé « disposition et paramètres » — ~7,4 min mesurées + zones non mesurées

- `check-gpui-disposition.py parity-settings` (FR seul) : 338 s mesurées dans la campagne ; **229,4 s mesurées le 18 nov.** sur le binaire combiné (§5.1).
- `check-gpui-layout.py layout-stack` : nm.
- `check-gpui-settings.py` (FR + EN) : nm.
- `check-gpui-advanced.py` : nm.
- `check-gpui-modals.py` : 104 s mesurées.
- `check-gpui-colored-buttons.py` : nm en passe complète (échec au 1er scénario) ; 3 lancements.

Après F1, les deux passes de `check-gpui-disposition.py` totalisent **287,1 s** mesurées (229,4 + 57,7) au lieu des 592 s de la campagne, `layout-stack` exclu.

À lancer avant merge sur toute touche à `ui/mod.rs`, `components.rs`, `layout*`, `settings*`, `spaces*`, `room_settings*`.

### 6.4 Suite lourde — nightly ou avant release

- `check-gpui-pins.py parity-pins --reports-only` (les 11 blocs de rapport).
- `check-gpui-disposition.py parity-settings-en` (passe courte F1, **57,7 s mesurées le 18 nov.**) et `check-gpui-spaces.py` (FR + EN court F2).
- `check-gpui-imports.py` (8 scénarios), `check-gpui-video-import.py` (127 s).
- `check-gpui-share-stream.py` (64 s, fenêtres réelles), `check-gpui-native-video.py`, `check-gpui-atlas-stall.py`.
- `check-gpui-memes.py`, `check-gpui-board-rights.py`, `check-gpui-admin.py`, `check-gpui-remainder.py`, `check-gpui-image-cropper.py`, `check-gpui-controls.py`, `check-gpui-feedback.py`, `check-gpui-members.py`, `check-gpui-unread.py`, `check-gpui-language.py`, `check-gpui-large-room.py`, `check-gpui-poll.py`.
- `check-gpui-package.py` (déjà en CI Linux).

## 7. Contrôles absents de la CI, par priorité

`ci.yml` n'exécute **aucun** test du crate `sion-gpui` : `test-rust` lance `src-tauri`, `sion-matrix` et `sion-camera-effects` (lignes 102-121) ; `gpui-linux-video` fait `--check` + paquet (lignes 281-320) ; les deux jobs Windows/Linux vidéo ne touchent que le module FFmpeg.

### M1 — Traductions (le meilleur rapport valeur/coût)

```sh
python3 build-scripts/check-gpui-translations.py
```

Aucune dépendance, aucun binaire, < 1 s, 1 212 clés FR/EN et les jetons `{{ }}`. À ajouter comme pas distinct dans `test-js` ou dans `gpui-linux-video`. Garantit ce que la campagne vérifiait en fin de chaque passe.

### M2 — Les 375 tests unitaires

```sh
bash build-scripts/run-gpui.sh --test -- --test-threads=1
```

10,70 s d'exécution, mais elle exige un profil debug compilé. Le pas `--check` de `gpui-linux-video` produit des métadonnées, pas des objets : `--test` recompilera, même à chaud du cache `cargo`. Le remplacement le plus économe est de **remplacer** `run-gpui.sh --check` par `run-gpui.sh --test -- --test-threads=1` dans ce job : la garde d'avertissements s'applique aux deux, le crate n'a qu'une cible binaire (donc `--all-targets` n'ajoute rien ici), et le paquet release suit. Réserves : les 5 ignorés restent ignorés (caméra, réseau, serveur) ; les tests audio partagent un état global, d'où `--test-threads=1` (déjà forcé par `run-gpui.sh:27-30`).

### M3 — Un smoke GPUI (faisable, à encadrer)

Le plus petit scénario utile est `check-gpui-chat.py` (16 s, 2 scénarios, aucun média). Prérequis sur le runner :

```sh
sudo apt-get install -y xvfb xdotool imagemagick python3-pil mesa-vulkan-drivers
bash build-scripts/run-gpui.sh --build-only
SION_GPUI_TEST_VULKAN=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json \
  python3 build-scripts/run-gpui-headless.py -- python3 build-scripts/check-gpui-chat.py
```

`run-gpui-headless.py` accepte aussi `SION_GPUI_XVFB` (lignes 25-27) et fixe `SION_GPUI_HEADLESS=1` lui-même. Réserves : rendu logiciel uniquement, pas de GPU, pas de Wayland, pas de Windows, polices et `import` d'ImageMagick à valider sur le runner ; un échec de capture ne doit pas être confondu avec un échec produit. Si ce smoke s'avère instable en CI, garder M1 + M2 et laisser le graphique en local.

### M4 — Agrégateur de zones (facultatif mais structurant)

Le script actuel s'arrête au premier échec. Un lanceur qui exécute chaque zone dans son propre scope, agrège les codes et écrit un `summary.txt` (comme `areas/summary.txt`) rendrait la suite mesurable en une invocation. Sans cela, chaque campagne reste une série de 26 commandes manuelles.

## 8. Actions classées

| # | action | bénéfice | coût / preuve |
|---|---|---|---|
| **A1** | Ajouter M1 et M2 à la CI (`translations` + `run-gpui.sh --test`) | **couverture mesurée** : 375 tests et 1 212 clés à chaque push ; **risque évité estimé** : les règles pures cessent d'être non testées en CI | **mesuré** : 10,70 s + < 1 s d'exécution ; compilation à froid non mesurée, et `--test` fait la génération de code que `--check` évite |
| **A2** | Rendre la suite verte : traiter les 5 échecs de la référence — 3 défauts de harnais prouvés ou très probables (albums filtre `message-`, colored-buttons clé purgée, spaces état après création) et 2 échecs fonctionnels à qualifier (controls saisie, composer collage) | **bénéfice estimé** : sans suite verte, aucune durée ni fusion n'est interprétable ; **mesuré** : 5 zones rouges et 2 intermittentes sur 26 | **mesuré** : albums 4 s, colored-buttons 10 s, spaces 26 s, controls 9 s, composer 26 s (échecs) ; cause et fichier cités dans `plan-qualite-gpui.md` §1 |
| **A3** | Scinder pins (F3) | **coût actuel mesuré** : 197 s dans `parity-pins` ; **gain estimé** : ~20 s pour le jeu rapide, les 11 blocs de rapport restant en nightly | **mesuré** : 197 s pour `parity-pins`, 19 s pour les 4 autres scénarios |
| **A4** | Passes EN courtes Disposition + Espaces (F1, F2) et retrait du bloc aperçus de liens dupliqué (F4) | **F1 appliqué le 18 nov.** : gain mesuré **181,0 s** sur disposition (238,7 → 57,7 s, −75,8 %) ; F2/F4 restent à faire | **mesuré** : disposition EN 238,7 s avant, 57,7 s après, FR 229,4 s le même jour sur le binaire `283a4533…` (§5.1) |
| **A5** | Un seul propriétaire par assertion dupliquée (F5) + tests unitaires manquants pour les règles de disposition (pas de +20, largeur 260, reset qui garde modules et mode, ordre des modules) | **bénéfice estimé** : supprime 3 doublons de même niveau et permet d'alléger plus tard le contrôle graphique sans perdre la règle | **non mesuré** : ≤ 10 s de gestes en moins ; bénéfice surtout de maintenance. Les tests unitaires existants (`layout_settings.rs:453-482`) ne couvrent que les tailles par défaut et l'aperçu |

## 9. Réserves

- Toutes les durées viennent d'un rendu **logiciel** (Xvfb + Lavapipe, `LP_NUM_THREADS=1`) sur 16 cœurs ; un GPU réel, Wayland ou Windows peuvent changer les temps de trame et la stabilité des gestes.
- Les zones marquées « nm » n'ont pas été mesurées dans cette campagne ; aucune estimation n'est présentée comme une mesure.
- Les tests `#[ignore]` (caméra, Instagram, YouTube, aller-retour chiffré) restent hors de toute suite CI : ils exigent un périphérique ou un serveur jetable et ne peuvent pas être remplacés par un mock sans perdre la preuve.
- Hormis F1, aucun test ni workflow n'a été modifié par cet audit ; les propositions F2–F5 supposent la suite verte (A2) avant d'être appliquées.
- **Exception F1** : appliquée le 18 novembre 2026 et mesurée sur le binaire combiné `283a4533…` (18 nov. 01:44:56), sans build. Les durées avant/après (238,7 / 57,7 s) viennent de deux passes isolées, une par condition, en Xvfb + Lavapipe ; ni GPU réel, ni Wayland, ni Windows, ni endurance. Le FR reste la seule passe exhaustive et aucune assertion n'a été supprimée : la carte des reports est en §5.1.
- Le smoke GPUI en CI ne prouvera ni GPU réel, ni Wayland, ni Windows, ni un serveur réel : il prouve qu'un binaire démarre, peint et répond à des gestes sur Xvfb.
