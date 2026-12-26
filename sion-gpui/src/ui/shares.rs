use super::*;

/// Volume that results from a click on the slider, and associated mute: zero
/// mutes the sound, going back up restores it. Pure, so that it can be tested
/// without a window.
pub(super) fn volume_et_coupure(ratio: f32) -> (f32, bool) {
    let volume = ratio.clamp(0., 1.);
    (volume, volume == 0.)
}

pub(super) struct ShareGesture {
    origin: Point<Pixels>,
    rect: [f32; 4],
    resize: bool,
}

/// Rectangle of the share for a pointer position: shared by the moves and the
/// release, so that the card ends under the pointer.
pub(super) fn share_rect_at(
    gesture: &ShareGesture,
    position: Point<Pixels>,
    viewport: (f32, f32),
) -> [f32; 4] {
    let rect = dragged_rect(gesture.rect, gesture.origin, position, gesture.resize);
    crate::layout::share_rect(rect, viewport.0 - 24., viewport.1 - 24.)
}

impl SionApp {
    /// Shares that the panel can show, in a stable order (the keys of a table
    /// are not): those in an overlay or detached are not there. The catalogue
    /// comes from the engine, so a share without a first picture or suspended
    /// keeps its tab and can still be selected.
    pub(super) fn share_keys(&self) -> Vec<String> {
        let mut cles: Vec<String> = self
            .video_catalog()
            .into_iter()
            .filter(|stream| stream.kind == meeting::MeetingKind::Screen)
            .map(|stream| stream.key)
            .filter(|key| !self.pips.contains_key(key) && !self.popouts.contains_key(key))
            .filter(|key| !self.meeting_owns(key))
            .collect();
        cles.sort();
        cles
    }

    /// Share of the active tab (simple view).
    pub(super) fn active_share_key(&self) -> Option<String> {
        let cles = self.share_keys();
        cles.get(self.share_index.min(cles.len().saturating_sub(1)))
            .cloned()
    }

    /// Sound state of a share: (muted, displayed volume 0..1).
    pub(super) fn share_audio(&self, key: &str) -> (bool, f32) {
        let reglage = self.preferences.share_volumes.get(key);
        (
            reglage.is_some_and(|v| v.muted),
            reglage
                .map(|v| v.volume)
                .unwrap_or(self.preferences.share_volume)
                .clamp(0., 1.),
        )
    }

    /// Applies the sound of a share: remembered preference then command to the
    /// engine. Shared so that the system overlay toggles the same state as the
    /// tile of the panel.
    pub(super) fn set_share_mute(&mut self, key: &str, muted: bool, cx: &mut Context<Self>) {
        self.preferences
            .share_volumes
            .entry(key.to_owned())
            .or_default()
            .muted = muted;
        self.persist();
        self.backend
            .voice
            .dispatch(crate::voice::VoiceCommand::ParticipantVolumes(
                self.preferences.clone(),
            ));
        cx.notify();
    }

    /// Remembers the geometry of the system overlay, written at each toggle,
    /// return to Sion or closing of the last stream.
    pub(super) fn remember_pip_geometry(&mut self, origin: [f32; 2], size: [f32; 2], large: bool) {
        self.preferences.layout.pip_origin = Some(origin);
        self.preferences.layout.pip_size = Some(size);
        self.preferences.layout.pip_large = large;
        self.persist();
    }

    /// Sound button + volume slider: a click or a drag sets the volume, the
    /// sound comes back as soon as it goes above zero. `scope` separates the
    /// identifiers of the tab bar, of the mosaic tiles and of the full screen
    /// (all three may be mounted at the same time).
    fn share_audio_controls(
        &self,
        key: &str,
        width: f32,
        scope: &str,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = self.palette;
        let (muted, volume) = self.share_audio(key);
        let shown = if muted { 0. } else { volume };
        let cell = self.share_bounds_cell(&format!("volume:{scope}:{key}"));
        let bounds_key = format!("share-volume-{scope}-{key}");
        let regler = {
            let cle = key.to_owned();
            let cell = cell.clone();
            move |this: &mut Self, x: Pixels, window: &mut Window, cx: &mut Context<Self>| {
                let Some(bounds) = *cell.borrow() else {
                    return;
                };
                let largeur = f32::from(bounds.size.width).max(1.);
                let ratio = ((f32::from(x) - f32::from(bounds.origin.x)) / largeur).clamp(0., 1.);
                let (volume, coupe_apres) = volume_et_coupure(ratio);
                this.act(UiAction::SetShareVolume(cle.clone(), volume), window, cx);
                let coupe = this.share_audio(&cle).0;
                if coupe != coupe_apres {
                    this.act(UiAction::SetShareMute(cle.clone(), coupe_apres), window, cx);
                }
            }
        };
        let au_clic = regler.clone();
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .flex_shrink_0()
            .child(
                self.bare_control(
                    SharedString::from(format!("share-mute-{scope}-{key}")),
                    UiAction::SetShareMute(key.to_owned(), !muted),
                    cx,
                )
                .relative()
                .p_0()
                .rounded_none()
                .hover(|s| s.opacity(0.8))
                .text_color(if muted { p.error } else { p.text })
                .child(self.record_bounds(&format!("share-mute-{scope}-{key}")))
                .child(
                    Icon::new(if muted {
                        IconName::VolumeOff
                    } else {
                        IconName::Volume2
                    })
                    .size(px(16.)),
                )
                .tooltip(move |window, cx| {
                    gpui_component::tooltip::Tooltip::new(if muted {
                        t("gpui.ui.unmute_share_audio")
                    } else {
                        t("gpui.ui.mute_share_audio")
                    })
                    .build(window, cx)
                }),
            )
            .child(
                div()
                    .id(SharedString::from(format!("share-volume-{scope}-{key}")))
                    .relative()
                    .w(px(width))
                    .h(px(18.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .child(self.record_bounds(&bounds_key))
                    .child(
                        canvas(
                            move |bounds, _, _| {
                                *cell.borrow_mut() = Some(bounds);
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .inset_0(),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(4.))
                            .rounded(px(2.))
                            .bg(p.highest)
                            .flex()
                            .child(
                                div()
                                    .h_full()
                                    .rounded(px(2.))
                                    .bg(p.accent)
                                    .flex_none()
                                    .w(relative(shown)),
                            ),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(px(3.))
                            .left(px((shown * width - 6.).clamp(0., width - 12.)))
                            .size(px(12.))
                            .rounded_full()
                            .bg(p.text),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            au_clic(this, event.position.x, window, cx);
                        }),
                    )
                    .on_mouse_move(
                        cx.listener(move |this, event: &MouseMoveEvent, window, cx| {
                            if event.pressed_button == Some(MouseButton::Left) {
                                regler(this, event.position.x, window, cx);
                            }
                        }),
                    )
                    .tooltip(|window, cx| {
                        gpui_component::tooltip::Tooltip::new(t("gpui.ui.share_volume"))
                            .build(window, cx)
                    }),
            )
    }

    /// Browser-like tab bar: one tab per share (the active one carries sound
    /// and volume), then the controls separated by thin rules. When floating,
    /// it also serves as a handle.
    fn share_tab_bar(
        &self,
        cles: &[String],
        floating: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let mosaic = self.preferences.layout.share_mosaic && cles.len() > 1;
        let active = self.active_share_key();
        let mut bar = div()
            .id("share-handle")
            .flex_shrink_0()
            .w_full()
            .h(px(40.))
            .bg(p.surface)
            .flex()
            .when(floating, |d| d.cursor(CursorStyle::ClosedHand))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    if floating {
                        this.share_gesture = Some(ShareGesture {
                            origin: event.position,
                            rect: this.preferences.layout.share_rect,
                            resize: false,
                        });
                        #[cfg(debug_assertions)]
                        frame_trace::log(
                            "SPRESS",
                            &format!(
                                "{:.1} {:.1} {:.1} {:.1}",
                                f32::from(event.position.x),
                                f32::from(event.position.y),
                                this.preferences.layout.share_rect[0],
                                this.preferences.layout.share_rect[1]
                            ),
                        );
                        cx.stop_propagation();
                    }
                }),
            );
        for (idx, key) in cles.iter().enumerate() {
            // In mosaic no tab is "selected": each tile carries its own sound
            // settings.
            let selected = active.as_deref() == Some(key.as_str()) && !mosaic;
            let (muted, _) = self.share_audio(key);
            let mut tab = div()
                .id(SharedString::from(format!("share-tab-{key}")))
                .relative()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(16.))
                .text_size(px(13.))
                .cursor_pointer()
                .text_color(if selected { p.text } else { p.muted })
                .when(selected, |d| d.bg(p.high).font_weight(FontWeight::SEMIBOLD))
                .on_click(cx.listener(move |this, _, window, cx| {
                    // Choosing a tab = going back to the simple view on this
                    // share, except when floating, where the mosaic stays.
                    this.share_index = idx;
                    if this.preferences.layout.share_mosaic && !floating {
                        this.act(
                            UiAction::LayoutOption("share-mosaic", "off".into()),
                            window,
                            cx,
                        );
                    }
                    this.sync_video_view();
                    cx.notify();
                }))
                .child(self.record_bounds(&format!("share-tab-{key}")))
                .child(Icon::new(IconName::Screen).size(px(16.)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(self.share_name(key)),
                );
            if selected {
                tab = tab.child(self.share_audio_controls(key, 72., "tab", cx).pl(px(12.)));
            } else {
                tab = tab.child(
                    div()
                        .flex_shrink_0()
                        .when(muted, |d| d.text_color(p.error))
                        .child(
                            Icon::new(if muted {
                                IconName::VolumeOff
                            } else {
                                IconName::Volume2
                            })
                            .size(px(16.)),
                        ),
                );
            }
            // Underline of the active tab and separating rule: two layers,
            // since GPUI only has one border colour per box.
            tab = tab
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .h(px(2.))
                        .when(selected, |d| d.bg(p.accent)),
                )
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .right_0()
                        .w(px(1.))
                        .bg(p.outline_variant),
                );
            bar = bar.child(tab);
        }
        let bouton = |id: SharedString,
                      icon: IconName,
                      action: UiAction,
                      on: bool,
                      tip: &'static str,
                      cx: &mut Context<Self>| {
            self.control(id, action, cx)
                .px(px(10.))
                .rounded_none()
                .border_l_1()
                .border_color(p.outline_variant)
                .when(on, |d| d.bg(p.secondary_container).text_color(p.text))
                .child(Icon::new(icon).size(px(16.)))
                .tooltip(move |window, cx| {
                    gpui_component::tooltip::Tooltip::new(t(tip)).build(window, cx)
                })
        };
        if cles.len() > 1 {
            bar = bar.child(bouton(
                "share-mosaic".into(),
                IconName::Mosaic,
                UiAction::LayoutOption("share-mosaic", if mosaic { "off" } else { "on" }.into()),
                mosaic,
                "gpui.ui.mosaic",
                cx,
            ));
        }
        // Cameras and shares in a single broadcast, even without a camera: the
        // stream selector lives in the meeting card.
        let mut meeting_button = bouton(
            "share-meeting".into(),
            IconName::Float,
            UiAction::MeetingToggleMode,
            self.meeting.mode != meeting::MeetingMode::Closed,
            "camera.floatPip",
            cx,
        );
        if self.preview_mode {
            meeting_button = meeting_button
                .relative()
                .child(self.record_bounds("share-meeting"));
        }
        bar = bar.child(meeting_button);
        if let Some(key) = active.as_ref().filter(|_| !mosaic) {
            let hidden = self.hidden_shares.contains(key);
            bar = bar.child(bouton(
                SharedString::from(format!("hide-{key}")),
                if hidden {
                    IconName::EyeOff
                } else {
                    IconName::Eye
                },
                UiAction::HideShare(key.clone()),
                hidden,
                if hidden {
                    "screenShare.showVideo"
                } else {
                    "gpui.ui.hide_video"
                },
                cx,
            ));
        }
        // Is the position of the user's mouse shared?
        let cursor = self.preferences.layout.share_cursor;
        let mut cursor_button = bouton(
            "share-cursor".into(),
            if cursor {
                IconName::Mouse
            } else {
                IconName::MouseOff
            },
            UiAction::LayoutOption("share-cursor", if cursor { "off" } else { "on" }.into()),
            cursor,
            "gpui.ui.share_my_cursor",
            cx,
        );
        // The harness turns the setting off and on again with a real click.
        if self.preview_mode {
            cursor_button = cursor_button
                .relative()
                .child(self.record_bounds("share-cursor"));
        }
        bar = bar.child(cursor_button);
        let mut dock = bouton(
            "share-float".into(),
            if floating {
                IconName::Minimize
            } else {
                IconName::Float
            },
            if floating {
                UiAction::LayoutOption("share-dock", "inline".into())
            } else {
                UiAction::ShareFloat
            },
            false,
            if floating {
                "gpui.ui.embed"
            } else {
                "gpui.ui.float"
            },
            cx,
        );
        // The harness targets the button by its action, never by a distance to
        // the edge: the controls of the bar move.
        if floating && self.preview_mode {
            dock = dock.relative().child(self.record_bounds("share-dock"));
        }
        bar = bar.child(dock);
        if let Some(key) = active.as_ref() {
            if !mosaic && !floating {
                bar = bar.child(bouton(
                    SharedString::from(format!("fullscreen-{key}")),
                    IconName::Expand,
                    UiAction::ShareFullscreen(key.clone()),
                    false,
                    "gpui.ui.fullscreen",
                    cx,
                ));
            }
            // In mosaic, the overlay takes the whole grid.
            let mut pip = bouton(
                SharedString::from(format!("pip-{key}")),
                IconName::NativePip,
                if mosaic {
                    UiAction::PipMany(cles.to_vec())
                } else {
                    UiAction::Pip(key.clone())
                },
                false,
                "gpui.ui.pip",
                cx,
            );
            if self.preview_mode {
                pip = pip.relative().child(self.record_bounds("share-pip"));
            }
            bar = bar.child(pip);
        }
        bar
    }

    /// Surface of a share: picture (or "hidden" fallback) and full screen
    /// button on hover. The pointers of the viewers are not painted there: the
    /// overlay of the sharer already embeds them in the video.
    fn share_media(
        &self,
        key: &String,
        frame: Option<&Arc<RenderImage>>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let group = SharedString::from(format!("share-media-{key}"));
        let hidden = self.hidden_shares.contains(key);
        let placeholder = self.stream_placeholder(key);
        div()
            // An identifier makes the surface "stateful": hover and departure
            // of the pointer.
            .id(SharedString::from(format!("share-tile-{key}")))
            .group(group.clone())
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .bg(rgb(0x05060a))
            .flex()
            .items_center()
            .justify_center()
            // `absolute` + `inset_0`: a canvas without a size measures 0×0 and
            // the mouse would have no surface to convert.
            .child(
                canvas(
                    {
                        let cell = self.share_bounds_cell(key);
                        move |bounds, _, _| {
                            *cell.borrow_mut() = Some(bounds);
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .on_hover({
                let voice = self.backend.voice.clone();
                let cle = key.clone();
                move |hovered, _, _| {
                    if !*hovered {
                        voice.publish_cursor_hide(cle.clone());
                    }
                }
            })
            .map(|d| self.share_pointer(d, key, cx))
            .when(hidden, |d| {
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_2()
                        .text_color(self.palette.muted)
                        .child(Icon::new(IconName::EyeOff).size(px(28.)))
                        .child(div().text_xs().child(t("gpui.ui.share_video_hidden"))),
                )
            })
            .when(!hidden, |d| {
                match frame {
                    // `ScaleDown`: the picture shrinks to fit but never grows
                    // beyond its resolution.
                    Some(frame) => d.child(
                        img(frame.clone())
                            .w_full()
                            .h_full()
                            .object_fit(ObjectFit::ScaleDown),
                    ),
                    None => d.child(
                        div()
                            .id(SharedString::from(format!("share-placeholder-{key}")))
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(6.))
                            .text_size(px(12.))
                            .text_color(self.palette.muted)
                            .when(self.preview_mode, |column| {
                                column.child(self.record_bounds(&format!(
                                    "share-placeholder-{key}"
                                )))
                            })
                            .child(placeholder),
                    ),
                }
            })
            .when(self.preview_mode, |d| {
                d.child(self.record_bounds(&format!("share-media-{key}")))
            })
            // Full screen button laid on the video, visible on hover.
            .when(!hidden, |d| {
                d.child(
                    self.bare_control(
                        SharedString::from(format!("expand-{key}")),
                        UiAction::ShareFullscreen(key.clone()),
                        cx,
                    )
                    .absolute()
                    .right(px(10.))
                    .bottom(px(10.))
                    .size(px(38.))
                    .rounded_full()
                    .bg(rgba(0x00000080))
                    .hover(|s| s.bg(rgba(0x000000bf)))
                    .text_color(rgb(0xffffff))
                    .opacity(0.)
                    .group_hover(group, |s| s.opacity(1.))
                    .child(Icon::new(IconName::Expand).size(px(16.)))
                    .tooltip(|window, cx| {
                        gpui_component::tooltip::Tooltip::new(t("gpui.ui.fullscreen"))
                            .build(window, cx)
                    }),
                )
            })
    }

    pub(super) fn render_shares(&self, floating: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let cles = self.share_keys();
        let mosaic = self.preferences.layout.share_mosaic && cles.len() > 1;
        let root = div()
            .size_full()
            .bg(rgb(0x000000))
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(self.share_tab_bar(&cles, floating, cx));
        // Folded: everything is in a window, or the picture is hidden. A strip
        // under the tabs says so, and the chat gets the rest.
        if self.share_panel_collapsed() {
            let hidden: Vec<String> = if mosaic {
                cles.clone()
            } else {
                self.active_share_key().into_iter().collect()
            }
            .into_iter()
            .filter(|key| self.hidden_shares.contains(key))
            .collect();
            let mut strip = div()
                .flex_1()
                .min_h_0()
                .w_full()
                .px(px(16.))
                .flex()
                .items_center()
                .gap(px(12.))
                .bg(p.card)
                .text_color(p.muted)
                .text_size(px(13.));
            if hidden.is_empty() {
                strip = strip
                    .child(Icon::new(IconName::NativePip).size(px(18.)))
                    .child(div().flex_1().min_w_0().child(t("gpui.ui.share_in_window")));
            } else {
                strip = strip
                    .child(Icon::new(IconName::EyeOff).size(px(18.)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(t("gpui.ui.share_video_hidden_detail")),
                    )
                    .child(
                        div()
                            .id("share-show-video")
                            .flex_shrink_0()
                            .px(px(12.))
                            .py(px(6.))
                            .rounded_full()
                            .cursor_pointer()
                            .bg(p.accent)
                            .text_color(p.on_accent)
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .hover(|s| s.opacity(0.9))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                for key in &hidden {
                                    this.act(UiAction::HideShare(key.clone()), window, cx);
                                }
                            }))
                            .child(t("screenShare.showVideo")),
                    );
            }
            return root.child(strip).into_any_element();
        }
        if mosaic {
            // One tile per share: header (name, sound) and picture. Two columns
            // up to four streams, then an almost square grid: no visible limit,
            // all the lines stay bounded by the height of the panel.
            let columns = if cles.len() > 4 {
                (cles.len() as f32).sqrt().ceil() as usize
            } else {
                2
            };
            let mut tiles: Vec<AnyElement> = Vec::new();
            for key in cles.iter() {
                let frame = self.stream_frame(key);
                tiles.push(
                    div()
                        .flex_1()
                        .min_w_0()
                        .min_h_0()
                        .h_full()
                        .flex()
                        .flex_col()
                        .rounded(px(10.))
                        .overflow_hidden()
                        .border_1()
                        .border_color(p.outline_variant)
                        .bg(p.surface)
                        .child(
                            div()
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .px(px(8.))
                                .py(px(4.))
                                .text_size(px(12.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.text)
                                .child(Icon::new(IconName::Screen).size(px(16.)))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .child(self.share_name(key)),
                                )
                                .child(
                                    self.share_audio_controls(key, 64., "mosaic", cx)
                                        .gap(px(6.)),
                                ),
                        )
                        .child(self.share_media(key, frame.as_ref(), cx))
                        .when(self.preview_mode, |tile| {
                            tile.relative()
                                .child(self.record_bounds(&format!("share-mosaic-{key}")))
                        })
                        .into_any_element(),
                );
            }
            let mut grid = div()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(8.))
                .p(px(8.))
                .bg(rgb(0x05060a));
            let mut iter = tiles.into_iter();
            while let Some(first) = iter.next() {
                let mut row = div()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .flex()
                    .gap(px(8.))
                    .child(first);
                for _ in 1..columns {
                    match iter.next() {
                        Some(next) => row = row.child(next),
                        None => break,
                    }
                }
                grid = grid.child(row);
            }
            return root.child(grid).into_any_element();
        }
        // Simple view: the picture edge to edge, chevrons and counter to go
        // from one share to another when there are several.
        let Some(key) = self.active_share_key() else {
            return root.into_any_element();
        };
        let frame = self.stream_frame(&key);
        let mut media = self.share_media(&key, frame.as_ref(), cx);
        if cles.len() > 1 {
            let position = cles.iter().position(|k| *k == key).unwrap_or(0);
            let chevron = |id: &'static str,
                           icon: IconName,
                           pas: i32,
                           tip: &'static str,
                           cx: &mut Context<Self>| {
                self.bare_control(id, UiAction::ShareStep(pas), cx)
                    .absolute()
                    .top(relative(0.5))
                    .mt(px(-19.))
                    .size(px(38.))
                    .rounded_full()
                    .bg(rgba(0x00000080))
                    .hover(|s| s.bg(rgba(0x000000bf)))
                    .text_color(rgb(0xffffff))
                    .child(Icon::new(icon).size(px(22.)))
                    .tooltip(move |window, cx| {
                        gpui_component::tooltip::Tooltip::new(t(tip)).build(window, cx)
                    })
            };
            media = media
                .child(
                    chevron(
                        "share-prev",
                        IconName::ChevronLeft,
                        -1,
                        "screenShare.prevShare",
                        cx,
                    )
                    .left(px(8.)),
                )
                .child(
                    chevron(
                        "share-next",
                        IconName::ChevronRight,
                        1,
                        "screenShare.nextShare",
                        cx,
                    )
                    .right(px(8.)),
                )
                .child(
                    div()
                        .absolute()
                        .top(px(8.))
                        .left_0()
                        .right_0()
                        .flex()
                        .justify_center()
                        .child(
                            div()
                                .px(px(8.))
                                .py(px(2.))
                                .rounded_full()
                                .bg(rgba(0x00000080))
                                .text_color(rgb(0xffffff))
                                .text_xs()
                                .child(format!("{}/{}", position + 1, cles.len())),
                        ),
                );
        }
        root.child(media).into_any_element()
    }

    pub(super) fn floating_share(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let size = window.viewport_size();
        let rect = crate::layout::share_rect(
            self.preferences.layout.share_rect,
            f32::from(size.width) - 24.,
            f32::from(size.height) - 24.,
        );
        #[cfg(debug_assertions)]
        frame_trace::log(
            "SCARD",
            &format!("{:.1} {:.1} {:.1} {:.1}", rect[0], rect[1], rect[2], rect[3]),
        );
        self.preferences.layout.share_rect = rect;
        div()
            .id("share-floating-card")
            // The floating share covers the timeline: without `occlude`, a
            // click on the video would reach the link of the message below and
            // the wheel would scroll the chat.
            .occlude()
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .absolute()
            .left(px(rect[0] + 12.))
            .top(px(rect[1] + 12.))
            .w(px(rect[2]))
            .h(px(rect[3]))
            .rounded(px(20.))
            .border_1()
            .border_color(self.palette.border)
            .shadow_lg()
            .overflow_hidden()
            .child(self.record_bounds("share-floating"))
            .child(self.render_shares(true, cx))
            .child(
                div()
                    .id("share-size")
                    .absolute()
                    .bottom_0()
                    .right_0()
                    .size(px(20.))
                    .cursor(CursorStyle::ResizeUpLeftDownRight)
                    .text_color(self.palette.accent)
                    .child("◢")
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, _, cx| {
                            this.share_gesture = Some(ShareGesture {
                                origin: event.position,
                                rect: this.preferences.layout.share_rect,
                                resize: true,
                            });
                            cx.stop_propagation();
                        }),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn move_share(
        &mut self,
        event: &MouseMoveEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(gesture) = &self.share_gesture else {
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            self.share_gesture = None;
            self.persist();
            return;
        }
        let size = window.viewport_size();
        let rect = share_rect_at(
            gesture,
            event.position,
            (f32::from(size.width), f32::from(size.height)),
        );
        #[cfg(debug_assertions)]
        frame_trace::log(
            "SMOVE",
            &format!(
                "{:.1} {:.1} {:.1} {:.1}",
                f32::from(event.position.x),
                f32::from(event.position.y),
                rect[0],
                rect[1]
            ),
        );
        if self.preferences.layout.share_rect == rect {
            return;
        }
        self.preferences.layout.share_rect = rect;
        cx.notify();
    }

    /// Ends the gesture at the real position of the release (moves of the last
    /// frame lost by `on_mouse_move`). True when there was a gesture.
    pub(super) fn release_share(
        &mut self,
        position: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(gesture) = self.share_gesture.take() else {
            return false;
        };
        let size = window.viewport_size();
        let rect = share_rect_at(
            &gesture,
            position,
            (f32::from(size.width), f32::from(size.height)),
        );
        if self.preferences.layout.share_rect != rect {
            self.preferences.layout.share_rect = rect;
            cx.notify();
        }
        true
    }
}

impl SionApp {
    /// Displayed name of a share: the name in the room when it is known,
    /// otherwise the local part of the Matrix identifier (`@lea:sion.fr` →
    /// "lea"). Never the complete identifier, which is unreadable.
    pub(super) fn share_name(&self, key: &str) -> String {
        if key.starts_with("camera:") {
            return self.camera_display_name(key);
        }
        for details in self.details.values() {
            if let Some(person) = details.membres.iter().find(|person| person.user_id == key)
                && !person.display_name.trim().is_empty() {
                    return person.display_name.clone();
                }
        }
        key.trim_start_matches('@')
            .split(':')
            .next()
            .filter(|name| !name.is_empty())
            .unwrap_or(key)
            .to_owned()
    }

    /// Displayed name of a camera: "You" for the published local track,
    /// otherwise the name of the member of the room. The complete key (with the
    /// device suffix) stays the identity of the stream; only the resolution is
    /// shortened.
    pub(super) fn camera_display_name(&self, key: &str) -> String {
        for details in self.details.values() {
            if let Some(name) = camera_member_name(key, &details.membres) {
                return name;
            }
        }
        camera_fallback_name(key, t("camera.you"))
    }

    /// Share in full screen: the picture alone on a black background, closed by
    /// Escape or by the button. No frame, no panel around.
    pub(super) fn render_share_fullscreen(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(key) = self.fullscreen_share.as_ref() else {
            return div().into_any_element();
        };
        let frame = self.stream_frame(key);
        let placeholder = self.stream_placeholder(key);
        div()
            .id("share-fullscreen")
            .absolute()
            .inset_0()
            .occlude()
            .bg(rgb(0x000000))
            .flex()
            .items_center()
            .justify_center()
            .map(|d| self.share_pointer(d, key, cx))
            .child(
                canvas(
                    {
                        let cell = self.share_bounds_cell(key);
                        move |bounds, _, _| {
                            *cell.borrow_mut() = Some(bounds);
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .child(match frame {
                Some(frame) => div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        img(frame)
                            .w_full()
                            .h_full()
                            .object_fit(ObjectFit::ScaleDown),
                    ),
                None => div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(13.))
                    .text_color(rgb(0xffffff))
                    .child(placeholder),
            })
            .child(
                div()
                    .absolute()
                    .top_3()
                    .right_3()
                    .flex()
                    .gap_1()
                    .items_center()
                    .child(
                        div()
                            .px_3()
                            .py_1()
                            .rounded_full()
                            .bg(rgba(0x000000aa))
                            .text_color(rgb(0xffffff))
                            .text_xs()
                            .child(self.share_name(key)),
                    )
                    .child(
                        self.icon_button(
                            ("fs-close", 0u32),
                            IconName::X,
                            UiAction::ShareFullscreen(key.clone()),
                            cx,
                        )
                        .small(),
                    ),
            )
            .child(
                div()
                    .absolute()
                    .bottom_3()
                    .left_3()
                    .flex()
                    .gap_2()
                    .items_center()
                    .px_3()
                    .py_2()
                    .rounded(px(8.))
                    .bg(rgba(0x000000aa))
                    // Same sound + volume pair as the tile: the slider of the
                    // full screen acts on the real gain, it is not a mere
                    // drawing.
                    .child(self.share_audio_controls(key, 120., "fs", cx)),
            )
            .into_any_element()
    }
}

/// Resolves the name of a camera from the members of a room. The device suffix
/// of the LiveKit identity (`@user:server:DEVICE`) is only removed for the
/// resolution; the complete key stays that of the stream.
pub(super) fn camera_member_name(
    key: &str,
    members: &[sion_matrix::MembreSalon],
) -> Option<String> {
    let identity = key.strip_prefix("camera:")?;
    let user = crate::voice::matrix_user_id_of(identity);
    members
        .iter()
        .find(|person| person.user_id == user)
        .map(|person| person.display_name.trim())
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
}

/// Fallback without a known member: "You" for the local track, otherwise the
/// local part of the Matrix identifier. Never `camera` nor the complete
/// identifier.
pub(super) fn camera_fallback_name(key: &str, you: &str) -> String {
    if key == crate::camera::PREVIEW_KEY {
        return you.to_owned();
    }
    let identity = key.strip_prefix("camera:").unwrap_or(key);
    crate::voice::matrix_user_id_of(identity)
        .trim_start_matches('@')
        .split(':')
        .next()
        .filter(|name| !name.is_empty())
        .unwrap_or(identity)
        .to_owned()
}

/// Sending a pointer or a click only makes sense on a picture really displayed:
/// setting enabled, tile not replaced by the PiP, video not hidden and frame
/// present (a suspended picture has no pixels left, so no coordinates to
/// normalise).
fn pointer_surface_allows(
    cursor_shared: bool,
    pip_open: bool,
    hidden: bool,
    has_frame: bool,
) -> bool {
    cursor_shared && !pip_open && !hidden && has_frame
}

impl SionApp {
    /// Cell where the render puts the screen rectangle of the tile. One cell
    /// shared per key: the `canvas` fills it at each pass, the mouse move reads
    /// it again.
    pub(super) fn share_bounds_cell(
        &self,
        key: &str,
    ) -> Rc<std::cell::RefCell<Option<Bounds<Pixels>>>> {
        let mut cellules = self.share_bounds.borrow_mut();
        cellules.entry(key.to_owned()).or_default().clone()
    }

    /// Converts the mouse into coordinates normalised on the PICTURE AREA (not
    /// on the whole tile). With `ObjectFit::ScaleDown` the stream is centred
    /// and black bars surround it: publishing coordinates relative to the whole
    /// tile would produce an offset on the side of the sharer. `None` when the
    /// picture is not really displayed (setting off, PiP, hidden or suspended
    /// video) or when the pointer is in the bars.
    fn share_content_point(
        &self,
        key: &str,
        position: Point<Pixels>,
    ) -> Option<(f32, f32)> {
        if !pointer_surface_allows(
            self.preferences.layout.share_cursor,
            self.pips.contains_key(key),
            self.hidden_shares.contains(key),
            self.videos.contains_key(key),
        ) {
            return None;
        }
        let bounds = self
            .share_bounds
            .borrow()
            .get(key)
            .and_then(|cellule| *cellule.borrow())?;
        let (tile_w, tile_h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        if tile_w <= 1. || tile_h <= 1. {
            return None;
        }
        let frame = self.videos.get(key)?;
        let sz = frame.size(0);
        let fw = sz.width.0 as f32;
        let fh = sz.height.0 as f32;
        // Picture area (ScaleDown = contain without enlarging), to normalise
        // relative to the content, not to the black bars.
        let (img_w, img_h, off_x, off_y) = if fw > 0. && fh > 0. {
            let scale = (tile_w / fw).min(tile_h / fh).min(1.);
            let iw = fw * scale;
            let ih = fh * scale;
            (iw, ih, (tile_w - iw) / 2., (tile_h - ih) / 2.)
        } else {
            (tile_w, tile_h, 0., 0.)
        };
        // Coordinates of the pointer in the tile (pixels).
        let rel_x = f32::from(position.x) - f32::from(bounds.origin.x);
        let rel_y = f32::from(position.y) - f32::from(bounds.origin.y);
        let x = (rel_x - off_x) / img_w;
        let y = (rel_y - off_y) / img_h;
        // Outside the picture area (black bars): do not publish.
        ((0. ..=1.).contains(&x) && (0. ..=1.).contains(&y)).then_some((x, y))
    }

    /// Sends the pointer and the clicks made over a share to its owner. A click
    /// is only published when the picture is really displayed: the shared guard
    /// covers the panel, the mosaic, the floating card and the full screen,
    /// which all go through here.
    fn share_pointer(&self, surface: Stateful<Div>, key: &str, cx: &mut Context<Self>) -> Stateful<Div> {
        let buttons = [
            (MouseButton::Left, "left"),
            (MouseButton::Right, "right"),
            (MouseButton::Middle, "middle"),
        ];
        let share = key.to_owned();
        let surface = surface.on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
            this.publish_share_cursor(&share, event.position, cx);
        }));
        buttons.into_iter().fold(surface, |surface, (button, name)| {
            let share = key.to_owned();
            surface.on_mouse_down(
                button,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    this.publish_share_click(&share, event.position, name, cx);
                }),
            )
        })
    }
    pub(super) fn publish_share_click(
        &self,
        key: &str,
        position: Point<Pixels>,
        button: &str,
        _cx: &mut Context<Self>,
    ) {
        let Some((x, y)) = self.share_content_point(key, position) else {
            return;
        };
        self.backend
            .voice
            .publish_click(key.to_owned(), button.to_string(), x, y);
    }

    pub(super) fn publish_share_cursor(
        &self,
        key: &str,
        position: Point<Pixels>,
        _cx: &mut Context<Self>,
    ) {
        let Some((x, y)) = self.share_content_point(key, position) else {
            return;
        };
        let now = Instant::now();
        if let Some(dernier) = self.cursor_sent.get()
            && now.duration_since(dernier) < std::time::Duration::from_millis(50) {
                return;
            }
        self.cursor_sent.set(Some(now));
        let nom = self
            .profile_name
            .clone()
            .unwrap_or_else(|| self.user_id().to_string());
        self.backend.voice.publish_cursor(key.to_owned(), nom, x, y);
    }
}

impl SionApp {
    /// True when the share panel has nothing left to show in large: all the
    /// shares are in a window, or all the pictures are hidden. The area then
    /// shrinks to a bar and the chat takes the room back.
    pub(super) fn share_panel_collapsed(&self) -> bool {
        let cles = self.share_keys();
        if cles.is_empty() {
            return true;
        }
        // In simple view, only the active tab counts: its hidden picture folds
        // the panel.
        if self.preferences.layout.share_mosaic && cles.len() > 1 {
            cles.iter().all(|key| self.hidden_shares.contains(key))
        } else {
            self.active_share_key()
                .is_some_and(|key| self.hidden_shares.contains(&key))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        camera_fallback_name, camera_member_name, pointer_surface_allows, volume_et_coupure,
    };

    #[test]
    fn le_pointeur_ne_part_que_sur_une_image_affichee_et_activee() {
        assert!(pointer_surface_allows(true, false, false, true));
        // Setting OFF, picture in the PiP, hidden video or suspended picture:
        // neither a position nor a click must be sent.
        assert!(!pointer_surface_allows(false, false, false, true));
        assert!(!pointer_surface_allows(true, true, false, true));
        assert!(!pointer_surface_allows(true, false, true, true));
        assert!(!pointer_surface_allows(true, false, false, false));
    }

    fn membre(user_id: &str, display_name: &str) -> sion_matrix::MembreSalon {
        sion_matrix::MembreSalon {
            user_id: user_id.into(),
            display_name: display_name.into(),
            avatar_url: None,
            power_level: 0,
            presence: None,
        }
    }

    #[test]
    fn le_nom_d_une_camera_retire_le_suffixe_d_appareil_pour_la_resolution_seulement() {
        let membres = vec![membre("@alice:sion.test", "Alice")];
        assert_eq!(
            camera_member_name("camera:@alice:sion.test:APPAREIL", &membres).as_deref(),
            Some("Alice"),
            "le suffixe d'appareil ne doit pas empêcher la résolution"
        );
        assert_eq!(
            camera_member_name("camera:@alice:sion.test", &membres).as_deref(),
            Some("Alice")
        );
    }

    #[test]
    fn le_nom_d_une_camera_ignore_un_pseudo_vide_et_ne_montre_jamais_l_identifiant() {
        let membres = vec![membre("@alice:sion.test", "  ")];
        assert_eq!(
            camera_member_name("camera:@alice:sion.test", &membres),
            None,
            "un nom vide ne doit pas gagner"
        );
        assert_eq!(
            camera_fallback_name("camera:@alice:sion.test:APPAREIL", "Toi"),
            "alice",
            "le repli est la partie locale, jamais l'identité complète"
        );
        assert_eq!(
            camera_fallback_name("camera:@bob:sion.test", "Toi"),
            "bob"
        );
        assert_eq!(
            camera_fallback_name("camera:inconnu", "Toi"),
            "inconnu"
        );
    }

    #[test]
    fn la_piste_locale_porte_le_libelle_toi_et_jamais_camera() {
        assert_eq!(
            camera_fallback_name(crate::camera::PREVIEW_KEY, "Toi"),
            "Toi"
        );
        assert_ne!(
            camera_fallback_name(crate::camera::PREVIEW_KEY, "Toi"),
            "camera"
        );
        assert_eq!(
            camera_member_name(crate::camera::PREVIEW_KEY, &[]),
            None,
            "l'aperçu local ne se résout pas comme un membre"
        );
    }

    #[test]
    fn le_curseur_de_volume_coupe_a_zero_et_reactive_au_dessus() {
        assert_eq!(volume_et_coupure(0.), (0., true));
        let (volume, coupe) = volume_et_coupure(0.5);
        assert_eq!(volume, 0.5);
        assert!(!coupe);
        let (volume, coupe) = volume_et_coupure(1.4);
        assert_eq!(volume, 1.);
        assert!(!coupe);
        let (volume, coupe) = volume_et_coupure(-0.2);
        assert_eq!(volume, 0.);
        assert!(coupe);
    }
}
