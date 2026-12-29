use super::*;

impl SionApp {
    /// Geometry shared by the card and its click witness (preview): centre of
    /// the content area, under the header of the room, limited width.
    pub(super) fn error_banner_geometry(&self, window: &Window) -> (f32, f32, f32) {
        let viewport = window.viewport_size();
        let viewport_width = f32::from(viewport.width);
        let viewport_height = f32::from(viewport.height);
        let (main, header) = {
            let bounds = self.module_bounds.borrow();
            (bounds.get("main").copied(), bounds.get("header").copied())
        };
        let (content_left, content_width, content_top) = main
            .map(|area| {
                (
                    f32::from(area.left()),
                    f32::from(area.size.width),
                    f32::from(area.top()),
                )
            })
            .unwrap_or((0., viewport_width, 0.));
        // Card at the centre of the content area, never a full-width strip: at
        // most 78 % and 520 px, with a 12 px margin on each side even in a
        // narrow window.
        let width = (content_width * 0.78)
            .clamp(240., 520.)
            .min((content_width - 24.).max(180.));
        let left = (content_left + (content_width - width) / 2.)
            .clamp(8., (viewport_width - width - 8.).max(8.));
        // Under the header of the room (so under the title bar of the window),
        // so as not to cover its controls; falls back to the top of the content
        // area when no header is painted (sign-in).
        let top = header
            .map(|area| f32::from(area.bottom()) + 8.)
            .unwrap_or(content_top + 8.)
            .max(8.)
            .min((viewport_height - 96.).max(8.));
        (left, top, width)
    }

    /// Global error banner: a compact, opaque, non-modal card at the top of the
    /// content area, under the header of the room.
    ///
    /// Sets the message of the banner. Each call opens a generation: the same
    /// message set again (second click too early) starts a complete delay
    /// instead of inheriting what was left of the old one.
    pub(super) fn set_error(&mut self, message: String) {
        self.error = Some(message);
        self.error_generation += 1;
    }

    /// Removes the banner (Close or end of the delay) and its preview probes.
    pub(super) fn dismiss_error(&mut self) {
        self.error = None;
        self.error_hovered = false;
        self.forget_preview_bounds("global-error");
        self.forget_preview_bounds("error-message");
        self.forget_preview_bounds("dismiss-error");
        self.forget_preview_bounds("error-banner-witness");
    }

    /// Disappearance timer, armed once per displayed message. It counts down in
    /// steps of 100 ms when not hovered and stops by itself when the message
    /// changes or is closed in the meantime.
    fn schedule_error_dismissal(&mut self, error: &str, window: &mut Window, cx: &mut Context<Self>) {
        let key = (self.error_generation, error.to_owned());
        if self.error_timer.as_ref() == Some(&key) {
            return;
        }
        self.error_timer = Some(key);
        let delay = error_display_time(error);
        #[cfg(debug_assertions)]
        let delay = match (self.preview_mode, self.error_dismiss_ms) {
            (false, _) => delay,
            (true, Some(ms)) => Duration::from_millis(ms),
            (true, None) => return,
        };
        let generation = self.error_generation;
        let message = error.to_owned();
        cx.spawn_in(window, async move |view, cx| {
            let step = Duration::from_millis(100);
            let mut remaining = delay;
            loop {
                cx.background_executor().timer(step).await;
                let alive = view.update(cx, |this, cx| {
                    if this.error_generation != generation
                        || this.error.as_deref() != Some(message.as_str())
                    {
                        return false;
                    }
                    if this.error_hovered {
                        return true;
                    }
                    remaining = remaining.saturating_sub(step);
                    if !remaining.is_zero() {
                        return true;
                    }
                    this.dismiss_error();
                    cx.notify();
                    false
                });
                if !matches!(alive, Ok(true)) {
                    return;
                }
            }
        })
        .detach();
    }

    /// The click in the card is intercepted at `mouse_down`, before the root
    /// handler that closes the administration outside its panel: closing the
    /// error must neither close an open surface nor cancel a request.
    /// `DismissError` only erases `self.error`.
    pub(super) fn render_error_banner(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(error) = self.error.clone() else {
            return div().into_any_element();
        };
        self.schedule_error_dismissal(&error, window, cx);
        let p = self.palette;
        let (left, top, width) = self.error_banner_geometry(window);
        div()
            .id("global-error-card")
            .absolute()
            .top(px(top))
            .left(px(left))
            .w(px(width))
            .p(px(12.))
            .rounded(px(14.))
            .border_1()
            .border_color(p.on_error.opacity(0.22))
            .bg(p.error)
            .text_color(p.on_error)
            .shadow_lg()
            .occlude()
            // The root handler closes the administration on `mouse_down` in the
            // bubble phase: stopping it here keeps the click in the card from
            // reaching this listener or an equivalent ancestor.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .on_hover(cx.listener(|this, hovered: &bool, _, _| this.error_hovered = *hovered))
            .flex()
            .items_start()
            .gap_3()
            .child(
                div()
                    .id("global-error-message")
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .max_h(px(132.))
                    .overflow_y_scroll()
                    .text_size(px(13.))
                    .line_height(relative(1.35))
                    .child(error)
                    .child(self.record_bounds("error-message")),
            )
            .child(
                self.bare_control("dismiss-error", UiAction::DismissError, cx)
                    .relative()
                    .flex_shrink_0()
                    .px(px(12.))
                    .py(px(6.))
                    .min_h(px(32.))
                    .rounded(px(10.))
                    .bg(p.on_error)
                    .text_color(p.error)
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .hover(move |style| style.bg(p.on_error.opacity(0.88)))
                    .child(t("common.close"))
                    .child(self.record_bounds("dismiss-error")),
            )
            .child(self.record_bounds("global-error"))
            .into_any_element()
    }

    /// Preview witness: ordinary button at the same z, painted under the card.
    /// The harness checks that no click in the card reaches it, so that an
    /// interactive control placed below stays intact.
    #[cfg(debug_assertions)]
    pub(super) fn render_error_witness(&mut self, window: &mut Window) -> AnyElement {
        if !self.preview_mode || self.error.is_none() {
            return div().into_any_element();
        }
        let (left, top, width) = self.error_banner_geometry(window);
        let path = self.backend.directory.join("preview-error-witness.json");
        div()
            .id("error-banner-witness")
            .absolute()
            .top(px(top))
            .left(px(left))
            .w(px(width))
            .h(px(48.))
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |_, _, _| {
                let _ = std::fs::write(&path, "clicked");
            })
            .child(self.record_bounds("error-banner-witness"))
            .into_any_element()
    }
}

/// Reading time of the banner: 6 s for a short message, 60 ms per character
/// beyond that, 15 s at most. Hovering suspends the countdown.
pub(super) fn error_display_time(message: &str) -> Duration {
    let chars = message.chars().count() as u64;
    Duration::from_millis((4_000 + chars * 60).clamp(6_000, 15_000))
}

#[cfg(test)]
mod tests {
    use super::error_display_time;
    use std::time::Duration;

    #[test]
    fn short_messages_stay_six_seconds_and_long_ones_at_most_fifteen() {
        assert_eq!(error_display_time("Erreur."), Duration::from_secs(6));
        let cooldown = "Attends quelques secondes avant de relancer un mème.";
        let time = error_display_time(cooldown);
        assert!(time > Duration::from_secs(6) && time < Duration::from_secs(8), "{time:?}");
        assert_eq!(error_display_time(&"x".repeat(2_000)), Duration::from_secs(15));
    }
}
