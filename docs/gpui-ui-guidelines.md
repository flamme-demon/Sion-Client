# Sion GPUI — Guide des composants UI

Référence à lire avant d'écrire ou modifier n'importe quel écran GPUI.
Toutes les décisions visuelles s'alignent sur le client Tauri existant ;
quand une règle manque ici, regarder `src/components/sidebar/GestionEspaces.css`
et `ParcourirSalonsEspace.css` comme référence de vérité.

---

## 1. Palette (`Palette` — `src/ui/theme.rs`)

| Token Rust        | Token CSS Tauri                   | Usage                                   |
|-------------------|-----------------------------------|-----------------------------------------|
| `p.background`    | `--color-surface`                 | Fond de fenêtre, fond d'app             |
| `p.lowest`        | `--color-surface-container-lowest`| Fond des panneaux latéraux              |
| `p.surface`       | `--color-surface-container-low`   | Fond léger (barres, sidebars)           |
| `p.card`          | `--color-surface-container`       | Fond des modales (`bg(p.card)`)         |
| `p.high`          | `--color-surface-container-high`  | Fond des boutons, lignes, chips         |
| `p.highest`       | `--color-surface-container-highest`| Hover de boutons secondaires           |
| `p.border`        | `--color-border`                  | Bordures fines, séparateurs             |
| `p.outline`       | `--color-outline`                 | Icônes muted, placeholder              |
| `p.outline_variant`| `--color-outline-variant`        | Bordures de cases à cocher non-cochées  |
| `p.text`          | `--color-on-surface`              | Texte principal                         |
| `p.muted`         | `--color-on-surface-variant`      | Texte secondaire, labels, sous-titres   |
| `p.accent`        | `--color-primary`                 | Accent (boutons primaires, checks…)     |
| `p.on_accent`     | `--color-on-primary`              | Texte/icône sur fond accent             |
| `p.accent_container`| `--color-primary-container`     | Fond léger d'une sélection active       |
| `p.on_accent_container`| `--color-on-primary-container`| Texte sur accent_container            |
| `p.secondary_container`| `--color-secondary-container` | Fond chip/tag sélectionné              |
| `p.error`         | `--color-error`                   | Messages d'erreur, actions destructives |
| `p.on_error`      | `--color-on-error`                | Texte sur fond error                    |

**Règle** : ne jamais coder de couleur hex/rgba en dur dans le rendu.
Toujours passer par `p.*`. Les couleurs custom vont dans `assets/themes.json`.

---

## 2. Typographie

| Rôle                     | `text_size` | `font_weight`     | `text_color` |
|--------------------------|-------------|-------------------|--------------|
| Titre modal              | `px(15.)`   | `SEMIBOLD`        | `p.text`     |
| Titre de section/carte   | `px(14.)`   | normal            | `p.text`     |
| Sous-titre               | `px(13.)`   | `MEDIUM` (500)    | `p.text`     |
| Texte courant            | `px(13.)`   | normal            | `p.text`     |
| Label de champ           | `px(11.)`   | normal            | `p.muted`    |
| Texte secondaire / aide  | `px(12.)`   | normal            | `p.muted`    |
| Badge / chip / timestamp | `px(11.)`   | normal            | `p.muted`    |
| Légende / hint           | `px(10.)`   | normal            | `p.outline`  |

`line_height(relative(1.6))` sur les paragraphes d'aide.

---

## 3. Bordures et rayons

| Élément                          | `rounded`     |
|----------------------------------|---------------|
| Modale                           | `px(16.)`     |
| Carte / panneau                  | `px(14.)`     |
| Bouton, champ de saisie, ligne   | `px(12.)`     |
| Bouton small / chip              | `px(10.)`     |
| Case à cocher                    | `px(6.)`      |
| Avatar rond (DM, utilisateur)    | `rounded_full`|
| Avatar carré (salon, espace)     | `px(10.)`     |
| Badge/puce inline                | `px(8.)`      |
| Bouton fermer (×) de modal       | `px(10.)`     |

---

## 4. Espacement

| Usage                              | Valeur     |
|------------------------------------|------------|
| Padding horizontal des modales     | `px(20.)`  |
| Padding vertical haut de modal     | `px(14.)`  |
| Gap entre lignes de liste          | `px(6.)`   |
| Gap interne d'une ligne (icône+texte)| `px(12.)` |
| Padding interne d'une ligne        | `px(12.)` horiz + `px(12.)` vert |
| Padding du footer d'une modal      | `px(16.)` horiz + `px(10.)` vert |
| Gap entre boutons du footer        | `px(10.)`  |
| Padding horizontal liste défilante | `px(6.)`   |

---

## 5. Composants réutilisables

### `control(id, action, cx)` → fond `p.high` au survol, rayon `px(10.)`
Usage : icônes cliquables, contrôles sans label visible.

### `icon_control(id, icon, action, cx)` → idem + padding `px(8.)`
Usage : icônes seules (fermer, actualiser, corbeille…).

### `filled_button(id, label, action, cx)` → fond `p.accent`, texte `p.on_accent`
Usage : toute action primaire locale (pas dans un footer de modal).

### `button(id, label, action, cx)` → retourne un `Button` gpui_component
- `.primary()` = fond `p.accent` — pour l'action principale du footer
- `.ghost()` = transparent, texte `p.muted` — pour « Terminer », « Annuler »
- `.small()` est appliqué automatiquement

---

## 6. Modales (dialogs)

```
Largeur  : px(640.)   — min(640px, 100%) côté Tauri
Hauteur  : px(730.)   — min(730px, calc(100dvh - 40px)) côté Tauri
Fond     : p.card     — --color-surface-container
Bordure  : border_1(), border_color(p.border)
Rayon    : px(16.)
```

### Structure standard d'une modal

```
div (scrim : inset_0, bg rgba(0,0,0,0.67), flex, center)
└─ div (modal : w 640, h 730, flex_col, overflow_hidden)
   ├─ header (flex, items_center, gap 12, px 16, py 14, border_b)
   │   ├─ icône espace (36 px, rounded 10, bg accent_container/15)
   │   ├─ div flex_col (titre 15 SEMIBOLD + sous-titre 11 muted)
   │   └─ bouton fermer (32 px, rounded 10, hover: bg high + accent)
   └─ div (flex_1, min_h_0 → contenu)
        ├─ p aide (px 20, pt 14, text 12, muted, line_height 1.6)
        ├─ section recherche (px 20, pt 12)
        ├─ liste défilante (flex_1, min_h_0, px 6, gap 6)
        └─ footer (flex, items_center, px 16, py 10, border_t)
             ├─ span count (flex_1, text 11, muted)
             ├─ button ghost « Terminer »
             └─ button primary « Action principale »
```

**Règle** : le titre + sous-titre espace se posent **dans la barre de la modal**
(dans `mod.rs`). Le contenu (`render_*`) ne redouble pas ces infos.

---

## 7. Lignes de liste (salon, membre, résultat de recherche)

```
div (flex, items_center, gap 12, px 12, py 12, rounded 12, bg p.high)
├─ case à cocher (optionnelle)
├─ avatar (36 px, rounded 10)
├─ div flex_col (nom 13 MEDIUM + sous-titre 11 muted, text_ellipsis)
└─ badge droit (11 px, muted, flex_shrink_0) — ex. « Déjà rejoint »
```

Hover uniquement si l'élément est cliquable : `.hover(|d| d.bg(p.high).cursor_pointer())`.

---

## 8. Case à cocher (`.sion-espaces-case` équivalent)

```rust
div()
    .flex_shrink_0()
    .size(px(20.))
    .rounded(px(6.))
    .border_1()
    .border_color(if checked { p.accent } else { p.outline_variant })
    .bg(if checked { p.accent } else { p.high })
    .when(disabled, |d| d.opacity(0.5))
    .flex().items_center().justify_center()
    .when(checked, |d| {
        d.child(Icon::new(IconName::Check).size(px(13.)).text_color(p.on_accent))
    })
```

Jamais `rounded_full` pour une case à cocher — c'est réservé aux radios et avatars.

---

## 9. Avatar de salon / espace

```rust
div()
    .flex_shrink_0()
    .size(px(36.))        // taille standard d'une ligne de liste
    .rounded(px(10.))
    .overflow_hidden()
    .flex().items_center().justify_center()
    .bg({ let mut c = p.accent_container; c.a = 0.15; c })
    .text_color(p.accent)
    // si image disponible : img(...).size_full().object_fit(Cover).rounded(px(10.))
    // sinon : Icon::new(IconName::Hash).size(px(20.))
```

Tailles selon le contexte :

| Contexte               | Taille | Rounded |
|------------------------|--------|---------|
| Ligne de liste         | 36 px  | 10 px   |
| Header de modal        | 36 px  | 10 px   |
| Colonne compacte       | 20–22 px | 6 px  |
| Avatar utilisateur (DM)| 32 px  | full    |

---

## 10. Bouton fermer (×) de modal

```rust
div()
    .id("space-dialog-close")
    .size(px(32.))
    .flex().items_center().justify_center()
    .rounded(px(10.))
    .text_color(p.muted)
    .hover(|d| d.bg(p.high).text_color(p.accent).cursor_pointer())
    .child(Icon::new(IconName::X).size(px(16.)))
    .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| { ... }))
```

---

## 11. Icônes disponibles (`IconName`)

| Variant       | Fichier source              | Taille par défaut |
|---------------|-----------------------------|-------------------|
| `Hash`        | `icons/Hash.svg`            | 16 px             |
| `Users`       | `icons/Users.svg`           | 16 px             |
| `Volume2`     | `icons/Speaker.svg`         | 14 px             |
| `Check`       | `sion/check.svg` (inline)   | 16 px             |
| `X`           | `icons/close.svg` (gpui_component) | 16 px    |
| `Plus`        | `icons/Plus.svg`            | 16 px             |
| `Search`      | `icons/search.svg`          | 16 px             |
| `Settings`    | `icons/Settings.svg`        | 16 px             |
| `Shield`      | `icons/Shield.svg`          | 16 px             |
| `Pin`         | `icons/Pin.svg`             | 16 px             |

Pour ajouter une icône :
1. Poser le SVG dans `assets/icons/` (stroke noir, viewBox 0 0 24 24) **ou** ajouter le chemin inline dans `assets.rs`.
2. Ajouter le variant dans `IconName` (`icons.rs`).
3. Ajouter le `match` arm dans `From<IconName> for Icon`.
4. Ajouter le `match` arm dans `pixels()` si la taille naturelle diffère de 16 px.

---

## 12. Checklist avant de soumettre un écran

- [ ] Toutes les couleurs viennent de `p.*` — aucune valeur hex/rgba en dur
- [ ] Les tailles de texte respectent la grille (10/11/12/13/14/15 px)
- [ ] Les rayons respectent la grille (6/8/10/12/14/16 px)
- [ ] Le gap interne d'une ligne est 12 px, le padding 12 px vert + 12 px horiz
- [ ] Les cases à cocher sont des carrés 20 px rayon 6 px (pas `rounded_full`)
- [ ] Les avatars de salon font 36 px rayon 10 px avec fond `accent_container/15`
- [ ] Les modales font 640 × 730 px, fond `p.card`, rayon 16 px
- [ ] Le titre + sous-titre espace sont dans la barre de la modal, pas dans le corps
- [ ] Le bouton fermer fait 32 px rayon 10 px, couleur `p.muted` → hover `p.accent`
- [ ] Le footer a : span count flex_1 + button ghost + button primary
- [ ] `cargo check` passe sans erreur
