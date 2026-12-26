//! Screen share options window.
//!
//! Each setting is saved when its control is used: "Cancel" therefore reverts
//! nothing, it only closes the window without starting. The controls go through
//! `ToggleSetting` / `SettingValue` and the screen index, the window only keeps
//! "editing" and the folded "Advanced settings" locally. "Start" starts the
//! share, "Apply" applies during a share (sound without a restart, video
//! published again on the existing capture, restart only when the screen
//! changes).

use super::*;

/// Local state of the window. The values live in `Preferences`; only the fold
/// and the opening mode are here.
#[derive(Debug, Clone, Copy)]
pub(super) struct ShareOptions {
    /// Opened during a share: the main button becomes "Apply".
    pub editing: bool,
    pub advanced_open: bool,
}

/// The "Screen to share" block only exists on Windows: on Linux the ScreenCast
/// portal chooses by itself, and so does the system picker on macOS.
fn share_monitor_picker(platform: &str) -> bool {
    platform == "windows"
}

/// The "main" monitor is the one whose origin is (0, 0).
fn monitor_is_primary(x: f32, y: f32) -> bool {
    x == 0. && y == 0.
}

/// Label of the main button: "Start the share" or "Apply".
fn share_confirm_label(editing: bool) -> &'static str {
    if editing {
        "screenShare.apply"
    } else {
        "screenShare.start"
    }
}

impl SionApp {
    /// Opens the options window. Without an active share it starts; during a
    /// share (⚙ of the header or ⋯ menu) it applies.
    pub(super) fn open_share_options(&mut self, editing: bool) {
        let editing = editing && self.voice.sharing;
        self.share_options = Some(ShareOptions {
            editing,
            advanced_open: settings_parity::partage_reglages_avances(
                &self.preferences.share_quality_mode,
            ),
        });
    }

    pub(super) fn close_share_options(&mut self) {
        self.share_options = None;
    }

    /// "Start the share" / "Apply". The preferences are already up to date
    /// (each control writes them): all that is left is to start, or to apply to
    /// the capture in progress.
    pub(super) fn confirm_share_options(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(options) = self.share_options.take() else {
            return;
        };
        {
            if options.editing {
                self.share_applied += 1;
                #[cfg(debug_assertions)]
                if self.preview_mode {
                    self.preview_share_applied();
                } else {
                    self.backend
                        .voice
                        .dispatch(crate::voice::VoiceCommand::ApplyShare);
                }
                #[cfg(not(debug_assertions))]
                self.backend
                    .voice
                    .dispatch(crate::voice::VoiceCommand::ApplyShare);
            } else {
                self.share_confirmed += 1;
                #[cfg(debug_assertions)]
                if self.preview_mode {
                    self.preview_share_started();
                } else {
                    self.backend
                        .voice
                        .dispatch(crate::voice::VoiceCommand::Share);
                }
                #[cfg(not(debug_assertions))]
                self.backend
                    .voice
                    .dispatch(crate::voice::VoiceCommand::Share);
            }
        }
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// In preview mode there is no LiveKit session: simulate the state that the
    /// engine would publish so that the harness checks the "No sound" badge,
    /// the edit ⚙ and the restart while editing. This does not prove a real
    /// publication.
    #[cfg(debug_assertions)]
    fn preview_share_started(&mut self) {
        self.voice.sharing = true;
        self.voice.share_starting = false;
        self.voice.share_audio_missing = !self.preferences.share_system_audio;
    }

    #[cfg(debug_assertions)]
    fn preview_share_applied(&mut self) {
        self.voice.sharing = true;
        self.voice.share_starting = false;
        self.voice.share_audio_missing = !self.preferences.share_system_audio;
    }

    /// State of the window for `preview-interactions.json`: the harness reads
    /// what the UI believes, not only the drawn rectangle.
    #[cfg(debug_assertions)]
    pub(super) fn share_options_status(&self) -> Value {
        json!({
            "open": self.share_options.is_some(),
            "editing": self.share_options.as_ref().is_some_and(|o| o.editing),
            "advanced": self.share_options.as_ref().is_some_and(|o| o.advanced_open),
            "sharing": self.voice.sharing,
            "starting": self.voice.share_starting,
            "audio_missing": self.voice.share_audio_missing,
            "confirmed": self.share_confirmed,
            "applied": self.share_applied,
            "source_index": self.preferences.share_source_index,
            "quality_mode": self.preferences.share_quality_mode.clone(),
            "codec": self.preferences.share_codec.clone(),
            "resolution": self.preferences.share_resolution,
            "framerate": self.preferences.share_framerate,
            "audio": self.preferences.share_system_audio,
            "cursor_overlay": self.preferences.share_cursor_overlay,
        })
    }

    /// Codec shown, codecs offered and advice, in the settings and before a share.
    pub(super) fn share_codec_field(&self) -> (String, Vec<(String, UiAction)>, String) {
        let codecs = [
            ("auto", "screenShare.codecAuto"),
            ("av1", "screenShare.codecAv1"),
            ("h264", "screenShare.codecH264"),
            ("vp9", "screenShare.codecVp9"),
            ("vp8", "screenShare.codecVp8"),
        ];
        let selected = codecs
            .iter()
            .find(|(id, _)| *id == self.preferences.share_codec)
            .map(|(_, key)| t(key).to_owned())
            .unwrap_or_else(|| t("screenShare.codecAuto").to_owned());
        let choices = codecs
            .iter()
            .map(|(id, key)| {
                (
                    t(key).to_owned(),
                    UiAction::SettingValue("share-codec", (*id).into()),
                )
            })
            .collect();
        let hint = if self.preferences.share_codec == "auto" {
            let pick =
                crate::screenshare_options::resolve_share_codec("auto", false).to_uppercase();
            t_args("screenShare.codecHintAuto", &[("pick", pick)])
        } else {
            t(match self.preferences.share_codec.as_str() {
                "av1" => "screenShare.codecHintAv1",
                "h264" => "screenShare.codecHintH264",
                "vp9" => "screenShare.codecHintVp9",
                _ => "screenShare.codecHintVp8",
            })
            .to_owned()
        };
        (selected, choices, hint)
    }

    fn share_options_select(
        &self,
        id: &str,
        label: String,
        choices: Vec<(String, UiAction)>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // The window is 360 px wide (24 px margin on each side): 238 px of
        // label leave room for the chevron and the margin, and a long label is
        // cut by a real ellipsis instead of overflowing the field. Same recipe
        // as `settings_select` (shared helper `components.rs::panel_select`).
        const LABEL_WIDTH: f32 = 238.;
        self.panel_select(
            id,
            label,
            choices,
            LABEL_WIDTH,
            id,
            &format!("{id}-label"),
            cx,
        )
    }

    /// Options window, rendered at the root of the window like that of the
    /// spaces: scrim, an outside click closes it, an inside click does not.
    pub(super) fn render_share_options(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(options) = self.share_options else {
            return div().into_any_element();
        };
        let p = self.palette;
        let custom =
            settings_parity::partage_reglages_avances(&self.preferences.share_quality_mode);
        let mut body = div()
            .id("share-options-body")
            .flex()
            .flex_col()
            .gap(px(14.))
            .px(px(24.))
            .pt(px(22.))
            .pb(px(6.))
            // Without `flex_1`/`min_h_0`, the area keeps the height of its
            // content and the panel crops it: nothing overflows, the wheel is
            // inert.
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(
                div()
                    .relative()
                    .text_size(px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.text)
                    .child(t("screenShare.title"))
                    .child(self.record_bounds("share-options-title")),
            );

        // Windows only: list of the screens, the index is remembered.
        if share_monitor_picker(std::env::consts::OS) {
            let displays = cx.displays();
            if !displays.is_empty() {
                body = body.child(
                    div()
                        .text_size(px(12.))
                        .text_color(p.muted)
                        .child(t("screenShare.monitor")),
                );
                let mut list = div().flex().flex_col().gap(px(6.));
                for (index, display) in displays.iter().enumerate() {
                    let bounds = display.bounds();
                    let primary =
                        monitor_is_primary(f32::from(bounds.origin.x), f32::from(bounds.origin.y));
                    let selected = self.preferences.share_source_index as usize == index;
                    let hover = if selected {
                        self.hover_fill(p.accent_container)
                    } else {
                        p.high
                    };
                    let mut libelle = t_args(
                        "screenShare.monitorN",
                        &[("n", (index + 1).to_string())],
                    );
                    if primary {
                        libelle.push_str(" · ");
                        libelle.push_str(t("screenShare.monitorPrimary"));
                    }
                    list = list.child(
                        self.bare_control(
                            SharedString::from(format!("share-options-monitor-{index}")),
                            UiAction::ShareMonitor(index),
                            cx,
                        )
                        .relative()
                        .w_full()
                        .justify_between()
                        .px(px(12.))
                        .py(px(8.))
                        .rounded(px(10.))
                        .border_2()
                        .border_color(if selected {
                            p.accent
                        } else {
                            gpui::transparent_black()
                        })
                        .bg(if selected {
                            p.accent_container
                        } else {
                            p.highest
                        })
                        .hover(move |style| style.bg(hover))
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(if selected {
                            p.on_accent_container
                        } else {
                            p.text
                        })
                        .child(div().min_w_0().text_ellipsis().child(libelle))
                        .child(
                            div()
                                .text_size(px(12.))
                                .font_weight(FontWeight::NORMAL)
                                .text_color(p.muted)
                                .child(format!(
                                    "{}×{}",
                                    f32::from(bounds.size.width).round() as i64,
                                    f32::from(bounds.size.height).round() as i64
                                )),
                        )
                        .child(self.record_bounds(&format!("share-options-monitor-{index}"))),
                    );
                }
                body = body.child(list).child(
                    div()
                        .text_size(px(11.))
                        .line_height(relative(1.4))
                        .text_color(p.outline)
                        .child(t("screenShare.monitorHint")),
                );
            }
        }

        // "Automatic quality" switch, in its card.
        body = body.child(
            div()
                .relative()
                .w_full()
                .px(px(12.))
                .py(px(10.))
                .rounded(px(12.))
                .bg(p.high)
                .child(self.record_bounds("share-options-auto-quality"))
                .child(self.settings_switch(
                    "share-auto-quality",
                    t("screenShare.autoQuality"),
                    Some("screenShare.autoQualityDesc"),
                    !custom,
                    cx,
                )),
        );

        // Video encoding: full-width selector + help following the codec.
        let (selected, choices, hint) = self.share_codec_field();
        body = body
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(p.muted)
                    .child(t("screenShare.codec")),
            )
            .child(self.share_options_select("share-options-codec", selected, choices, cx))
            .child(
                div()
                    .text_size(px(11.))
                    .line_height(relative(1.4))
                    .text_color(p.outline)
                    .child(hint),
            );

        // "Advanced settings" button, can be folded.
        body = body.child(
            self.control("share-options-advanced", UiAction::ShareOptionsAdvanced, cx)
                .relative()
                .w_full()
                .justify_between()
                .px(px(2.))
                .py(px(4.))
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.muted)
                .child(t("screenShare.advanced"))
                .child(if options.advanced_open { "⌃" } else { "⌄" })
                .child(self.record_bounds("share-options-advanced")),
        );

        if options.advanced_open {
            let mut bloc = div()
                .id("share-options-advanced-body")
                .relative()
                .flex()
                .flex_col()
                .gap(px(12.))
                .px(px(2.))
                .pb(px(2.))
                .child(self.record_bounds("share-options-advanced-body"));
            let resolutions = [("720", "720p"), ("1080", "1080p"), ("1440", "1440p")];
            let mut row = div().flex().gap_2();
            for (value, label) in resolutions {
                row = row.child(self.share_choice(
                    &format!("share-options-resolution-{value}"),
                    label,
                    UiAction::SettingValue("share-resolution", value.into()),
                    custom
                        && self.preferences.share_resolution == value.parse::<u32>().unwrap_or(0),
                    cx,
                ));
            }
            bloc = bloc
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(p.muted)
                        .child(t("screenShare.resolution")),
                )
                .child(row);
            let framerates = [5u32, 15, 30, 60];
            let mut row = div().flex().gap_2();
            for framerate in framerates {
                row = row.child(self.share_choice(
                    &format!("share-options-framerate-{framerate}"),
                    &format!("{framerate} fps"),
                    UiAction::SettingValue("share-framerate", framerate.to_string()),
                    custom && self.preferences.share_framerate == framerate,
                    cx,
                ));
            }
            bloc = bloc
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(p.muted)
                        .child(t("screenShare.framerate")),
                )
                .child(row)
                .child(
                    div()
                        .text_size(px(11.))
                        .line_height(relative(1.4))
                        .text_color(p.outline)
                        .child(t("screenShare.advancedHint")),
                );
            body = body.child(bloc);
        }

        // Sound of the share, then sliders of the viewers (box to tick, with
        // its explanation).
        body = body
            .child(
                div()
                    .w_full()
                    .px(px(10.))
                    .py(px(8.))
                    .rounded(px(10.))
                    .bg(p.high)
                    .child(self.settings_switch(
                        "share-audio",
                        t("screenShare.audio"),
                        None,
                        self.preferences.share_system_audio,
                        cx,
                    )),
            )
            .child(
                div()
                    .w_full()
                    .px(px(10.))
                    .py(px(8.))
                    .rounded(px(10.))
                    .bg(p.high)
                    .child(self.settings_switch(
                        "share-cursor-overlay",
                        t("screenShare.cursorOverlay"),
                        Some("screenShare.cursorOverlayDesc"),
                        self.preferences.share_cursor_overlay,
                        cx,
                    )),
            )
            .child(
                div()
                    .relative()
                    .text_size(px(11.))
                    .line_height(relative(1.4))
                    .text_color(p.outline)
                    .child(t(if custom {
                        "screenShare.hint"
                    } else {
                        "screenShare.autoHint"
                    }))
                    .child(self.record_bounds("share-options-hint")),
            );

        // Footer: Cancel (nothing to revert) and Start / Apply. Outside the
        // scrolling area: it stays visible when the content overflows.
        let footer = div()
            .flex()
            .flex_shrink_0()
            .justify_end()
            .gap(px(8.))
            .px(px(24.))
            .pt(px(12.))
            .pb(px(22.))
            .child(
                self.control("share-options-cancel", UiAction::ShareOptionsClose, cx)
                    .relative()
                    .px(px(16.))
                    .py(px(8.))
                    .min_h(px(36.))
                    .rounded(px(16.))
                    .bg(p.high)
                    .text_size(px(13.))
                    .text_color(p.text)
                    .child(t("common.cancel"))
                    .child(self.record_bounds("share-options-cancel")),
            )
            .child(
                self.filled_button(
                    "share-options-confirm",
                    t(share_confirm_label(options.editing)),
                    UiAction::ShareOptionsConfirm,
                    cx,
                )
                .relative()
                .rounded(px(16.))
                .px(px(16.))
                .child(self.record_bounds("share-options-confirm")),
            );

        let panel = div()
            .id("share-options-dialog")
            .w(px(360.))
            .max_w(relative(0.92))
            .max_h(relative(0.92))
            .relative()
            .rounded(px(20.))
            .border_1()
            .border_color(p.border)
            .bg(p.card)
            .overflow_hidden()
            .flex()
            .flex_col()
            // Neither the click nor the wheel in the window must reach the view
            // behind.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .child(self.record_bounds("share-options-dialog"))
            .child(self.with_scrollbar(
                "share-options-body",
                ScrollbarAxis::Vertical,
                body,
            ))
            .child(footer);

        self.modal_backdrop(
            "share-options-scrim",
            gpui::rgba(0x000000aa),
            Some(|this, _, _| this.close_share_options()),
            cx,
        )
        .flex()
        .items_center()
        .justify_center()
        .child(panel)
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{monitor_is_primary, share_confirm_label, share_monitor_picker};

    #[test]
    fn le_choix_de_l_ecran_n_existe_que_sur_windows() {
        // The monitor block is for Windows only; Linux (portal) and macOS
        // (system picker) never show it.
        assert!(share_monitor_picker("windows"));
        assert!(!share_monitor_picker("linux"));
        assert!(!share_monitor_picker("macos"));
        assert!(!share_monitor_picker(""));
    }

    #[test]
    fn l_ecran_principal_est_celui_a_l_origine() {
        // Main monitor: origin (0, 0).
        assert!(monitor_is_primary(0., 0.));
        assert!(!monitor_is_primary(1920., 0.));
        assert!(!monitor_is_primary(0., -1080.));
    }

    #[test]
    fn le_bouton_principal_dit_demarrer_ou_appliquer() {
        assert_eq!(share_confirm_label(false), "screenShare.start");
        assert_eq!(share_confirm_label(true), "screenShare.apply");
    }
}
