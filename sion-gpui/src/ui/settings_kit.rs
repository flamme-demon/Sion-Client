//! Briques de la fenêtre Paramètres, d'après la maquette C : une section
//! porte une légende en capitales et un ou plusieurs groupes ; un groupe
//! empile des lignes « icône · libellé et indication · contrôle », séparées
//! par un filet qui commence après l'icône.
//!
//! Les couleurs suivent la palette : fond de fenêtre `card`, groupe `high`,
//! filet et survol `highest`, contours `outline_variant`, indications
//! `outline`.
use super::*;
use gpui_component::menu::{DropdownMenu, PopupMenuItem};

/// Style d'un bouton de ligne.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum KitButton {
    /// Contour fin, fond transparent.
    Ghost,
    /// Fond accent.
    Accent,
    /// Action destructive.
    Danger,
}

/// Une option d'un contrôle segmenté : clé relevée, libellé, action, état.
pub(super) struct Segment {
    pub id: String,
    pub label: String,
    pub action: UiAction,
    pub on: bool,
}

impl Segment {
    pub(super) fn new(
        id: impl Into<String>,
        label: impl Into<String>,
        action: UiAction,
        on: bool,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            action,
            on,
        }
    }
}

impl SionApp {
    /// Une section : légende facultative en capitales, puis ses blocs.
    pub(super) fn kit_section(&self, caption: Option<&str>) -> Div {
        let mut section = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .w_full()
            .min_w_0()
            .flex_shrink_0();
        if let Some(caption) = caption {
            section = section.child(
                div()
                    .pl(px(4.))
                    .text_size(px(11.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(self.palette.outline)
                    .child(caption.to_uppercase()),
            );
        }
        section
    }

    /// Groupe arrondi de lignes. `key` (non vide) relève son rectangle.
    pub(super) fn kit_group(&self, key: &str, rows: Vec<AnyElement>) -> Div {
        let p = self.palette;
        let mut group = div()
            .relative()
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .rounded(px(14.))
            .bg(p.high)
            .overflow_hidden();
        for (i, row) in rows.into_iter().enumerate() {
            if i > 0 {
                group = group.child(
                    div()
                        .flex_shrink_0()
                        .ml(px(40.))
                        .h(px(1.))
                        .bg(p.highest),
                );
            }
            group = group.child(row);
        }
        if !key.is_empty() {
            group = group.child(self.record_bounds(key));
        }
        group
    }

    /// Bloc libre sur le fond d'un groupe (seuil du micro, mise à jour).
    pub(super) fn kit_panel(&self, key: &str) -> Div {
        let mut panel = div()
            .relative()
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .rounded(px(14.))
            .bg(self.palette.high)
            .p(px(12.));
        if !key.is_empty() {
            panel = panel.child(self.record_bounds(key));
        }
        panel
    }

    pub(super) fn kit_note(&self, text: impl Into<SharedString>) -> Div {
        div()
            .mx(px(4.))
            .mt(px(2.))
            .text_size(px(11.))
            .line_height(relative(1.4))
            .text_color(self.palette.outline)
            .child(text.into())
    }

    fn kit_icon(&self, icon: IconName, color: Hsla) -> Div {
        div()
            .flex_shrink_0()
            .size(px(16.))
            .flex()
            .items_center()
            .justify_center()
            .child(Icon::new(icon).size(px(16.)).text_color(color))
    }

    /// Libellé d'une ligne et son indication.
    pub(super) fn kit_label(
        &self,
        label: impl Into<SharedString>,
        hint: Option<SharedString>,
    ) -> Div {
        let p = self.palette;
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(1.))
            .line_height(relative(1.3))
            .child(div().child(label.into()))
            .when_some(hint, |d, hint| {
                d.child(div().text_size(px(11.)).text_color(p.outline).child(hint))
            })
    }

    /// Ligne : icône, libellé (et indication), contrôle à droite.
    pub(super) fn kit_row(
        &self,
        icon: IconName,
        label: impl Into<SharedString>,
        hint: Option<SharedString>,
        right: Option<AnyElement>,
    ) -> Div {
        let p = self.palette;
        div()
            .relative()
            .flex()
            .items_center()
            .gap(px(12.))
            .w_full()
            .min_w_0()
            .min_h(px(42.))
            .px(px(12.))
            .py(px(7.))
            .text_size(px(13.))
            .text_color(p.text)
            .child(self.kit_icon(icon, p.muted))
            .child(self.kit_label(label, hint))
            .when_some(right, |d, right| d.child(right))
    }

    /// Ligne cliquable entière (importer un thème, choisir un modèle).
    pub(super) fn kit_action_row(
        &self,
        id: impl Into<SharedString>,
        icon: IconName,
        label: impl Into<SharedString>,
        hint: Option<SharedString>,
        action: UiAction,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let id = id.into();
        let p = self.palette;
        self.bare_control(id.clone(), action, cx)
            .relative()
            .w_full()
            .min_w_0()
            .min_h(px(42.))
            .px(px(12.))
            .py(px(7.))
            .gap(px(12.))
            .justify_start()
            .rounded(px(0.))
            .text_size(px(13.))
            .text_color(p.text)
            .hover(move |style| style.bg(p.highest))
            .child(self.kit_icon(icon, p.muted))
            .child(
                self.kit_label(label, hint)
                    .relative()
                    .child(self.record_bounds(&format!("{id}-label"))),
            )
            .child(self.record_bounds(&id))
    }

    /// Interrupteur seul (dessin) : 36 × 20, pastille de 14 px.
    pub(super) fn kit_switch(&self, on: bool) -> Div {
        let p = self.palette;
        div()
            .relative()
            .flex_shrink_0()
            .w(px(36.))
            .h(px(20.))
            .rounded_full()
            .bg(if on { p.accent } else { p.outline_variant })
            .child(
                div()
                    .absolute()
                    .top(px(3.))
                    .left(px(if on { 19. } else { 3. }))
                    .size(px(14.))
                    .rounded_full()
                    .bg(if on { p.on_accent } else { p.outline }),
            )
    }

    /// Ligne à interrupteur : toute la ligne bascule. `id` relève
    /// l'interrupteur (le harnais clique dessus).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn kit_switch_row(
        &self,
        id: impl Into<SharedString>,
        action: UiAction,
        icon: IconName,
        label: impl Into<SharedString>,
        hint: Option<SharedString>,
        on: bool,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let id = id.into();
        let p = self.palette;
        self.bare_control(
            SharedString::from(format!("{id}-row")),
            if enabled { action } else { UiAction::Noop },
            cx,
        )
        .relative()
        .w_full()
        .min_w_0()
        .min_h(px(42.))
        .px(px(12.))
        .py(px(7.))
        .gap(px(12.))
        .justify_start()
        .rounded(px(0.))
        .text_size(px(13.))
        .text_color(p.text)
        .hover(move |style| style.bg(p.highest))
        .when(!enabled, |d| d.opacity(0.5).cursor(CursorStyle::Arrow))
        .child(self.kit_icon(icon, p.muted))
        .child(self.kit_label(label, hint))
        .child(self.kit_switch(on).child(self.record_bounds(&id)))
    }

    /// Ligne à interrupteur d'une préférence (`UiAction::ToggleSetting`).
    pub(super) fn kit_setting_row(
        &self,
        key: &'static str,
        icon: IconName,
        label: impl Into<SharedString>,
        hint: Option<SharedString>,
        on: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        self.kit_switch_row(
            format!("setting-{key}"),
            UiAction::ToggleSetting(key),
            icon,
            label,
            hint,
            on,
            true,
            cx,
        )
    }

    /// Bouton de ligne : 30 px, coins de 9 px, libellé de 12 px.
    pub(super) fn kit_button(
        &self,
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        action: UiAction,
        style: KitButton,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let id = id.into();
        let p = self.palette;
        let action = if enabled { action } else { UiAction::Noop };
        let base = match style {
            KitButton::Ghost => self
                .bare_control(id.clone(), action, cx)
                .border_1()
                .border_color(p.outline_variant)
                .text_color(p.text)
                .hover(move |style| style.bg(p.highest)),
            KitButton::Accent => self.filled_control(id.clone(), action, cx),
            KitButton::Danger => {
                let hover = self.hover_fill(p.error_container);
                self.bare_control(id.clone(), action, cx)
                    .bg(p.error_container)
                    .text_color(p.error)
                    .hover(move |style| style.bg(hover))
            }
        };
        base.relative()
            .flex_shrink_0()
            .h(px(30.))
            .px(px(12.))
            .rounded(px(9.))
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .whitespace_nowrap()
            .when(!enabled, |d| d.opacity(0.5).cursor(CursorStyle::Arrow))
            .child(
                div()
                    .relative()
                    .child(label.into())
                    .child(self.record_bounds(&format!("{id}-label"))),
            )
            .child(self.record_bounds(&id))
    }

    /// Bouton carré à icône, contour fin (écouter, changer, monter…).
    pub(super) fn kit_icon_button(
        &self,
        id: impl Into<SharedString>,
        icon: IconName,
        action: UiAction,
        tooltip: Option<&'static str>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let id = id.into();
        let p = self.palette;
        self.bare_control(id.clone(), action, cx)
            .relative()
            .size(px(28.))
            .rounded(px(8.))
            .border_1()
            .border_color(p.outline_variant)
            .hover(move |style| style.bg(p.highest))
            .when_some(tooltip, |d, key| {
                d.tooltip(move |window, cx| {
                    gpui_component::tooltip::Tooltip::new(t(key)).build(window, cx)
                })
            })
            .child(Icon::new(icon).size(px(14.)).text_color(p.muted))
            .child(self.record_bounds(&id))
    }

    /// Contrôle segmenté. Dans une ligne, fond `card` et segments de 26 px ;
    /// seul (`wide`), il prend la largeur, fond `high` et segments de 30 px.
    pub(super) fn kit_segmented(
        &self,
        key: &str,
        segments: Vec<Segment>,
        wide: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = self.palette;
        let accent_hover = self.hover_fill(p.accent);
        let mut row = div()
            .relative()
            .flex()
            .flex_shrink_0()
            .gap(px(3.))
            .p(px(3.))
            .rounded(px(if wide { 11. } else { 10. }))
            .bg(if wide { p.high } else { p.card })
            .when(wide, |d| d.w_full());
        for segment in segments {
            let mut item = self
                .bare_control(SharedString::from(segment.id.clone()), segment.action, cx)
                .relative()
                .h(px(if wide { 30. } else { 26. }))
                .px(px(10.))
                .rounded(px(if wide { 8. } else { 7. }))
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .whitespace_nowrap();
            item = if segment.on {
                item.bg(p.accent)
                    .text_color(p.on_accent)
                    .hover(move |style| style.bg(accent_hover))
            } else {
                item.text_color(p.muted)
                    .hover(move |style| style.bg(p.highest))
            };
            if wide {
                item = item.flex_1().min_w_0();
            }
            row = row.child(
                item.child(segment.label)
                    .child(self.record_bounds(&segment.id)),
            );
        }
        if !key.is_empty() {
            row = row.child(self.record_bounds(key));
        }
        row
    }

    /// Liste déroulante compacte, à droite d'une ligne. Relève
    /// `settings-{id}` et `settings-{id}-label`.
    pub(super) fn kit_select(
        &self,
        id: &str,
        label: String,
        choices: Vec<(String, UiAction)>,
        max_label: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let key = format!("settings-{id}");
        let view = cx.entity().downgrade();
        let field = Button::new(SharedString::from(key.clone()))
            .ghost()
            .xsmall()
            .h(px(30.))
            .px(px(10.))
            .rounded(px(9.))
            .border_1()
            .border_color(p.outline_variant)
            .text_size(px(12.))
            .text_color(p.text)
            .child(
                div()
                    .relative()
                    .max_w(px(max_label))
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(label)
                    .child(self.record_bounds(&format!("{key}-label"))),
            )
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                for (label, action) in &choices {
                    let view = view.clone();
                    let action = action.clone();
                    menu = menu.item(PopupMenuItem::new(label.clone()).on_click(
                        move |_, window, cx| {
                            let _ =
                                view.update(cx, |this, cx| this.act(action.clone(), window, cx));
                        },
                    ));
                }
                menu
            });
        div()
            .relative()
            .flex_shrink_0()
            .min_w_0()
            .child(field)
            .child(self.record_bounds(&key))
            .into_any_element()
    }

    /// Petit bouton carré de pas (− / +).
    pub(super) fn kit_mini(
        &self,
        id: impl Into<SharedString>,
        label: &'static str,
        action: UiAction,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let id = id.into();
        let p = self.palette;
        self.bare_control(id.clone(), action, cx)
            .relative()
            .size(px(26.))
            .rounded(px(8.))
            .bg(p.highest)
            .text_color(p.text)
            .text_size(px(14.))
            .hover(move |style| style.bg(p.outline_variant))
            .child(label)
            .child(self.record_bounds(&id))
    }

    /// − valeur + : la valeur garde une largeur fixe.
    pub(super) fn kit_stepper(
        &self,
        minus: (&str, UiAction),
        value: String,
        plus: (&str, UiAction),
        cx: &mut Context<Self>,
    ) -> Div {
        div()
            .flex()
            .items_center()
            .gap(px(4.))
            .flex_shrink_0()
            .child(self.kit_mini(SharedString::from(minus.0.to_owned()), "−", minus.1, cx))
            .child(
                div()
                    .min_w(px(48.))
                    .text_center()
                    .text_size(px(12.))
                    .text_color(self.palette.muted)
                    .child(value),
            )
            .child(self.kit_mini(SharedString::from(plus.0.to_owned()), "+", plus.1, cx))
    }

    /// Curseur de 120 px et sa valeur, à droite d'une ligne.
    pub(super) fn kit_slider(
        &self,
        key: &str,
        slider: &Entity<SliderState>,
        value: String,
    ) -> Div {
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .flex_shrink_0()
            .child(
                div()
                    .relative()
                    .w(px(120.))
                    .child(Slider::new(slider))
                    .child(self.record_bounds(key)),
            )
            .child(
                div()
                    .min_w(px(40.))
                    .text_right()
                    .text_size(px(12.))
                    .text_color(self.palette.outline)
                    .child(value),
            )
    }

    /// Touche d'un raccourci, cliquable pour l'enregistrer.
    pub(super) fn kit_key(
        &self,
        id: &str,
        label: String,
        recording: bool,
        action: UiAction,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        self.bare_control(SharedString::from(id.to_owned()), action, cx)
            .relative()
            .min_w(px(40.))
            .h(px(26.))
            .px(px(10.))
            .rounded(px(7.))
            .border_1()
            .border_color(if recording { p.accent } else { p.outline_variant })
            .when(recording, |d| d.bg(p.accent_container))
            .hover(move |style| style.bg(p.highest))
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(p.text)
            .whitespace_nowrap()
            .child(label)
            .child(self.record_bounds(id))
    }
}
