# Parité du menu « Disposition » — audit du 15 novembre 2026

Branche `feat/gpui-interface`, référence Tauri **v2.0.2** (tag `v2.0.2`).
Audit **en lecture seule** : aucun fichier de code n'a été modifié ; seul ce
document est créé. Aucun stash, checkout, add ni commit. L'instance
`sion-gpui` de l'utilisateur n'a pas été touchée ; les processus d'aperçu
laissés par un harnais interrompu ont été arrêtés avant les essais.

## Emplacement depuis le 17 novembre 2026

Les trois cartes de l'ancienne page « Disposition » (menu des salons, modules,
taille des panneaux) ne sont plus dans **Paramètres → Général**. Elles sont
repliées dans une section **« Disposition avancée »**, tout en bas de l'onglet
**Avancé** : en-tête cliquable avec chevron (`▸`/`▾`), fermé par défaut, état
ouvert/fermé gardé pour la session (champ `SionApp::disposition_advanced_open`,
pas une préférence persistée). Une phrase d'aide courte FR/EN rappelle que ces
réglages se font aussi directement à la souris : Ctrl+B, poignée `⠠⠿`, bords
des panneaux, double-clic pour rétablir.

La mise à 280 px remplace les anciens boutons segmentés :

- **« État du menu »**, **« Côté du menu »** et **« Barre des espaces »** sont
  des sélecteurs déroulants (`settings_select`, le champ de « Langue ») ; plus
  de « Rail d'icônes » ou de « Masqué » seuls sur une ligne.
- Chaque **module** tient sur une ligne : nom elliptique, zone actuelle en
  9 px, flèches ↑ ↓ de 18 px et interrupteur d'affichage de 34×18 px.
- Les **tailles** alignent leurs trois boutons −, +, ↺ dans une colonne fixe de
  26 px, quel que soit le libellé (« Largeur du menu · 260 px » compris).

L'onglet **Général** reprend l'ordre Tauri (`SettingsPanel.tsx:439-611`) :
Apparence, Taille du texte (ajout GPUI, sa place logique sous Apparence),
fonds, profil, puis Langue → « Canal au démarrage » → « Rejoindre en vocal »,
cette dernière ligne n'apparaissant que si le salon choisi est vocal. Le champ
« Canal au démarrage » ouvre désormais une liste peinte à la racine (jamais
rognée par la colonne de 280 px) : logo du salon (`bare_tile`) ou pastille
colorée à l'initiale pour un vocal, badge haut-parleur sur les vocaux, `#`
pour un textuel sans logo, nom en ellipse, entrée « Aucun », regroupement par
espace quand tous les salons en ont un, recherche affichée au-delà de quinze
salons, hauteur bornée à 320 px avec barre de défilement et liste contenue
dans la fenêtre. La valeur sélectionnée garde son logo dans le champ.

Preuves : `check-gpui-settings.py` (ordre des sections de Général, « Disposition
avancée » absente de Général puis repliée en bas d'Avancé, dépliée et contenue
à 280 px, pastilles et badges peints au pixel, préférence du canal enregistrée,
« Rejoindre en vocal » conditionnel, FR+EN), `check-gpui-disposition.py` FR/EN
(sélecteurs, modules, tailles, reset, Échap) et `check-gpui-advanced.py`
(section repliée/dépliée + fenêtre étroite). Captures :
`sion-gpui/artifacts/settings-nov8/settings-channel-menu.png`,
`settings-advanced-disposition-{menu,modules,sizes}.png` et
`sion-gpui/artifacts/disposition/disposition-{fr,en}-{haut,bas}.png`.

## Résumé exécutif

> **Lot livré le 15 novembre 2026** : les écarts de cet audit sont corrigés
> (P0.1 défilement, titre, menu, aperçu de glisser, clavier/focus, seuil
> 1100 px, page complétée et instrumentée). Le résumé et les tableaux ci-dessous
> décrivent l'état **avant** le lot ; les cellules « État GPUI » ont été mises à
> jour, et la section « Livré le 15 novembre 2026 » en fin de document donne les
> preuves (tests purs, `check-gpui-disposition.py`, `check-gpui-layout.py
> layout-stack`, captures).

1. **La référence n'a pas de page « Disposition ».** Tauri v2.0.2 ne contient
   ni page, ni menu « Dispositions » : le composant `LayoutPresetsMenu` a été
   supprimé par `0732615`, et `docs/interface-bulles.md:101` le confirme
   (« Ctrl+Maj+L et les presets de disposition sont retirés »). La page GPUI
   `Compte → Disposition` est donc une surface **propre au port**, pas un
   écran à copier. Les clés `layout.presets*` qui subsistent dans
   `public/locales/fr/translation.json:94-100` sont mortes.
2. **Le « menu Disposition » le plus visible — le menu de position d'un
   panneau — est fonctionnel mais inachevé.** Il liste bien les quatre bords
   et Avant/Après, mais à plat : pas de groupe « Ordre », pas de coche sur la
   zone courante, pas de séparateur, et le bouton ressemble à du texte nu
   (ni fond ni chevron) alors que le `<select>` Tauri en affiche un.
3. **La page `Compte → Disposition` est titrée « Réglages »** (FR) ou
   **« Adjustments »** (EN) : `open_page` retombe sur
   `camera.effects.adjustments` (`sion-gpui/src/ui/dialogs.rs:613-621`). Le
   titre « Disposition » n'existe que dans la carte interne.
4. **Bug d'accès réel : cinq modules empilés dans une colonne la font
   déborder sans défilement.** Mesuré : zone droite de 800 px, cinq cartes de
   178 px + 4 gouttières de 12 px = 938 px ; la dernière carte descend à
   y=959, sous la fenêtre (900 px). Tauri fait défiler la colonne
   (`src/index.css:589`, `overflow-y:auto` + barre fine). Preuve :
   `~/.hermes/cache/scratch/probe-disposition/cinq-a-droite.png`.
5. **L'aperçu de glisser est partiel.** GPUI affiche une petite pastille avec
   le titre qui suit le pointeur et un rectangle teinté de la **zone**
   (1138×394 px mesurés), pas de la taille finale du panneau (358×280). Tauri
   atténue la source, affiche une carte de 230 px avec le nom de la
   destination et « Relâche pour placer », et peint le rectangle exact de
   destination (`src/index.css:603-615`, `ModuleEnMain.tsx:12-20`). Le
   `docs/parite-gpui.md:138` demande d'ailleurs encore de vérifier « l'aperçu
   de la disposition future ».
6. **Clavier et accessibilité absents** sur les poignées de redimensionnement,
   la poignée de la barre des espaces, la fermeture d'un panneau par Échap et
   la restitution du focus — tous présents dans `ResizeHandle.tsx`,
   `RailServeurs.tsx:40-47` et `PanneauLateral.tsx:40-52`.
7. **Seuil étroit divergent** : le menu passe en rail à **850 px** côté GPUI
   (`desktop.rs:416-417`) contre **1100 px** côté Tauri (`useFenetreEtroite.ts:11`
   + `Sidebar.tsx:114`). À 900 px, GPUI garde la grande colonne et comprime
   le fil à ~290 px ; Tauri affiche le rail.
8. **La page n'est pas un éditeur complet** : aucun module listé, aucune
   position/ordre, aucun lien vers les fonds, aucune largeur de menu, pas de
   reset par zone.
   Ses propres contrôles ne sont pas instrumentés (`record_bounds` absent,
   sauf `record-shortcut-push`) donc aucun scénario ne les clique ni ne les
   vérifie.

**Non-écarts à ne pas « corriger » pour la parité** : les presets
Chat/Voix/Streaming (retirés de Tauri), les favoris de soundboard (retirés de
Tauri, `useSettingsStore.ts:50-58`) et le côté du menu (l'état existe dans le
store Tauri mais aucun contrôle ne l'expose ; `App.tsx:434-436` le lit seulement).
Le reset global et la page elle-même sont des ajouts GPUI.

---

## Référence et méthode

- Référence lue : `src/stores/useLayoutStore.ts`,
  `src/components/layout/{PanneauLateral,apercuPlacementModule,useDeplacementModule,ModuleEnMain,ResizeHandle,Sidebar,RailServeurs,MainArea,SettingsPanel,PanelBackground}.tsx`,
  `src/components/sidebar/AccountPopover.tsx`, `src/index.css`,
  `public/locales/{fr,en}/translation.json`, `docs/interface-bulles.md`,
  `docs/parite-gpui.md`, et la capture Tauri
  `Capture d'écran_20261107_183330.png`.
- Port GPUI lu : `sion-gpui/src/ui/{layout_settings,panels,desktop,settings,appearance,chat,mod,dialogs,account}.rs`,
  `sion-gpui/src/layout.rs`.
- Vérifications exécutées le 15/11 (sorties brutes) :
  - `check-gpui-layout.py workspace` → OK (repli, annulation Échap, quatre
    bords, redimensionnement, favori, navigation, fenêtre étroite).
  - `check-gpui-layout.py layout-many` → OK (ordre, fermeture isolée, étroit).
  - `check-gpui-layout.py share-floating` → OK (déplacement, taille,
    réintégration, persistance).
  - `check-gpui-panels.py` FR + EN → OK (titres entiers, menu et croix
    entiers à 300 px).
  - `check-gpui-controls.py parity-shortcuts` → OK (Disposition atteinte,
    maintien enregistré).
  - `check-gpui-translations.py` → OK, 975 clés FR/EN.
  - `verify-gpui-chat-appearance.sh` relu : il n'a **aucune branche
    disposition** ; `--panels-only` couvre les en-têtes de boards, pas la page
    Disposition.
- Aucun scénario existant ne clique les contrôles de la page Disposition ni
  n'empile cinq modules dans une même colonne : ce sont les deux angles morts
  principaux du harnais.

---

## Inventaire et tableau de parité

Légende : **OK** = conforme et vérifié ; **Partiel** = présent mais incomplet
ou différent ; **Cassé** = présent et fautif ; **Absent** = non porté ;
**Hors référence** = ajout GPUI sans équivalent Tauri v2.0.2.

### A. Surfaces, modes et persistance

| # | Comportement Tauri (référence) | État GPUI | Preuve | À faire |
|---|---|---|---|---|
| A1 | Cinq modules (`members`, `soundboard`, `memeboard`, `transcript`, `pinned`), plusieurs ouverts, état persisté | OK | `useLayoutStore.ts:32,102-110,205-239` ; `layout.rs:6-12` ; `mod.rs:3126-3145` ; `layout-many` OK | — |
| A2 | Page « Disposition » | Hors référence | Aucun composant/page en v2.0.2 ; entrée GPUI `account.rs:344-349` ; page `layout_settings.rs:5-262` | Décider si elle reste une modale ou rejoint les cinq onglets Réglages |
| A3 | Titre de la surface | OK | `dialogs.rs` `page_title` : `Page::Layout => profile.section.disposition` = « Disposition » FR / « Layout » EN ; test pur `the_layout_page_has_its_own_title_in_both_languages` ; captures `artifacts/disposition/disposition-haut.png` et `-en` | — |
| A4 | Surface de réglages 280 px à cinq onglets | Partiel | Tauri `SettingsPanel` 280 px ; GPUI réglages 280 px (`settings.rs`), mais Disposition rendue en modale 498×598 mesurée (`dialog`) | Aligner ou assumer explicitement ; la page est aujourd'hui hors du panneau Réglages |
| A5 | Presets Chat / Voix / Streaming | OK (non-écart) | Supprimés par `0732615` (`LayoutPresetsMenu`, `layoutPresets`) ; `docs/interface-bulles.md:101` ; clés mortes `translation.json:94-100` | Ne pas les réintroduire au nom de la parité |
| A6 | Côté du menu gauche/droite | Hors référence | `sidebarSide` jamais modifié dans le React v2.0.2 (`App.tsx:434-436` seulement) ; boutons GPUI `layout_settings.rs:28-50` | — |
| A7 | Réinitialisation globale | Hors référence | Tauri n'a que `resetSidebar` (`useLayoutStore.ts:194`) et le double-clic par poignée ; GPUI `reset-layout` `mod.rs:3089-3094` | Documenter la portée : garde les fonds, vide les positions, ne ferme pas les modules |
| A8 | Persistance de la disposition | OK | `sion-layout` v8 + migration (`useLayoutStore.ts:137-168,263-296`) ; GPUI `preferences.json` + `DesktopLayout::normalize` (`layout.rs:106-153`) | — |

### B. Carte de panneau (en-tête et états)

| # | Comportement Tauri | État GPUI | Preuve | À faire |
|---|---|---|---|---|
| B1 | En-tête : poignée ⠿ + titre, compteur, recherche (membres en haut/bas), position, fermeture | OK | `PanneauLateral.tsx:34-84` ; `panels.rs:262-360` ; `check-gpui-panels` FR/EN | — |
| B2 | Titre entier, sans ellipse | OK | `panels.rs:300-319` ; contrôle FR/EN à 300 px | — |
| B3 | Compteur (pastille) | OK | `PanneauLateral.tsx:24-32` ; `panels.rs:424-445` ; déplacé au sous-titre pour les boards comme convenu | — |
| B4 | Recherche dans l'en-tête des membres en zone haute/basse | OK | `PanneauLateral.tsx:38,60` ; `panels.rs:321-329` | — |
| B5 | Fermer un module sans fermer les autres | OK | `fermerPanneau` ; `layout-many` (fermeture isolée) OK | — |
| B6 | Échap ferme le panneau | OK | `PanneauLateral.tsx:52` ; `panels.rs` carte `panel-card-{key}` : `on_key_down` Échap → `UiAction::Panel`, remonté depuis la croix focalisée ; `check-gpui-layout.py layout-stack` (Échap annule un glisser) et `check-gpui-controls` | — |
| B7 | Focus placé sur la croix à l'ouverture, rendu à l'origine à la fermeture | OK (⌘) | `PanneauLateral.tsx:40-48` ; `desktop.rs` `DispositionState` (`pending_focus`, `return_focus`, `disposition_focus`) + `UiAction::Panel` dans `mod.rs` ; trace `preview-focus.json` (clés réellement focalisées) ; la sémantique Tauri de restitution est portée, pas encore rejouée par un scénario dédié | — |
| B8 | Libellés/aria des commandes icône (fermer, redimensionner, glisser) | OK (tooltips) | Tauri `aria-label`/`title` ; GPUI : tooltips `chat.close`, `layout.resizePanel`/`resizeSidebar`, `layout.dragPanel`, `layout.moveSpaces`, `layout.showSidebar` (clés partagées, FR/EN vérifiées par `check-gpui-translations.py`) ; GPUI n'a pas d'arbre d'accessibilité, dit et assumé | — |

### C. Menu de position (« menu Disposition » d'un panneau)

| # | Comportement Tauri | État GPUI | Preuve | À faire |
|---|---|---|---|---|
| C1 | Quatre destinations : gauche, droite, haut, bas | OK | `PanneauLateral.tsx:61-72` ; `desktop.rs:81-133` ; capture `menu-panneau.png` | — |
| C2 | Ordre : Avant / Après | OK (fonction) | `PanneauLateral.tsx:73-76` + `ordonnerPanneau` ; `mod.rs:3150-3195` (échange avec le voisin) | — |
| C3 | Groupe « Ordre » et séparation visuelle | OK | `PanneauLateral.tsx:73-76` ; `desktop.rs` `layout_menu` : `menu.separator().label(t("layout.panelOrder"))` avant Avant/Après | — |
| C4 | Zone courante visible dans le menu | OK | `PanneauLateral.tsx:66` ; `PopupMenuItem::new(zone_label(zone)).checked(zone == current)` dans `layout_menu` (le bouton affiche aussi la valeur) | — |
| C5 | Affordance du contrôle : fond `surface-container-low`, rayon 6, chevron | OK | `src/index.css:600` ; `layout_menu` : `.bg(p.card)`, `.rounded(px(6.))`, `.border_1()`, `.dropdown_caret(true)` (chevron du Button gpui-component), 90×24 comme Tauri | — |
| C6 | Libellé « Haut » | OK | `desktop.rs` `zone_label` sert le menu **et** la page : `layout.zoneTop` = « Haut » / « Top » partout | — |
| C7 | Menu de la barre des espaces | OK | Tauri par glisser/flèches ; GPUI menu quatre zones (`layout_menu`, `key == "espaces"`), sans Avant/Après | — |

### D. Glisser-déposer des modules

| # | Comportement Tauri | État GPUI | Preuve | À faire |
|---|---|---|---|---|
| D1 | Glisser par le titre ou la poignée, seuil ~5 px | OK | `useDeplacementModule.ts:38-57` ; GPUI `on_drag` `panels.rs:279-293` | — |
| D2 | Échap annule sans changer les préférences | OK (vérifié) | `useDeplacementModule.ts:20-35` ; `check-gpui-layout.py workspace` OK | — |
| D3 | Annulation sur perte de focus fenêtre | Partiel (non vérifié) | `useDeplacementModule.ts:29` (`window blur`) ; aucun code GPUI explicite | Vérifier le comportement GPUI, sinon ajouter |
| D4 | Source atténuée (opacité .45) + contour accent | OK | `src/index.css:609-610` ; `panels.rs` : `.opacity(0.45).border_color(accent)` quand `disposition.dragging == panel` | — |
| D5 | Carte flottante 230 px : titre + destination + « Relâche pour placer » | OK | `ModuleEnMain.tsx:12-20` ; `desktop.rs` `render_workspace` peint la carte (titre ⠿, `zone_label` ou `layout.moveToEdge`, `layout.dropPanelHere`), clampée à la fenêtre ; `check-gpui-layout.py layout-stack` mesure `drag-card` à 230 px | — |
| D6 | Aperçu à la taille/position finale du module | OK | `PanneauLateral.tsx:144-148` ; `layout.rs` `placement_position`/`placement_rect` (part de zone, gouttière 12, plancher 180/300) peints dans `drop-preview` ; test pur `a_dropped_module_preview_is_the_size_of_its_final_slot` ; `layout-stack` mesure une largeur de module et une hauteur de part, pas la zone | — |
| D7 | Miroir complet de la disposition avec la place réservée | **Absent** | `CiblesModules` / `.sion-apercu-implantation` (`PanneauLateral.tsx:106-197`, `index.css:603-605`) ; rien côté GPUI | Décider si le miroir complet est requis (coût) |
| D8 | Dépôt avant/après selon la moitié du voisin | OK | `apercuPlacementModule.ts:54-61` ; `desktop.rs:1032-1039` | — |
| D9 | Glisser la barre des espaces | OK | `RailServeurs.tsx:39-48` ; `desktop.rs` `render_navigation` + `target_at` (`key == "espaces"`) | — |
| D10 | Flèches clavier sur la poignée espaces | OK | `RailServeurs.tsx:40-47` ; `desktop.rs` `move-spaces` : `track_focus` + `tab_stop` + `on_key_down` (quatre flèches → `navigation_position`) | — |
| D11 | Libellé/aria de la poignée espaces | OK (tooltip) | `RailServeurs.tsx:32,39` ; tooltip `layout.moveSpaces` sur la poignée `⠿` | — |

### E. Redimensionnement et géométrie

| # | Comportement Tauri | État GPUI | Preuve | À faire |
|---|---|---|---|---|
| E1 | Poignée de bord, glisser au pointeur | OK | `ResizeHandle.tsx:72-97` ; `desktop.rs:135-247` | — |
| E2 | Bornes 300–520 px (colonnes), 100–520 px (haut/bas) | OK | `useLayoutStore.ts:38-44` ; `layout.rs:182-193` ; `check-gpui-layout` OK | — |
| E3 | Double-clic = taille par défaut | OK | `ResizeHandle.tsx:136` ; `desktop.rs:177-193` | — |
| E4 | Clavier : flèches 8 px, Origine/Fin | OK | `ResizeHandle.tsx:99-118` ; `desktop.rs` `resize_handle` : `on_key_down` pas de 8 px, `home`/`end` aux bornes (300/520, 100/520, 72/400 sidebar, 8/85 % partage) ; partage en % (8 px convertis par la hauteur de fenêtre) | — |
| E5 | `role="separator"` + `aria-valuemin/max/now` + focus visible | Partiel (assumé) | GPUI n'a pas d'ARIA : la poignée est `track_focus` + `tab_stop` + anneau de focus visible + tooltip qui nomme l'action ; `role`/`aria-value*` n'ont pas d'équivalent dans GPUI 0.2.2 | — |
| E6 | Hystérésis menu 160/190 px, rail 72 px | OK | `useLayoutStore.ts:175-197` ; `layout.rs:161-175` + test | — |
| E7 | Hauteurs plafonnées à 45 % (35 % si haut et bas occupés) | OK | `docs/interface-bulles.md:43-46` ; `panels.rs:90-95,241-248` | — |
| E8 | Deux colonnes opposées réservent ≥280 px au fil | Partiel (approché) | `docs/interface-bulles.md:51-53` ; `desktop.rs:111-123` calcul approché | Mesurer à 1100 et 1440 |
| E9 | Sous 1100 px, panneaux en superposition | OK | `src/index.css:620-624` ; `desktop.rs:284-299` | — |
| E10 | Colonne latérale défilante si l'empilement dépasse la zone | OK | Tauri `src/index.css:589` ; `panels.rs` `render_zone` : `overflow_y_scroll()` + `with_scrollbar` sur `zone-cards-{zone}` ; `check-gpui-layout.py layout-stack` : 5 cartes à 1440×900, 5e carte entièrement amenée dans `zone-right` par la molette, `scroll-thumb-zone-cards-right` présent ; captures `layout-stack-top.png` / `layout-stack-scrolled.png` | — |
| E11 | Rangée haut/bas : défilement horizontal + barre fine | OK | `src/index.css:590` ; `render_zone` pose `with_scrollbar(..., Horizontal, ...)` sur les zones haut/bas (même barre fine que la colonne) | — |
| E12 | Pile latérale : lignes ≥180 px | OK | `grid-auto-rows: minmax(180px,1fr)` ; `panels.rs` garde `min_h(px(180.))` et la colonne défile au lieu de comprimer ; `layout-stack` mesure les cinq cartes à 180 px | — |

### F. Repli du menu (sidebar)

| # | Comportement Tauri | État GPUI | Preuve | À faire |
|---|---|---|---|---|
| F1 | Trois modes déployé / rail / masqué + cycle Ctrl+B | OK | `useLayoutStore.ts:21-30,189-193` ; `layout.rs:154-160` ; `mod.rs:5157` ; `check-gpui-layout` OK | — |
| F2 | Poignée de révélation 8 px, 6→20 px au survol | OK | `Sidebar.tsx:27-66` ; `desktop.rs:387-420` | — |
| F3 | Chevron orienté selon le côté, rayon du bord intérieur | OK | `Sidebar.tsx:48-62` ; `desktop.rs` `render_channels` (mode masqué) : `‹` + `rounded_l` à droite, `›` + `rounded_r` à gauche, poignée recolleé au bord de la fenêtre | — |
| F4 | Mode compact sous 1100 px sans changer le mode enregistré | OK | `useFenetreEtroite.ts:11` ; `layout::NARROW_WIDTH = 1100.` utilisé par `render_channels`, `render_workspace` et l'estimation de largeur de `render_zone` ; à 900 px le menu est en rail et le mode enregistré inchangé (`check-gpui-layout.py workspace` + `layout-many`) | — |
| F5 | Largeur 200–400 px, rail 72 px | OK | `useLayoutStore.ts:6-19` ; `layout.rs:114` | — |
| F6 | Menu à droite : poignée sur le bord intérieur, sens de tirage inversé | OK | `Sidebar.tsx:119-147` ; `desktop.rs:423-440` | — |

### G. Barre des espaces (navigation)

| # | Comportement Tauri | État GPUI | Preuve | À faire |
|---|---|---|---|---|
| G1 | Quatre bords, glisser | OK | `RailServeurs.tsx:18-48` ; `render_navigation` + `target_at` | — |
| G2 | Flèches clavier sur la poignée | OK | `RailServeurs.tsx:40-47` ; voir D10 (`move-spaces`, quatre flèches, focus conservé) | — |
| G3 | Menu des bords | OK (GPUI) | `desktop.rs:81-133` (`espaces`, sans Avant/Après) ; Tauri n'a pas de menu | — |

### H. Fonds de panneaux

| # | Comportement Tauri | État GPUI | Preuve | À faire |
|---|---|---|---|---|
| H1 | Sept portées : chat, salons, cinq modules | OK | `SettingsPanel.tsx:563-570` ; `appearance.rs:270-278` | — |
| H2 | Image/GIF/vidéo, opacité, voile/flou, ancre 3×3, retrait | OK (lecture) | `PanelBackground.tsx` ; `appearance.rs:282-431` | Vérifier visuellement sur le vrai thème |
| H3 | Fonds accessibles depuis la page Disposition | OK | Tauri : Apparence ; GPUI : bouton « Fond des panneaux (Apparence) » → `UiAction::Page(Page::Appearance)` ; `check-gpui-disposition.py` vérifie que `settings-background-card` apparaît après le clic | — |

### I. Partage d'écran

| # | Comportement Tauri | État GPUI | Preuve | À faire |
|---|---|---|---|---|
| I1 | Hauteur en ligne 8–85 %, poignée + double-clic reset | OK | `ScreenShareView.tsx:1829-1836` ; `layout.rs:125` ; `desktop.rs` `share` | — |
| I2 | Carte flottante déplaçable/redimensionnable, minimum 260×160 | OK (vérifié) | `useLayoutStore.ts:65-72` ; `layout.rs:200-216` ; `check-gpui-layout share-floating` OK | — |
| I3 | Page : mode en ligne/flottant + hauteur ±5 % | OK | `layout_settings.rs` : mode + hauteur ±5 % instrumentés ; le reset global ramène la hauteur à 50 % et la poignée garde le clavier (E4) | — |

### J. Réinitialisation, favoris, états

| # | Comportement Tauri | État GPUI | Preuve | À faire |
|---|---|---|---|---|
| J1 | Reset par poignée (double-clic) | OK | `ResizeHandle.tsx:136` ; `desktop.rs:177-193` | — |
| J2 | Reset global | Hors référence | GPUI `reset-layout` `mod.rs:3089-3094` ; aucun équivalent Tauri | Documenter |
| J3 | Favoris soundboard/memes | OK (non-écart) | Tauri les a retirés (`useSettingsStore.ts:50-58`, `docs/interface-bulles.md:57`) ; GPUI les garde (`boards.rs:59-62,649-652`) | — |
| J4 | Largeur du menu affichée | OK (ajout GPUI) | La page affiche « Largeur du menu · N px » avec ±20 et retour à 260 px ; Tauri ne l'affiche pas (drag seul) | — |
| J5 | Contrôles de la page instrumentés pour le harnais | OK | Chaque bouton de `layout_settings.rs` porte son `record_bounds` (`sidebar-mode-*`, `sidebar-side-*`, `navigation-*`, `size-*-minus/plus/reset`, `sidebar-width-*`, `layout-reset`, `layout-backgrounds`, `module-*-earlier/later/toggle`, `share-*`, `font-*`) ; `check-gpui-disposition.py` les clique et vérifie `preferences.json` | — |

---

## Écarts majeurs, par priorité

### P0 — accès cassé

**P0.1 Cinq modules empilés débordent sans défilement.**
La zone latérale GPUI ne défile pas : `panels.rs:125-134` construit une colonne
`flex_col().min_h_0()` sans `overflow_y_scroll`, et le commentaire assume
« pas de défilement ici ». Avec les cinq modules à droite, les cartes mesurent
178 px et la cinquième (Membres) va de y=781 à y=959, alors que la zone
s'arrête à 812 et la fenêtre à 900. Elle est coupée, sans barre. Tauri déclare
`overflow-y:auto` + `scrollbar-width:thin` sur `.sion-zone-panneaux`
(`src/index.css:589`) et garde donc les cinq accessibles. Capture :
`~/.hermes/cache/scratch/probe-disposition/cinq-a-droite.png` (le harnais existant ne teste
qu'un ou deux modules par colonne).

### P1 — le « menu Disposition » et l'aperçu

**P1.1 Titre de la page faux.** `Page::Layout` n'est pas dans la table des
titres de `open_page` ; le `_ =>` renvoie `camera.effects.adjustments`
(« Réglages » / « Adjustments »). La carte interne, elle, affiche bien
« Disposition ». Preuve : `dialogs.rs:613-621` et capture
`disposition-haut.png`.

**P1.2 Menu de position plat.** Six entrées sans groupe « Ordre », sans
séparateur, sans coche de la zone courante (`desktop.rs:81-133`), là où Tauri
utilise un `<select>` avec `optgroup label="Ordre"` et affiche la valeur
courante (`PanneauLateral.tsx:61-77`). Preuve : `menu-panneau.png`.

**P1.3 Affordance du bouton de position.** Bouton `ghost` 90×24, sans fond ni
chevron : à l'écran il se lit comme le texte « À droite » (`desktop.rs:101-133`,
`sion-gpui/artifacts/panels/parity-boards-stack.png`). Tauri garde un fond `surface-container-low` et un
chevron natif (`src/index.css:600`, capture 183330).

**P1.4 Aperçu de glisser partiel.** Pas d'atténuation de la source, pas de nom
de destination ni de « Relâche pour placer », pas de rectangle à la taille
finale, pas de miroir. Mesuré dans `drag-en-cours.png` : rectangle de zone
1138×394 pour un module de 358 px de large ; Tauri peint le rectangle exact
(`PanneauLateral.tsx:144-148`) et une carte de 230 px avec trois lignes
(`ModuleEnMain.tsx:12-20`).

**P1.5 Clavier et accessibilité absents.** Poignées de redimensionnement sans
flèches/Origine/Fin ni `role=separator` (`ResizeHandle.tsx:99-138` non porté) ;
poignée espaces sans flèches (`RailServeurs.tsx:40-47`) ; panneau sans Échap ni
restitution de focus (`PanneauLateral.tsx:40-52`). C'est un écart de
comportement, pas seulement d'accessibilité : le redimensionnement clavier est
une fonction Tauri documentée (`docs/interface-bulles.md:48-49`).

**P1.6 Seuil étroit 850 px au lieu de 1100 px.** À 900 px, GPUI garde un menu
de 260 px + poignée et laisse ~290 px au fil (`layout-narrow.png`), alors que
Tauri replie le menu en rail et superpose les panneaux. `desktop.rs:416-417` contre
`useFenetreEtroite.ts:11`.

### P2 — finition

**P2.1 Poignée masquée non orientée.** Toujours `"›"` et rayon uniforme
(`desktop.rs:417`) ; Tauri inverse le chevron et le rayon quand le menu est à
droite (`Sidebar.tsx:48-62`).

**P2.2 Page incomplète comme hub de disposition.** Elle ne liste pas les
modules, ne permet ni zone ni ordre ni visibilité, n'affiche pas la largeur du
menu, n'a aucun lien vers les fonds (ils restent dans Apparence), pas de reset
par zone. Seuls modes, côté du menu,
navigation, quatre tailles, reset global, raccourcis, partage et police sont
présents (`layout_settings.rs:5-262`). Les tailles sont étiquetées
« Gauche/Droite/Haut/Bas » sans dire qu'il s'agit des **panneaux** et non de la
navigation.

**P2.3 Contrôles non couverts par le harnais.** Un seul `record_bounds` sur la
page (`layout_settings.rs:163`) ; aucun scénario ne clique
`sidebar-mode`, `sidebar-side`, `navigation`, `size-*`, `reset-layout`,
`share-dock` ni `share-height`. Le contrôle `parity-shortcuts` atteint la page
mais ne teste que le maintien. Les boutons peuvent donc régresser sans qu'aucun
contrôle ne le voie.

**P2.4 Champ de raccourci maintien sans libellé.** La carte Raccourcis affiche
l'interrupteur « Maintenir pour parler » puis un champ « CTRL-ALT-SPACE » sans
légende (`layout_settings.rs:154-169` ; capture
`controls-shortcuts-recorded.png`). Les lignes Tauri équivalentes sont
étiquetées.

**P2.5 État actif discret.** Les segments utilisent le gris `secondary_active`
d'un bouton ghost sélectionné (gpui-component `button.rs:922-935`) ; les
contrôles segmentés Tauri (mode de notification, par exemple) marquent l'actif
avec `--color-primary`. La capture
montre « Déployé » à peine distinct des deux autres.

**P2.6 Vocabulaire incohérent.** « En haut » dans le menu de panneau,
« Haut » dans la page, « À droite » dans les deux : `desktop.rs:99` contre
`layout_settings.rs:55`. Aligner sur les clés `layout.*` de Tauri.

---

## Non-écarts vérifiés (ne pas les traiter comme des manques de parité)

- **Presets Chat / Voix / Streaming** : supprimés de Tauri par `0732615` ;
  `docs/interface-bulles.md:101` le dit ; les clés `layout.presets*` et
  `layout.preset*` de `public/locales/*/translation.json` ne sont plus
  référencées. Le menu a existé en 2.0.0-beta.1 mais plus en 2.0.2 : sa
  présence dans les notes de version ne fait pas une référence.
- **Favoris** : `soundboardFavorites` est supprimé à la migration
  (`useSettingsStore.ts:50-58`) ; les favoris sound/meme de GPUI sont un ajout,
  pas une régression.
- **Côté du menu** : l'état `sidebarSide` existe dans le store Tauri mais aucun
  composant ne l'écrit ; les boutons « Menu à gauche/droite » de GPUI sont donc
  une fonction en plus.
- **Reset global** : Tauri n'a que le double-clic par poignée et
  `resetSidebar` ; le bouton GPUI est un ajout. Sa portée actuelle (garde les
  fonds, vide `panel_positions`, ne ferme pas les modules) doit être écrite
  dans l'interface.
- **Suppression/ajout de modules depuis la page** : Tauri ouvre et ferme les
  modules depuis l'en-tête du salon (`ChatHeader.tsx:112-116,300-350`) ; GPUI
  fait de même (`chat.rs:152-175`, `UiAction::Panel`). L'absence de cette
  fonction dans la page n'est pas un écart de parité, seulement une occasion
  manquée d'en faire un hub.

---

## Plan de lots ordonné

### Lot D1 — Débloquer la disposition (P0, ~1 passe)

1. **Défilement de la colonne de modules** : dans `render_zone`
   (`panels.rs`), rendre le conteneur de cartes défilant verticalement quand
   `!horizontal`, avec une barre fine, et laisser chaque module défiler
   l'intérieur. Le propriétaire de la barre est la zone, pas la liste interne
   (`Scrollbar::new`/`scrollbar_over` sur la zone). Critère : cinq modules à
   droite à 1440×900 → les cinq en-têtes et la cinquième carte sont
   atteignables, la barre apparaît, aucune carte ne peint sous la barre de
   statut.
2. **Titre de la page Disposition** : `Page::Layout =>
   t("profile.section.disposition")` dans `open_page` (`dialogs.rs`), et
   supprimer le repli `camera.effects.adjustments` pour cette page. Critère :
   FR « Disposition », EN « Layout », capture à l'appui.
3. **Seuil étroit** : remplacer `< 850` par `< 1100` dans `render_channels` et
   dans l'estimation de largeur de `render_zone` (`desktop.rs`), sans toucher
   au mode enregistré. Critère : à 900 px, menu en rail ; à 1100 px, menu
   déployé ; `layout-narrow.png` régénéré et comparé à Tauri 183330.
4. **Poignée masquée** : `"‹"` et rayon `rounded_l/rounded_r` quand
   `sidebar_side == "right"` (`desktop.rs`). Critère : capture des deux côtés.

Vérification : étendre `check-gpui-layout.py` avec une étape « cinq modules
dans la même colonne » qui assert le rectangle de la cinquième carte **dans**
`zone-right` (ou l'existence d'une barre) ; il ne suffit pas de constater que
les préférences sont écrites.

### Lot D2 — Le menu de position et les en-têtes (P1, ~1 passe)

1. **Menu** : groupe « Ordre » + séparateur + coche de la zone courante,
   chevron et fond `surface-container-low` sur le bouton, libellé « Haut »
   partout (`desktop.rs`, `panels.rs`). Critère : capture du menu ouvert
   montrant le groupe et la coche ; mesure du bouton (hauteur 24, largeur 90,
   chevron visible).
2. **Tooltips/aria** : glisser un module, redimensionner, fermer, déplacer la
   barre des espaces. Clés dans les deux catalogues `sion-gpui/assets/locales`
   (réutiliser `layout.dragPanel`, `layout.resizePanel`, `chat.close`,
   `layout.moveSpaces`). Critère : captures avec le pointeur garé et clés
   FR/EN contrôlées par `check-gpui-translations.py`.
3. **Champ maintien** : libellé « Raccourci pour parler » au-dessus du champ,
   et état actif en accent sur les segments de la page. Critère : capture
   FR/EN.

### Lot D3 — Aperçu et clavier (P1, ~2 passes)

1. **Aperçu de glisser** : atténuer la source (`opacity .45` + contour),
   remplacer la pastille par une carte 230 px (titre, destination, « Relâche
   pour placer »), peindre le **rectangle final** du panneau (largeur/hauteur
   calculées, pas la zone entière), clamper la carte à la fenêtre. Le miroir
   complet peut être un second temps si le coût est accepté ; sinon, dire
   explicitement que le rectangle final remplace le miroir.
   Critère : capture pendant le glisser avec les trois informations et un
   rectangle de 358×280 pour un module de 358 px, pas 1138×394.
2. **Clavier** : `ResizeHandle` GPUI avec flèches 8 px, Origine/Fin,
   double-clic reset, `role=separator` et valeurs aria ; flèches sur la
   poignée espaces ; Échap ferme le panneau focalisé et rend le focus à
   l'ouvreur. Critère : scénario qui redimensionne au clavier et vérifie la
   préférence, plus un Échap avec focus rendu.

### Lot D4 — Page Disposition complète (P2, ~1 passe)

1. **Section « Modules »** : cinq lignes avec visibilité, zone et ordre,
   alimentées par `preferences.panels`/`panel_positions` ; boutons Monter /
   Descendre (réutiliser `MovePanel`), et lien vers les fonds (Apparence).
2. **Largeur du menu** : valeur + reset, et séparer visuellement « tailles des
   panneaux » de « navigation des espaces » ; reset par zone en plus du reset
   global. Documenter la portée du reset global (fonds conservés, positions
   vidées, modules non fermés).
3. **Instrumentation** : `record_bounds` sur chaque contrôle de la page, puis
   un scénario `parity-disposition` (FR/EN) qui clique modes, côté, navigation,
   chaque taille ±, reset, partage, et vérifie `preferences.json` + une
   capture. Sans cela, la page reste non vérifiée.

### Lot D5 — Validation réelle (P3)

Comparer à 1440×900, 1100×900, 900×650 et 700×650 sur le vrai thème, avec les
cinq modules empilés, puis rejouer la capture Tauri 183330. Les essais Xvfb +
Lavapipe ne valident ni le GPU réel, ni Wayland, ni le compte réel : le dire
dans le compte rendu.

---

## Captures examinées

GPUI (dépôt) :

- `sion-gpui/artifacts/layout/workspace.png` — rendu de référence du
  scénario `workspace` après relance du contrôle (panneau droit, menu).
- `sion-gpui/artifacts/layout/layout-full.png` — panneau droit de 358 px,
  en-tête avec le menu « À droite » en texte nu et la croix.
- `sion-gpui/artifacts/layout/layout-many.png` — quatre zones occupées,
  en-têtes et compteurs.
- `sion-gpui/artifacts/layout/layout-narrow.png` — 900×650, menu déployé
  ~290 px (écart F4).
- `sion-gpui/artifacts/layout/layout-hidden.png` — poignée de révélation,
  rail bas avec avatar/engrenage.
- `sion-gpui/artifacts/layout/layout-drag-preview.png` — ancienne capture de
  glisser, sans aperçu visible (le glisser synthétique n'était pas encore
  arrivé à peindre).
- `sion-gpui/artifacts/panels/parity-boards-stack.png` et `-en.png` — en-têtes
  à 300 px, menu de position en texte nu.
- `sion-gpui/artifacts/controls/parity-shortcuts.png` — parcours Compte →
  Disposition du contrôle officiel (page ouverte par la carte Compte).
- `sion-gpui/artifacts/controls/controls-shortcuts-recorded.png` — page
  Disposition défilée : carte Disposition, tailles, reset, carte Raccourcis,
  champ CTRL-ALT-SPACE sans libellé.

GPUI (sondes créées pour l'audit, hors dépôt) :

- `~/.hermes/cache/scratch/probe-disposition/disposition-haut.png` — page
  titrée « Réglages », carte Disposition, modes, navigation, tailles.
- `…/disposition-bas.png` — bas de la carte Disposition et début des
  Raccourcis.
- `…/drag-en-cours.png` — glisser actif : pastille « Soundboard » + rectangle
  de zone 1138×394, pas d'atténuation ni de destination.
- `…/drag-relache.png` — dépôt dans la zone haute.
- `…/menu-panneau.png` — menu de position ouvert, six entrées plates.
- `…/cinq-a-droite.png` — cinq modules empilés à droite, dernier panneau
  coupé, aucune barre.

Tauri :

- `docs/interface-bulles-apercu.png` — aperçu WebKitGTK **antérieur** à la
  2.0.2 (étoiles et « Favoris » encore visibles, pas de menu de position) :
  utilisé pour la forme des bulles, pas comme référence du menu.
- `/home/flamme/Téléchargements/diffsiontaurivssiongpui/Capture d'écran_20261107_183330.png`
  — moitié droite (Tauri) : en-tête Soundboard, titre + « 225 sons », contrôle
  « À droite » avec petit chevron, croix ; panneaux empilés à droite.

## Angles morts

- Aucune capture Tauri d'une page « Disposition » n'existe, puisqu'il n'y en a
  pas : la comparaison visuelle de la page est impossible par construction.
- Les scénarios `check-gpui-layout.py` ne prouvent pas l'aperçu de glisser
  (ils vérifient seulement qu'Échap ne modifie pas les préférences) ni
  l'empilement de cinq modules.
- Les contrôles de la page Disposition ne sont pas cliqués par le harnais.
- Le rendu sous Xvfb/Lavapipe ne prouve ni le GPU réel, ni Wayland, ni le
  thème de l'utilisateur.

---

## Livré le 15 novembre 2026

### Ce qui a changé

- **P0.1 — colonne de modules défilante.** `panels.rs` `render_zone` : le
  conteneur de cartes d'une colonne prend `overflow_y_scroll()` et
  `with_scrollbar("zone-cards-{zone}")` ; les rangées haut/bas reçoivent la même
  barre en horizontal. Les cartes gardent `min_h(180)` (colonne) /
  `min_w(300)` (rangée) et chaque module garde son propre défilement interne :
  la zone porte la barre, jamais les listes virtualisées.
- **Titre.** `dialogs.rs` : `page_title(&Page)` remplace le `match` local et
  donne `Page::Layout => profile.section.disposition` (« Disposition » /
  « Layout ») au lieu du repli `camera.effects.adjustments`.
- **Menu de position.** `desktop.rs` `layout_menu` : fond `p.card`, rayon 6,
  bordure, chevron (`Button::dropdown_caret`), coche sur la zone courante,
  séparateur + groupe « Ordre » (`layout.panelOrder`) pour Avant/Après, libellé
  « Haut » partagé avec la page (`zone_label`).
- **Aperçu de glisser.** `desktop.rs` : la source est atténuée
  (`opacity .45` + contour d'accent) ; une carte de 230 px suit le pointeur
  (titre ⠿, destination, « Relâche pour placer »), clampée à la fenêtre ; le
  rectangle peint est la **place finale du module**, calculée par
  `layout::placement_position` + `layout::placement_rect` (largeur du module,
  part de zone, gouttière 12, plancher 180/300). Les deux surfaces sont
  instrumentées (`drop-preview`, `drag-card`) et purgées chaque frame.
- **Clavier et focus.** Poignées de redimensionnement : `track_focus`,
  `tab_stop`, anneau de focus, flèches de 8 px vers l'extérieur, `Origine`/`Fin`
  aux bornes, tooltip ; poignée de la barre des espaces : quatre flèches ;
  chaque module : Échap ferme la carte focalisée, la croix prend le focus à
  l'ouverture et le rend à l'ouvreur (`DispositionState`).
- **Seuil étroit.** `layout::NARROW_WIDTH = 1100.` remplace les `850.` de
  `render_channels`, `render_workspace` et de l'estimation de largeur de
  `render_zone` ; le mode enregistré n'est pas modifié.
- **Poignée masquée.** Chevron et rayon inversés selon `sidebar_side`, poignée
  recollée au bord de la fenêtre, tooltip `layout.showSidebar`.
- **Page Disposition.** Sections « Modules » (zone, ordre par `MovePanel`,
  afficher/masquer par `UiAction::Panel`), « Taille des panneaux » (tailles des
  panneaux explicitement distinguées de la navigation, retour à la taille par
  défaut par zone, largeur du menu ±20 et retour à 260), lien vers les fonds
  (Apparence), portée du reset global écrite, libellé du raccourci de maintien,
  segments actifs en accent. Chaque contrôle porte son `record_bounds`.

### Preuves

- Tests purs : `layout::tests::a_dropped_module_preview_is_the_size_of_its_final_slot`,
  `layout::tests::the_preview_slot_index_follows_the_drop_target`,
  `layout_settings::disposition_tests::{the_layout_page_has_its_own_title_in_both_languages,
  a_zone_reset_returns_the_tauri_default_size, the_preview_slot_is_the_module_not_the_zone}`.
- `build-scripts/check-gpui-disposition.py` (FR + EN) : clique chaque contrôle
  instrumenté de la page et vérifie `preferences.json` (mode et côté du menu,
  navigation, tailles ± et reset, largeur du menu, ouverture/ordre des modules,
  partage, portée du reset global, lien vers les fonds).
- `build-scripts/check-gpui-layout.py layout-stack` : cinq modules empilés à
  1440×900, la cinquième carte est entièrement atteinte par la molette, la
  barre `scroll-thumb-zone-cards-right` existe, l'aperçu de glisser fait la
  largeur du module et une part de zone, la carte de glisser 230 px reste dans
  la fenêtre, Échap ne déplace rien.
- Captures regardées : `sion-gpui/artifacts/disposition/disposition-{haut,bas,fonds}.png`
  (FR et EN), `sion-gpui/artifacts/layout/layout-stack-{top,scrolled,drag}.png`.

### Déplacé dans Paramètres

L'ancienne page « Disposition » n'existe plus. Ses contrôles sont répartis dans
les surfaces de réglages existantes, sans doublon avec les gestes de glisser :

- **Paramètres → Général** : section « Disposition » — mode du menu des salons
  (déployé / rail / masqué), côté du menu, navigation des espaces (haut, bas,
  gauche, droite), modules (zone, ordre, afficher/masquer), tailles des
  panneaux et largeur du menu avec pas de ±20 px et retour à la valeur par
  défaut, et « Réinitialiser la disposition » (portée écrite à côté du bouton).
- **Paramètres → Raccourcis** : les deux raccourcis Tauri (micro, sourdine)
  restent enregistrables ; les extensions du port — maintien pour parler
  (`push-to-talk`) et raccourcis globaux en arrière-plan — rejoignent cet
  onglet au lieu de l'ancienne page.
- **Paramètres → Canal → Partage d'écran** : mode d'affichage du partage
  (dans la conversation / carte flottante) et hauteur maximale de la vue de
  partage (±5 %, poignée de redimensionnement conservée), à côté des réglages
  de qualité, codec, son et curseurs.

Les gestes directs restent la référence Tauri : poignée du menu, glisser d'un
module, poignée du partage. Les contrôles de Paramètres sont leur doublure
clavier/souris, chacun instrumenté par `record_bounds` et vérifié par
`check-gpui-disposition.py` (FR/EN) et `check-gpui-share-settings.py`.

### Ce qui reste, dit franchement

- **D7 (miroir complet de la disposition)** n'est pas porté : l'aperçu peint le
  rectangle final du module, pas une copie de toute la disposition avec la
  place réservée. Coût élevé (reconstruire les cinq modules en miroir, suivre
  les offsets de défilement) pour un gain visuel faible ; le critère retenu par
  l'audit (« rectangle final ») est satisfait.
- **ARIA** : GPUI 0.2.2 n'expose ni `role` ni `aria-value*` ; l'équivalent
  livré est focus clavier visible + tooltips nommés (E5).
- Les essais Xvfb + Lavapipe ne valident ni le GPU réel, ni Wayland, ni le
  thème de l'utilisateur (D5).
