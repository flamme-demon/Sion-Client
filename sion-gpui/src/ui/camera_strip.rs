//! Bande des caméras au-dessus du chat — parité `CameraStrip.tsx`.
//!
//! Une caméra n'est pas un partage : elle a ses propres tuiles de 200 px, son
//! nom (`camera.you` pour la piste locale publiée), son icône, et aucun
//! contrôle de son ni de pointeur de partage. L'agrandissement est une surface
//! dédiée refermée par Échap ; le PiP système réutilise le lecteur existant,
//! qui masque déjà son et souris pour une clé `camera:`.
//!
//! L'aperçu privé L2 n'apparaît jamais ici : la clé locale n'est admise que
//! lorsque la tentative courante est réellement `Published`, et une frame
//! distante seulement si son SID courant est actif. Une image tardive restée
//! dans la mailbox est rejetée à l'insertion (voir `receive_voice`).
use super::*;

impl SionApp {
    /// Caméras visibles dans la bande, piste locale d'abord puis les pairs en
    /// ordre stable. Une caméra ouverte en PiP/détachée quitte la bande comme
    /// un partage, pour ne pas afficher deux fois le même flux. Le catalogue
    /// vient du moteur : une caméra sans première image (ou suspendue) garde
    /// sa tuile et reste sélectionnable.
    pub(super) fn camera_keys(&self) -> Vec<String> {
        self.video_catalog()
            .into_iter()
            .filter(|stream| stream.kind == meeting::MeetingKind::Camera)
            .map(|stream| stream.key)
            .filter(|key| !self.pips.contains_key(key) && !self.popouts.contains_key(key))
            .filter(|key| !self.meeting_owns(key))
            .collect()
    }

    /// Garde de présentation, indépendante du moteur : l'aperçu non publié
    /// reste privé même si une frame locale traînait dans `videos`.
    pub(super) fn camera_key_admitted(&self, key: &str) -> bool {
        if key == crate::camera::PREVIEW_KEY {
            self.voice.camera_state.published()
        } else {
            self.backend.voice.camera_frame_allowed(key)
        }
    }

    pub(super) fn render_camera_strip(&self, cx: &mut Context<Self>) -> AnyElement {
        let keys = self.camera_keys();
        if self.voice.room.is_none() || keys.is_empty() {
            return div().into_any_element();
        }
        let p = self.palette;
        let mut strip = div()
            .id("camera-strip")
            .relative()
            .w_full()
            .flex_shrink_0()
            .flex()
            .items_start()
            .gap(px(8.))
            .px(px(12.))
            .py(px(8.))
            .overflow_x_scroll()
            .child(self.record_scroll_bounds("camera-strip", (12., 8.)));
        for key in keys {
            let frame = self.stream_frame(&key);
            let frame_none = frame.is_none();
            let placeholder = self.stream_placeholder(&key);
            let name = self.camera_display_name(&key);
        let group = SharedString::from(format!("camera-card-{key}"));
        // Glyphe teinté directement sur l'`Icon` : `Icon::new` résout sa
        // couleur à la construction et n'hérite pas du `text_color` ni du
        // `group_hover` du parent. Fond sombre translucide + glyphe blanc de
        // 16 px (référence `CameraPipIcons`), conteneur entier masqué au repos
        // et révélé au survol de la tuile.
        let meeting = div()
            .id(SharedString::from(format!("camera-meeting-{key}")))
            .flex()
            .items_center()
            .justify_center()
            .size(px(28.))
            .rounded(px(8.))
            .border_1()
            .border_color(p.outline_variant)
            .bg(rgba(0x000000bb))
            .hover(|style| style.bg(rgba(0x000000ee)))
            .cursor_pointer()
            .on_click(cx.listener({
                move |this, _, window, cx| {
                    cx.stop_propagation();
                    // Comme `CameraStrip.tsx` : détacher n'impose pas un
                    // focus, l'automatique préfère un partage d'écran.
                    this.act(UiAction::MeetingShow(None), window, cx);
                }
            }))
            .child(self.record_bounds(&format!("camera-meeting-{key}")))
            .child(
                Icon::new(IconName::Float)
                    .size(px(16.))
                    .text_color(rgb(0xffffff)),
            )
            .tooltip(|window, cx| {
                gpui_component::tooltip::Tooltip::new(t("camera.floatPip")).build(window, cx)
            });
        let pip = div()
            .id(SharedString::from(format!("camera-pip-{key}")))
            .flex()
            .items_center()
            .justify_center()
            .size(px(28.))
            .rounded(px(8.))
            .border_1()
            .border_color(p.outline_variant)
            .bg(rgba(0x000000bb))
            .hover(|style| style.bg(rgba(0x000000ee)))
            .cursor_pointer()
            .on_click(cx.listener({
                let key = key.clone();
                move |this, _, window, cx| {
                    // Le clic ne doit pas ouvrir en même temps
                    // l'agrandissement posé sur le média parent.
                    cx.stop_propagation();
                    this.act(UiAction::Pip(key.clone()), window, cx);
                }
            }))
            .child(self.record_bounds(&format!("camera-pip-{key}")))
            .child(
                Icon::new(IconName::NativePip)
                    .size(px(16.))
                    .text_color(rgb(0xffffff)),
            )
            .tooltip(|window, cx| {
                gpui_component::tooltip::Tooltip::new(t("gpui.ui.pip")).build(window, cx)
            });
        let actions = div()
            .id(SharedString::from(format!("camera-actions-{key}")))
            .absolute()
            .top(px(6.))
            .right(px(6.))
            .flex()
            .items_center()
            .gap(px(4.))
            .opacity(0.)
            .group_hover(group.clone(), |style| style.opacity(1.))
            .child(meeting)
            .child(pip);
            let media = div()
                .id(SharedString::from(format!("camera-media-{key}")))
                .relative()
                .w_full()
                .h(px(113.))
                .overflow_hidden()
                .cursor_pointer()
                .bg(rgb(0x000000))
                .on_click(cx.listener({
                    let key = key.clone();
                    move |this, _, window, cx| {
                        this.act(UiAction::CameraEnlarge(key.clone()), window, cx)
                    }
                }))
                .child(self.record_bounds(&format!("camera-enlarge-{key}")))
                .when_some(frame, |media, frame| {
                    media.child(
                        img(frame)
                            .w_full()
                            .h_full()
                            .object_fit(ObjectFit::Contain),
                    )
                })
                .when(frame_none, |media| {
                    media.child(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .px(px(6.))
                            .text_size(px(10.))
                            .text_color(p.muted)
                            .child(placeholder),
                    )
                })
                .child(actions);
            let tile = div()
                .id(SharedString::from(format!("camera-tile-{key}")))
                .group(group)
                .relative()
                .flex_shrink_0()
                .w(px(200.))
                .overflow_hidden()
                .rounded(px(12.))
                .border_1()
                .border_color(p.outline_variant)
                .bg(p.card)
                .flex()
                .flex_col()
                .child(self.record_bounds(&format!("camera-tile-{key}")))
                .child(media)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .px(px(8.))
                        .py(px(5.))
                        .text_size(px(11.))
                        .text_color(p.text)
                        .when(self.preview_mode, |row| {
                            row.child(self.record_bounds(&format!("camera-name-{key}")))
                        })
                        .child(Icon::new(IconName::CameraOn).size(px(13.)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(name),
                        )
                        // ✦ de la tuile locale publiée : ouvre les effets sans
                        // redémarrer la capture ni la piste (`CameraStrip.tsx`).
                        .when(key == crate::camera::PREVIEW_KEY, |row| {
                            row.child(
                                self.bare_control(
                                    "camera-effects-local",
                                    UiAction::CameraEffectsOpen,
                                    cx,
                                )
                                .size(px(22.))
                                .p_0()
                                .rounded(px(6.))
                                .text_size(px(13.))
                                .text_color(p.accent)
                                .hover(|style| style.bg(p.high))
                                .child("✦")
                                .child(self.record_bounds("camera-effects-local"))
                                .tooltip(|window, cx| {
                                    gpui_component::tooltip::Tooltip::new(t(
                                        "camera.effects.title",
                                    ))
                                    .build(window, cx)
                                }),
                            )
                        }),
                );
            strip = strip.child(tile);
        }
        strip.into_any_element()
    }

    /// Agrandissement dédié d'une caméra : même nom, un PiP et une croix,
    /// aucun contrôle de partage. Échap le referme (géré par `CloseOverlay`).
    pub(super) fn render_camera_expanded(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(key) = self.camera_expanded.as_ref() else {
            return div().into_any_element();
        };
        if !self.camera_key_admitted(key) {
            return div().into_any_element();
        }
        let frame = self.stream_frame(key);
        let frame_none = frame.is_none();
        let placeholder = self.stream_placeholder(key);
        let p = self.palette;
        let name = self.camera_display_name(key);
        div()
            .id("camera-expanded-backdrop")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .p(px(16.))
            .bg(rgba(0x000000cc))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.camera_expanded = None;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .id("camera-expanded")
                    .relative()
                    .flex()
                    .flex_col()
                    .w(px(1000.))
                    .max_w_full()
                    .max_h_full()
                    .rounded(px(20.))
                    .border_1()
                    .border_color(p.border)
                    .bg(p.card)
                    .overflow_hidden()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(self.record_bounds("camera-expanded"))
                    .child(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .justify_between()
                            .gap(px(12.))
                            .px(px(16.))
                            .py(px(10.))
                            .border_b_1()
                            .border_color(p.border)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .min_w_0()
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(Icon::new(IconName::CameraOn).size(px(16.)))
                                    .child(
                                        div()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .child(name),
                                    )
                                    .when(self.preview_mode, |row| {
                                        row.child(self.record_bounds("camera-expanded-name"))
                                    }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_shrink_0()
                                    .items_center()
                                    .gap(px(4.))
                                    .child(
                                        self.bare_control(
                                            SharedString::from(format!(
                                                "camera-expanded-meeting-{key}"
                                            )),
                                            UiAction::MeetingShow(None),
                                            cx,
                                        )
                                        .size(px(32.))
                                        .p_0()
                                        .rounded(px(8.))
                                        .text_color(p.muted)
                                        .hover(|style| style.text_color(p.accent))
                                        .child(
                                            self.record_bounds("camera-expanded-meeting"),
                                        )
                                        .child(Icon::new(IconName::Float).size(px(18.)))
                                        .tooltip(|window, cx| {
                                            gpui_component::tooltip::Tooltip::new(t(
                                                "camera.floatPip",
                                            ))
                                            .build(window, cx)
                                        }),
                                    )
                                    .child(
                                        self.bare_control(
                                            SharedString::from(format!(
                                                "camera-expanded-pip-{key}"
                                            )),
                                            UiAction::Pip(key.clone()),
                                            cx,
                                        )
                                        .size(px(32.))
                                        .p_0()
                                        .rounded(px(8.))
                                        .text_color(p.muted)
                                        .hover(|style| style.text_color(p.accent))
                                        .child(
                                            self.record_bounds("camera-expanded-pip"),
                                        )
                                        .child(Icon::new(IconName::NativePip).size(px(18.)))
                                        .tooltip(|window, cx| {
                                            gpui_component::tooltip::Tooltip::new(t(
                                                "gpui.ui.pip",
                                            ))
                                            .build(window, cx)
                                        }),
                                    )
                                    .child(
                                        self.icon_control(
                                            ("camera-expanded-close", 0u32),
                                            IconName::X,
                                            UiAction::CameraCloseEnlarged,
                                            cx,
                                        )
                                        .relative()
                                        .child(self.record_bounds("camera-expanded-close"))
                                        .tooltip(|window, cx| {
                                            gpui_component::tooltip::Tooltip::new(t("chat.close"))
                                                .build(window, cx)
                                        }),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .bg(rgb(0x000000))
                            .flex()
                            .items_center()
                            .justify_center()
                            .when_some(frame, |media, frame| {
                                media.child(
                                    img(frame)
                                        .w_full()
                                        .h_full()
                                        .object_fit(ObjectFit::Contain),
                                )
                            })
                            .when(frame_none, |media| {
                                media.child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(p.muted)
                                        .child(placeholder),
                                )
                            }),
                    ),
            )
            .into_any_element()
    }
}
