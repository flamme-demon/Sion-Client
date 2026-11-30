//! Panneau d'effets de la caméra — parité `CameraEffectsPanel.tsx`.
//!
//! Une seule règle de tuiles pour la modale d'aperçu et pour la page
//! Paramètres → Caméra : même carte (échantillon pleine largeur de 38 px,
//! libellé réservé sur deux lignes), même sélection par bordure et teinte
//! opaque, mêmes actions. La page étroite choisit seulement moins de colonnes
//! (3 au lieu de 5) pour ne pas rogner les libellés.
//!
//! Les aperçus sont dessinés : dégradé Aurore, repère de visage pour Flou et
//! Aurore, logo Sion existant, et portraits distincts pour chaque filtre
//! (noir et blanc, cinéma, VHS, pixels) — aucun filtre ne réutilise la même
//! vignette.

use super::*;

const EFFECT_TABS: [(&str, &str); 4] = [
    ("background", "camera.effects.background"),
    ("filter", "camera.effects.filter"),
    ("adjustments", "camera.effects.adjustments"),
    ("accessory", "camera.effects.accessory"),
];

fn effect_label(prefix: &str, id: &str) -> String {
    t(&format!("camera.effects.{prefix}.{id}")).to_owned()
}

impl SionApp {
    /// Panneau complet de la modale. `None` quand il est fermé.
    pub(super) fn camera_effects_panel(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let tab = {
            let modal = self.camera_modal.as_ref()?;
            if !modal.effects_open {
                return None;
            }
            modal.effects_tab.min(3)
        };
        let p = self.palette;
        let settings = self.camera_effects.editing.clone();
        let background = settings["background"].as_str().unwrap_or("none").to_owned();
        let filter = settings["filter"].as_str().unwrap_or("none").to_owned();
        let accessory = settings["accessory"].as_str().unwrap_or("none").to_owned();
        let blur = settings["blur"].as_u64().unwrap_or(12).clamp(4, 24) as u8;

        let mut tabs = div()
            .flex()
            .w_full()
            .gap(px(3.))
            .p(px(4.))
            .rounded(px(14.))
            .bg(p.high);
        for (index, (id, label)) in EFFECT_TABS.iter().enumerate() {
            let selected = tab as usize == index;
            tabs = tabs.child(
                self.bare_control(
                    SharedString::from(format!("camera-effect-tab-{id}")),
                    UiAction::CameraEffectTab(index as u8),
                    cx,
                )
                .relative()
                .flex_1()
                .min_w_0()
                .h(px(38.))
                .px(px(4.))
                .flex()
                .items_center()
                .justify_center()
                .text_center()
                .rounded(px(10.))
                .text_size(px(12.))
                .line_height(relative(1.15))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if selected { p.accent } else { p.muted })
                .when(selected, |d| d.bg(p.high.blend(p.accent.opacity(0.12))))
                .hover(|style| style.text_color(p.text))
                .child(t(label))
                .child(self.record_bounds(&format!("camera-effect-tab-{id}"))),
            );
        }

        let mut content = div()
            .id("camera-effect-content")
            .w_full()
            .min_h(px(224.))
            .flex()
            .flex_col()
            .gap(px(8.));
        match tab {
            0 => {
                content = content.child(self.camera_effect_tiles(
                    "background",
                    "camera-effect-background",
                    5,
                    &background,
                    cx,
                ));
                if background == "blur" {
                    content = content.child(self.camera_blur_row("camera-blur", blur, cx));
                }
                content = content.child(self.camera_effect_import("camera-effects-import", cx));
                let name = settings["backgroundName"].as_str().unwrap_or("");
                if background == "image" && !name.is_empty() {
                    content = content.child(
                        div()
                            .id("camera-background-name")
                            .relative()
                            .w_full()
                            .min_w_0()
                            .text_size(px(11.))
                            .text_color(p.muted)
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(name.to_owned())
                            .child(self.record_bounds("camera-background-name")),
                    );
                }
            }
            1 => {
                content = content.child(self.camera_effect_tiles(
                    "filter",
                    "camera-effect-filter",
                    5,
                    &filter,
                    cx,
                ));
            }
            2 => {
                for (key, label) in [
                    ("light", t("camera.effects.light")),
                    ("autoFrame", t("camera.effects.autoFrame")),
                    ("outline", t("camera.effects.outline")),
                ] {
                    let enabled = settings[key].as_bool().unwrap_or(false);
                    content = content.child(self.camera_effect_toggle(
                        &format!("camera-effect-toggle-{key}"),
                        key,
                        label,
                        enabled,
                        cx,
                    ));
                }
            }
            _ => {
                content = content.child(self.camera_effect_tiles(
                    "accessory",
                    "camera-effect-accessory",
                    4,
                    &accessory,
                    cx,
                ));
            }
        }

        let mut bottom = div()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(12.))
            .min_h(px(28.));
        if !self.camera_effects_ready && self.camera_effects_status_error.is_none() {
            bottom = bottom.child(
                div()
                    .flex_1()
                    .relative()
                    .text_size(px(12.))
                    .text_color(p.accent)
                    .child(t("camera.effects.preparing"))
                    .child(self.record_bounds("camera-effects-preparing")),
            );
        }
        if let Some(error) = self.camera_effects_status_error.clone() {
            bottom = bottom.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(11.))
                    .text_color(p.error)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(error)
                    .child(self.record_bounds("camera-effects-error")),
            );
        }
        bottom = bottom.child(self.camera_effect_reset("camera-effects-reset", cx));

        Some(
            div()
                .id("camera-effects-pane")
                .relative()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(px(14.))
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                    // Clavier du flou seulement sur l'onglet Fond + mode Flou,
                    // comme le curseur Tauri qui n'existe que là.
                    let blur_visible = this.camera_modal.as_ref().is_some_and(|modal| {
                        modal.effects_tab == 0
                            && this.camera_effects.editing["background"].as_str() == Some("blur")
                    });
                    if !blur_visible {
                        return;
                    }
                    let step = match event.keystroke.key.as_str() {
                        "left" | "down" => -1,
                        "right" | "up" => 1,
                        "home" => -99,
                        "end" => 99,
                        _ => return,
                    };
                    this.adjust_camera_blur(step, cx);
                }))
                .child(self.record_bounds("camera-effects-pane"))
                .child(tabs)
                .child(content)
                .child(bottom)
                .into_any_element(),
        )
    }

    /// Grille de tuiles partagée. `columns` est choisi par le conteneur :
    /// 5 dans la modale large, 3 dans le panneau Paramètres de 280 px. Une
    /// rangée incomplète reçoit des ressorts vides pour que toutes les tuiles
    /// gardent exactement la même largeur, y compris la dernière rangée.
    pub(super) fn camera_effect_tiles(
        &self,
        category: &str,
        prefix: &str,
        columns: usize,
        selected: &str,
        cx: &mut Context<Self>,
    ) -> Div {
        let ids: &[&str] = match category {
            "background" => &crate::camera_effects_service::BACKGROUNDS,
            "filter" => &crate::camera_effects_service::FILTERS,
            _ => &crate::camera_effects_service::ACCESSORIES,
        };
        let columns = columns.max(1);
        let mut grid = div().flex().flex_col().gap(px(8.)).w_full().min_w_0();
        for (row_index, chunk) in ids.chunks(columns).enumerate() {
            let mut row = div().flex().items_start().gap(px(8.)).w_full().min_w_0();
            for id in chunk {
                let key = format!("{prefix}-{id}");
                let label = effect_label(
                    match category {
                        "background" => "backgrounds",
                        "filter" => "filters",
                        _ => "accessories",
                    },
                    id,
                );
                let action = if category == "background"
                    && *id == "image"
                    && self.camera_effects.editing["backgroundPath"]
                        .as_str()
                        .map_or(true, str::is_empty)
                {
                    UiAction::PickCameraBackground
                } else {
                    UiAction::CameraOption(
                        match category {
                            "background" => "background",
                            "filter" => "filter",
                            _ => "accessory",
                        },
                        json!(id),
                    )
                };
                let sample = self.camera_effect_sample(category, id, &key);
                // La cellule porte la largeur égale ; la carte la remplit. Une
                // carte `flex_1` avec bordure et une cale vide n'ont pas le
                // même modèle de boîte : la dernière rangée incomplète sortait
                // 4 px plus large que les rangées pleines (Paramètres → 3
                // colonnes). La cellule neutre `flex_1().min_w_0()` donne la
                // même base aux tuiles et aux cales ; la carte y grandit en
                // `flex_1` (un `w_full` en pourcentage se résout sur une
                // largeur indéfinie dans cette rangée et retombait sur la
                // largeur du libellé).
                row = row.child(
                    div().flex_1().min_w_0().flex().child(
                        self.camera_effect_tile(
                            &key,
                            label,
                            selected == *id,
                            action,
                            sample,
                            cx,
                        )
                        .flex_1()
                        .min_w_0(),
                    ),
                );
            }
            for _ in chunk.len()..columns {
                row = row.child(div().flex_1().min_w_0());
            }
            grid = grid.child(
                row.relative()
                    .child(self.record_bounds(&format!("{prefix}-row-{row_index}"))),
            );
        }
        grid
    }

    /// Une carte d'effet : échantillon de 38 px pleine largeur, libellé sur
    /// une zone réservée (FR/EN, deux lignes possibles), sélection par
    /// bordure accentuée et fond opaque mélangé — jamais un fond transparent.
    fn camera_effect_tile(
        &self,
        key: &str,
        label: String,
        selected: bool,
        action: UiAction,
        sample: AnyElement,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let resting = if selected {
            p.high.blend(p.accent.opacity(0.10))
        } else {
            p.high
        };
        let hovered = if selected {
            p.high.blend(p.accent.opacity(0.14))
        } else {
            p.high.blend(p.accent.opacity(0.06))
        };
        self.bare_control(SharedString::from(key.to_owned()), action, cx)
            .relative()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(4.))
            .p(px(5.))
            .rounded(px(14.))
            .border_1()
            .border_color(if selected { p.accent } else { p.border })
            .bg(resting)
            .hover(move |style| {
                style.bg(hovered).border_color(if selected {
                    p.accent
                } else {
                    p.accent.opacity(0.45)
                })
            })
            .text_color(if selected { p.accent } else { p.muted })
            .text_size(px(11.))
            .line_height(relative(1.15))
            .child(sample)
            .child(
                div()
                    .relative()
                    .w_full()
                    .min_h(px(30.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_center()
                    .child(label)
                    .child(self.record_bounds(&format!("{key}-label"))),
            )
            .child(self.record_bounds(key))
    }

    /// Rangée de réglage partagée : libellé, piste et pas de 2 (4–24).
    pub(super) fn camera_blur_row(
        &self,
        prefix: &str,
        blur: u8,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let dec = self
            .control(
                SharedString::from(format!("{prefix}-down")),
                UiAction::CameraBlurStep(-1),
                cx,
            )
            .relative()
            .size(px(28.))
            .rounded(px(8.))
            .border_1()
            .border_color(p.border)
            .bg(p.high)
            .text_color(p.text)
            .flex()
            .items_center()
            .justify_center()
            .child("−")
            .child(self.record_bounds(&format!("{prefix}-down")));
        let inc = self
            .control(
                SharedString::from(format!("{prefix}-up")),
                UiAction::CameraBlurStep(1),
                cx,
            )
            .relative()
            .size(px(28.))
            .rounded(px(8.))
            .border_1()
            .border_color(p.border)
            .bg(p.high)
            .text_color(p.text)
            .flex()
            .items_center()
            .justify_center()
            .child("+")
            .child(self.record_bounds(&format!("{prefix}-up")));
        let track = div()
            .relative()
            .flex_1()
            .h(px(4.))
            .rounded_full()
            .bg(p.highest)
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .h_full()
                    .w(relative((blur as f32 - 4.) / 20.))
                    .rounded_full()
                    .bg(p.accent),
            );
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .my(px(8.))
            .text_size(px(12.))
            .text_color(p.muted)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(t("camera.effects.blurStrength"))
                    .child(
                        div()
                            .relative()
                            .text_color(p.accent)
                            .child(format!("{blur}"))
                            .child(self.record_bounds(&format!("{prefix}-value"))),
                    ),
            )
            .child(
                div()
                    .id(SharedString::from(format!("{prefix}-row")))
                    .relative()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(dec)
                    .child(track)
                    .child(inc)
                    .child(self.record_bounds(&format!("{prefix}-row"))),
            )
            .into_any_element()
    }

    /// Ligne à bascule partagée (Réglages) : même hauteur et même état coché
    /// dans la modale et dans Paramètres.
    pub(super) fn camera_effect_toggle(
        &self,
        id: &str,
        key: &'static str,
        label: &str,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        self.control(
            SharedString::from(id.to_owned()),
            UiAction::CameraOption(key, json!(!enabled)),
            cx,
        )
        .relative()
        .w_full()
        .min_h(px(44.))
        .px(px(12.))
        .py(px(10.))
        .rounded(px(12.))
        .border_1()
        .border_color(if enabled { p.accent } else { p.border })
        .bg(p.high)
        .flex()
        .items_center()
        .gap(px(10.))
        .text_size(px(12.))
        .text_color(p.text)
        .child(
            div()
                .size(px(20.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.))
                .border_1()
                .border_color(if enabled { p.accent } else { p.outline })
                .bg(if enabled { p.accent } else { p.card })
                .text_color(p.on_accent)
                .text_size(px(13.))
                .child(if enabled { "✓" } else { "" }),
        )
        .child(label.to_owned())
        .child(self.record_bounds(id))
    }

    pub(super) fn camera_effect_import(&self, id: &str, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = self.palette;
        self.control(
            SharedString::from(id.to_owned()),
            UiAction::PickCameraBackground,
            cx,
        )
        .relative()
        .w_full()
        .justify_center()
        .px(px(12.))
        .py(px(9.))
        .rounded(px(12.))
        .border_1()
        .border_color(p.border)
        .bg(p.high)
        .text_size(px(12.))
        .text_color(p.text)
        .child(t(if self.camera_background_requests.pending().is_some() {
            "camera.effects.importing"
        } else {
            "camera.effects.chooseBackground"
        }))
        .child(self.record_bounds(id))
    }

    pub(super) fn camera_effect_reset(&self, id: &str, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = self.palette;
        self.bare_control(
            SharedString::from(id.to_owned()),
            UiAction::CameraEffectsReset,
            cx,
        )
        .relative()
        .px(px(4.))
        .py(px(6.))
        .text_size(px(11.))
        .text_color(p.muted)
        .hover(|style| style.text_color(p.accent))
        .child(t("camera.effects.reset"))
        .child(self.record_bounds(id))
    }

    fn camera_effect_sample(&self, category: &str, id: &str, key: &str) -> AnyElement {
        match category {
            "background" => self.camera_background_sample(id, key),
            "filter" => self.camera_filter_sample(id, key),
            _ => self.camera_accessory_sample(id, key),
        }
    }

    /// Vignettes de fond : dégradé Aurore, repère de visage sur Flou et
    /// Aurore, logo Sion existant, tuile « ＋ » pour le fond personnel.
    fn camera_background_sample(&self, id: &str, key: &str) -> AnyElement {
        let p = self.palette;
        let face = |size: f32| {
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(size))
                .child("🙂")
        };
        let sample = match id {
            "image" => div()
                .relative()
                .w_full()
                .h(px(38.))
                .rounded(px(7.))
                .bg(p.card)
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(20.))
                .text_color(p.muted)
                .child("＋"),
            "blur" => div()
                .relative()
                .w_full()
                .h(px(38.))
                .rounded(px(7.))
                .overflow_hidden()
                .bg(linear_gradient(
                    135.,
                    linear_color_stop(rgb(0x457b65), 0.),
                    linear_color_stop(rgb(0x374551), 1.),
                ))
                .child(
                    div()
                        .absolute()
                        .left(px(12.))
                        .top(px(3.))
                        .w(px(38.))
                        .h(px(32.))
                        .rounded_full()
                        .bg(rgba(0x9fd9c02e)),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(22.))
                        .top(px(8.))
                        .w(px(24.))
                        .h(px(22.))
                        .rounded_full()
                        .bg(rgba(0xe6fff424)),
                )
                .child(face(19.)),
            "aurora" => div()
                .relative()
                .w_full()
                .h(px(38.))
                .rounded(px(7.))
                .overflow_hidden()
                .bg(linear_gradient(
                    130.,
                    linear_color_stop(rgb(0x184d52), 0.),
                    linear_color_stop(rgb(0x652e70), 1.),
                ))
                .child(
                    div()
                        .absolute()
                        .left(px(-10.))
                        .top(px(-16.))
                        .w(px(46.))
                        .h(px(42.))
                        .rounded_full()
                        .bg(rgba(0x24486c8c)),
                )
                .child(
                    div()
                        .absolute()
                        .right(px(-12.))
                        .bottom(px(-16.))
                        .w(px(44.))
                        .h(px(38.))
                        .rounded_full()
                        .bg(rgba(0xd46ad02e)),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(20.))
                        .top(px(1.))
                        .w(px(30.))
                        .h(px(22.))
                        .rounded_full()
                        .bg(rgba(0x2f7f7a59)),
                )
                .child(face(19.)),
            "sion" => div()
                .relative()
                .w_full()
                .h(px(38.))
                .rounded(px(7.))
                .overflow_hidden()
                .bg(linear_gradient(
                    135.,
                    linear_color_stop(rgb(0x142b33), 0.),
                    linear_color_stop(rgb(0x265a52), 1.),
                ))
                .flex()
                .items_center()
                .justify_center()
                // Le logo texte est sombre : un support clair le rend lisible
                // sur le dégradé, sans ajouter d'asset.
                .child(
                    div()
                        .rounded(px(4.))
                        .px(px(5.))
                        .py(px(3.))
                        .bg(rgb(0xf2f7f4))
                        .child(
                            img("sion/logo-texte.webp")
                                .h(px(13.))
                                .object_fit(ObjectFit::Contain),
                        ),
                ),
            _ => div()
                .relative()
                .w_full()
                .h(px(38.))
                .rounded(px(7.))
                .bg(p.card)
                .child(face(20.)),
        };
        sample
            .relative()
            .child(self.record_bounds(&format!("{key}-sample")))
            .into_any_element()
    }

    /// Aperçus de filtre distincts, sans réutiliser le même emoji : portrait
    /// en couleurs, en niveaux de gris, chaud avec bandes cinéma, aberration
    /// chromatique VHS, ou blocs de pixels.
    fn camera_filter_sample(&self, id: &str, key: &str) -> AnyElement {
        let p = self.palette;
        let (bg, skin, shirt, pixel): (Hsla, Hsla, Hsla, bool) = match id {
            "mono" => (
                rgb(0x3b3f43).into(),
                rgb(0xd9d9d9).into(),
                rgb(0x8d8d8d).into(),
                false,
            ),
            "cinema" => (
                rgb(0x2a1a12).into(),
                rgb(0xe6b183).into(),
                rgb(0x6f3427).into(),
                false,
            ),
            "vhs" => (
                rgb(0x141a2e).into(),
                rgb(0xe0a98c).into(),
                rgb(0x4b4f86).into(),
                false,
            ),
            "pixel" => (
                rgb(0x172a22).into(),
                rgb(0x8fd6b0).into(),
                rgb(0x2f7a58).into(),
                true,
            ),
            _ => (p.card, rgb(0xe8b08a).into(), p.accent, false),
        };
        let head = div()
            .w(px(16.))
            .h(px(16.))
            .bg(skin)
            .when(pixel, |d| d.rounded(px(1.)))
            .when(!pixel, |d| d.rounded_full())
            .flex()
            .items_center()
            .justify_center()
            .gap(px(3.))
            .child(div().w(px(2.)).h(px(2.)).bg(rgb(0x2a2220)))
            .child(div().w(px(2.)).h(px(2.)).bg(rgb(0x2a2220)));
        let shoulders = div()
            .w(px(26.))
            .h(px(10.))
            .mt(px(-2.))
            .bg(shirt)
            .when(pixel, |d| d.rounded(px(1.)))
            .when(!pixel, |d| d.rounded_t(px(7.)));
        let mut sample = div()
            .relative()
            .w_full()
            .h(px(38.))
            .rounded(px(7.))
            .overflow_hidden()
            .bg(bg);
        if id == "cinema" {
            sample = sample
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .h(px(5.))
                        .bg(rgb(0x000000)),
                )
                .child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .right_0()
                        .h(px(5.))
                        .bg(rgb(0x000000)),
                );
        }
        if id == "vhs" {
            for line in 0..3 {
                sample = sample.child(
                    div()
                        .absolute()
                        .top(px(9. + line as f32 * 9.))
                        .left_0()
                        .right_0()
                        .h(px(1.))
                        .bg(rgba(0xffffff1a)),
                );
            }
            return sample
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .relative()
                                .w(px(22.))
                                .h(px(24.))
                                .child(
                                    div()
                                        .absolute()
                                        .left_0()
                                        .top_0()
                                        .w(px(16.))
                                        .h(px(16.))
                                        .rounded_full()
                                        .bg(rgba(0xd84b608c)),
                                )
                                .child(
                                    div()
                                        .absolute()
                                        .left(px(4.))
                                        .top(px(1.))
                                        .w(px(16.))
                                        .h(px(16.))
                                        .rounded_full()
                                        .bg(rgba(0x4795bb8c)),
                                )
                                .child(
                                    div()
                                        .absolute()
                                        .left(px(2.))
                                        .top_0()
                                        .w(px(16.))
                                        .h(px(16.))
                                        .rounded_full()
                                        .bg(skin),
                                )
                                .child(
                                    div()
                                        .absolute()
                                        .left(px(-2.))
                                        .bottom_0()
                                        .w(px(24.))
                                        .h(px(9.))
                                        .rounded_t(px(7.))
                                        .bg(shirt),
                                ),
                        ),
                )
                .child(self.record_bounds(&format!("{key}-sample")))
                .into_any_element();
        }
        sample
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .child(head)
                    .child(shoulders),
            )
            .child(self.record_bounds(&format!("{key}-sample")))
            .into_any_element()
    }

    fn camera_accessory_sample(&self, id: &str, key: &str) -> AnyElement {
        let p = self.palette;
        let face = match id {
            "glasses" => "😎",
            "moustache" => "🥸",
            "laugh" => "😂",
            _ => "🙂",
        };
        div()
            .relative()
            .w_full()
            .h(px(38.))
            .rounded(px(7.))
            .bg(p.card)
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(22.))
            .child(face)
            .child(self.record_bounds(&format!("{key}-sample")))
            .into_any_element()
    }
}
