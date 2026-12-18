use super::*;
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) struct InlinePlayer {
    pub detached: bool,
    /// Son seul : lu dans la carte du message, sans image ni mini-lecteur.
    pub audio: bool,
    pub id: u64,
    pub room: String,
    pub event: String,
    pub attachment: String,
    pub url: String,
    pub name: String,
    pub request: Option<u64>,
    path: Option<PathBuf>,
    pending_pause: bool,
    pub player: Option<Arc<crate::media::Player>>,
    pub image: Option<Arc<RenderImage>>,
    #[cfg(debug_assertions)]
    frame_player: Option<u64>,
    pub error: Option<String>,
    pub fullscreen: bool,
    restore_fullscreen: bool,
    pub visible: bool,
    seen: Rc<Cell<bool>>,
    before_mute: f32,
    hover: Option<u64>,
    preview: Option<(u64, Arc<RenderImage>)>,
    preview_request: Option<u64>,
    pub preview_cancel: Option<Arc<AtomicBool>>,
}

pub(super) enum SeekDrag {
    Seek {
        bounds: Bounds<Pixels>,
        duration: u64,
        position: u64,
        /// La barre de la fenêtre du lecteur, pas celle du fil.
        popup: bool,
    },
    Volume {
        bounds: Bounds<Pixels>,
    },
}

fn fraction(position: Point<Pixels>, bounds: Bounds<Pixels>) -> f32 {
    ((f32::from(position.x - bounds.left())) / f32::from(bounds.size.width).max(1.)).clamp(0., 1.)
}
/// Pastille ronde des barres (position, volume) : elle glisse dans la piste,
/// sans en déborder au début ni à la fin.
fn media_knob(fraction: f32, color: Hsla) -> Div {
    div()
        .absolute()
        .top(px(4.))
        .left(relative(fraction))
        .ml(px(-12. * fraction))
        .size(px(12.))
        .rounded_full()
        .bg(color)
}
fn time(ms: u64) -> String {
    let seconds = ms / 1000;
    if seconds >= 3600 {
        format!(
            "{}:{:02}:{:02}",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        )
    } else {
        format!("{}:{:02}", seconds / 60, seconds % 60)
    }
}
// Same dimensions and reduction order as incrustation_lecteur::geometrie:
// shrink the volume gauge/buttons, then hide gauge, duration, position.
struct Controls {
    scale: f32,
    button: f32,
    margin: f32,
    gauge: Option<f32>,
    counter: Option<bool>,
    counter_width: f32,
}
fn controls(width: f32, height: f32, duration: u64) -> Controls {
    let scale = (height / 700.).clamp(1., 1.6);
    let w = width / scale;
    let margin = (w * 0.035).clamp(6., 12.);
    let ideal = 24f32.min(height / scale / 6.);
    let minimum = 17f32.min(ideal);
    let short = time(duration).len() as f32 * 6.;
    let full = short * 2. + 18.;
    let fixed = 2. * margin + 6.;
    let gauge_ideal = w - fixed - 3. * ideal - (15. + full);
    let possible = (w - fixed - (15. + full) - 32.) / 3.;
    let (button, gauge, counter, counter_width) = if gauge_ideal >= 32. {
        (ideal, Some(gauge_ideal.min(44.)), Some(true), full)
    } else if possible >= minimum {
        (possible.min(ideal), Some(32.), Some(true), full)
    } else {
        let (counter, text) = if (w - fixed - (5. + full)) / 3. >= minimum {
            (Some(true), full)
        } else if (w - fixed - (5. + short)) / 3. >= minimum {
            (Some(false), short)
        } else {
            (None, 0.)
        };
        (
            ((w - fixed - if counter.is_some() { 5. + text } else { 0. }) / 3.)
                .min(ideal)
                .max(4.),
            None,
            counter,
            text,
        )
    };
    Controls {
        scale,
        button: button * scale,
        margin: margin * scale,
        gauge: gauge.map(|v| v * scale),
        counter,
        counter_width: counter_width * scale,
    }
}
/// La fenêtre du lecteur n'a un cadre d'image que pour une vidéo.
pub(super) fn popup_has_video(player: &crate::media::Player) -> bool {
    player.info.width > 0 && player.info.height > 0
}
pub(super) fn video_height(width: f32, attachment: &sion_matrix::PieceJointe) -> f32 {
    match (attachment.width, attachment.height) {
        (Some(w), Some(h)) if w > 0 && h > 0 => (width * h as f32 / w as f32).clamp(120., 340.),
        _ => 240.,
    }
}

impl SionApp {
    pub(super) fn inline_matches(&self, room: &str, event: &str, attachment: &str) -> bool {
        self.inline
            .as_ref()
            .is_some_and(|p| p.room == room && p.event == event && p.attachment == attachment)
    }
    pub(super) fn open_inline(
        &mut self,
        room: String,
        event: String,
        attachment: String,
        url: String,
        name: String,
        audio: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(not(debug_assertions))]
        let _ = cx;
        if self.preferences.active_room.as_deref() != Some(&room) {
            return;
        }
        self.image_gallery = None;
        let detached = self.preview_message(&event).is_some();
        self.focus.focus(window, cx);
        self.stop_inline(window);
        self.stop_player(window);
        if let Some(request) = self.opening_media.take() {
            self.backend.dispatch(Action::CancelMedia(request));
        }
        if self
            .overlay
            .as_ref()
            .is_some_and(|o| matches!(o.kind, OverlayKind::Player(_) | OverlayKind::Image { .. }))
        {
            self.overlay = None;
        }
        let request = self.next_request();
        self.inline = Some(InlinePlayer {
            detached,
            audio,
            id: request,
            room,
            event,
            attachment,
            url: url.clone(),
            name: name.clone(),
            request: Some(request),
            path: None,
            pending_pause: false,
            player: None,
            image: None,
            #[cfg(debug_assertions)]
            frame_player: None,
            error: None,
            fullscreen: false,
            restore_fullscreen: false,
            visible: true,
            seen: Rc::new(Cell::new(false)),
            before_mute: self.preferences.video_volume.max(0.1),
            hover: None,
            preview: None,
            preview_request: None,
            preview_cancel: None,
        });
        #[cfg(debug_assertions)]
        if self.preview_mode {
            // Fichiers locaux du scénario des sons, servis comme le cache.
            if let Some(file) = url.strip_prefix("mxc://sion.test/fixture/") {
                let path = self.backend.directory.join(file);
                if path.is_file() {
                    self.receive(
                        Event::OpenFile {
                            request,
                            path,
                            name,
                        },
                        window,
                        cx,
                    );
                    return;
                }
            }
            let path = self.backend.directory.join("inline-fixture.mkv");
            if path.is_file() && url == "mxc://sion.test/inline-video" {
                self.receive(
                    Event::OpenFile {
                        request,
                        path,
                        name,
                    },
                    window,
                    cx,
                );
                return;
            }
            if url == "mxc://sion.test/inline-failure" {
                self.receive(
                    Event::MediaFailed {
                        request,
                        message: t("chat.videoPlayFailed").into(),
                    },
                    window,
                    cx,
                );
                return;
            }
            return; // Pending response fixture, never a real network request.
        }
        self.backend
            .dispatch(Action::OpenMedia { request, url, name });
    }
    pub(super) fn inline_file(&mut self, request: u64, path: PathBuf) -> bool {
        if !self
            .inline
            .as_ref()
            .is_some_and(|p| p.request == Some(request))
        {
            return false;
        }
        if let Some(p) = &mut self.inline {
            p.path = Some(path.clone());
        }
        self.start_inline_player(path, 0, false);
        true
    }
    fn start_inline_player(&mut self, path: PathBuf, offset: u64, paused: bool) {
        let request = self.next_request();
        let Some(p) = &mut self.inline else { return };
        if let Some(player) = p.player.take() {
            player.stop();
        }
        p.request = Some(request);
        p.pending_pause = paused;
        p.error = None;
        let gain = self.preferences.video_volume;
        let tx = self.backend.events.clone();
        self.backend.runtime.spawn_blocking(move || {
            let event =
                match crate::media::Player::open_with_state(path, offset, gain, true, tx.clone()) {
                    Ok(player) => Event::PlayerOpened { request, player },
                    Err(error) => Event::MediaFailed {
                        request,
                        message: error.to_string(),
                    },
                };
            let _ = tx.send_blocking(event);
        });
    }
    pub(super) fn inline_opened(
        &mut self,
        request: u64,
        player: Arc<crate::media::Player>,
    ) -> bool {
        let Some(p) = self.inline.as_mut().filter(|p| p.request == Some(request)) else {
            return false;
        };
        p.request = None;
        if let Some(error) = player.error() {
            p.error = Some(error);
            player.stop();
            return true;
        }
        // The volume may have changed while opening, including becoming mute.
        let _ = player.audio.set_gain(self.preferences.video_volume);
        player.set_paused(p.pending_pause);
        p.player = Some(player);
        true
    }
    pub(super) fn inline_failed(&mut self, request: u64, error: String) -> bool {
        let Some(p) = self.inline.as_mut().filter(|p| p.request == Some(request)) else {
            return false;
        };
        p.request = None;
        p.error = Some(error);
        true
    }
    pub(super) fn inline_tick(&mut self, id: u64, window: &mut Window) {
        let Some(p) = &mut self.inline else { return };
        let Some(player) = p.player.as_ref().filter(|player| player.id == id) else {
            return;
        };
        // Vidéo finie : retour à l'aperçu et à son ▶ rond, sans croix ni
        // mini-lecteur qui traînent (un son, lui, revient à 0:00 dans sa carte).
        if !p.audio && player.ended() && self.inline_drag.is_none() {
            self.stop_inline(window);
            return;
        }
        if let Some(mut next) = player.take_frame() {
            if let Some(old) = &p.image {
                if !Arc::get_mut(&mut next).is_some_and(|next| window.reuse_image(old, next)) {
                    let _ = window.drop_image(old.clone());
                }
            }
            p.image = Some(next);
            #[cfg(debug_assertions)]
            {
                p.frame_player = Some(id);
            }
        }
    }
    pub(super) fn stop_inline(&mut self, window: &mut Window) {
        self.inline_drag = None;
        if let Some(mut p) = self.inline.take() {
            if let Some(request) = p.request.take() {
                self.backend.dispatch(Action::CancelMedia(request));
            }
            if let Some(player) = p.player.take() {
                player.stop();
            }
            if let Some(cancel) = p.preview_cancel.take() {
                cancel.store(true, Ordering::Release);
            }
            for image in p.image.into_iter().chain(p.preview.map(|(_, image)| image)) {
                let _ = window.drop_image(image);
            }
            if p.restore_fullscreen && window.is_fullscreen() {
                window.toggle_fullscreen();
            }
        }
    }
    pub(super) fn pause_inline(&mut self) {
        let Some(player) = self.inline.as_ref().and_then(|p| p.player.clone()) else {
            return;
        };
        if player.ended() {
            self.seek_inline(0);
        } else {
            player.toggle_pause();
        }
    }
    pub(super) fn seek_inline(&mut self, position: u64) {
        let Some(p) = &self.inline else { return };
        let Some(player) = &p.player else { return };
        let position = position.min(player.info.duration_ms.saturating_sub(1));
        let path = player.path.clone();
        let paused = player.paused() && !player.ended();
        self.start_inline_player(path, position, paused);
    }
    pub(super) fn volume_inline(&mut self, gain: f32) {
        if !gain.is_finite() {
            return;
        }
        self.preferences.video_volume = gain.clamp(0., 1.5);
        if let Some(p) = &mut self.inline {
            if gain > 0. {
                p.before_mute = self.preferences.video_volume;
            }
            if let Some(player) = &p.player {
                let _ = player.audio.set_gain(self.preferences.video_volume);
            }
        }
        // Un seul volume pour les sons et vidéos : la fenêtre du lecteur suit.
        self.player_gain = self.preferences.video_volume;
        if let Some(Overlay {
            kind: OverlayKind::Player(player),
            ..
        }) = &self.overlay
        {
            let _ = player.audio.set_gain(self.player_gain);
        }
        self.persist();
    }
    pub(super) fn mute_inline(&mut self) {
        let gain = if self.preferences.video_volume > 0. {
            0.
        } else {
            self.inline.as_ref().map(|p| p.before_mute).unwrap_or(1.)
        };
        self.volume_inline(gain);
    }
    pub(super) fn fullscreen_inline(&mut self, window: &mut Window) {
        if let Some(p) = self.inline.as_mut().filter(|p| !p.audio) {
            p.fullscreen = !p.fullscreen;
            if p.fullscreen {
                p.restore_fullscreen = !window.is_fullscreen();
                if p.restore_fullscreen {
                    window.toggle_fullscreen();
                }
            } else {
                if p.restore_fullscreen && window.is_fullscreen() {
                    window.toggle_fullscreen();
                }
                p.restore_fullscreen = false;
            }
        }
    }
    pub(super) fn prepare_inline_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = &mut self.inline else { return };
        p.seen = Rc::new(Cell::new(false));
        let (seen, id) = (p.seen.clone(), p.id);
        let owner = cx.entity().downgrade();
        window.on_next_frame(move |_, cx| {
            let _ = owner.update(cx, |this, cx| {
                if let Some(p) = this.inline.as_mut().filter(|p| p.id == id) {
                    if p.visible != seen.get() {
                        p.visible = seen.get();
                        cx.notify();
                    }
                }
            });
        });
    }
    pub(super) fn inline_pointer(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match &mut self.inline_drag {
            Some(SeekDrag::Seek {
                bounds,
                duration,
                position: target,
                popup,
            }) => {
                *target = (fraction(position, *bounds) * *duration as f32) as u64;
                let (target, popup) = (*target, *popup);
                if !popup {
                    self.hover_inline(Some(target), window, cx);
                }
                cx.notify();
            }
            Some(SeekDrag::Volume { bounds }) => {
                let gain = fraction(position, *bounds) * 1.5;
                self.volume_inline(gain);
                cx.notify();
            }
            None => {}
        }
    }
    pub(super) fn inline_release(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = self.inline_drag.take() else {
            return;
        };
        match drag {
            SeekDrag::Seek {
                position,
                popup: true,
                ..
            } => self.seek_popup(position, window),
            SeekDrag::Seek { position, .. } => self.seek_inline(position),
            SeekDrag::Volume { .. } => {}
        }
        self.hover_inline(None, window, cx);
        cx.notify();
    }
    fn hover_inline(&mut self, target: Option<u64>, window: &mut Window, cx: &mut Context<Self>) {
        // Half-second thumbnails, one debounced, cancellable decode at a time.
        let target = target.map(|p| p / 500 * 500);
        let request = self.next_request();
        // Un son n'a pas de vignette à montrer au survol de la barre.
        let Some(p) = self.inline.as_mut().filter(|p| !p.audio) else {
            return;
        };
        if p.hover == target {
            return;
        }
        p.hover = target;
        p.preview_request = None;
        if let Some(cancel) = p.preview_cancel.take() {
            cancel.store(true, Ordering::Release);
        }
        if let Some((_, image)) = p.preview.take() {
            let _ = window.drop_image(image);
        }
        let Some(target) = target else { return };
        let Some(player) = &p.player else { return };
        let (path, id) = (player.path.clone(), p.id);
        let cancel = Arc::new(AtomicBool::new(false));
        p.preview_cancel = Some(cancel.clone());
        p.preview_request = Some(request);
        cx.spawn_in(window, async move |view, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(150))
                .await;
            let _ = view.update(cx, |this, _| {
                if cancel.load(Ordering::Acquire) {
                    return;
                }
                let tx = this.backend.events.clone();
                this.backend.runtime.spawn(async move {
                    static PREVIEWS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
                    let Ok(_permit) = PREVIEWS.acquire().await else {
                        return;
                    };
                    if cancel.load(Ordering::Acquire) {
                        return;
                    }
                    let image = tokio::task::spawn_blocking(move || {
                        crate::media::preview_frame(&path, target, &cancel).ok()
                    })
                    .await
                    .ok()
                    .flatten();
                    let _ = tx
                        .send(Event::InlinePreview {
                            session: id,
                            request,
                            position: target,
                            image,
                        })
                        .await;
                });
            });
        })
        .detach();
    }
    pub(super) fn inline_preview(
        &mut self,
        session: u64,
        request: u64,
        position: u64,
        image: Option<Arc<RenderImage>>,
        window: &mut Window,
    ) {
        let Some(p) = self.inline.as_mut().filter(|p| {
            p.id == session && p.preview_request == Some(request) && p.hover == Some(position)
        }) else {
            return;
        };
        if let Some((_, old)) = p.preview.take() {
            let _ = window.drop_image(old);
        }
        p.preview = image.map(|image| (position, image));
    }
    fn player_button(
        &self,
        id: &str,
        icon: IconName,
        title: &'static str,
        action: UiAction,
        side: f32,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let mut button = div()
            .id(SharedString::from(id.to_owned()))
            .size(px(side))
            .flex_shrink_0()
            .rounded(px(6.))
            .flex()
            .items_center()
            .justify_center()
            .text_color(rgb(0xffffff))
            .cursor_pointer()
            .hover(|s| s.bg(rgba(0xffffff28)))
            .tooltip(move |window, cx| {
                gpui_component::tooltip::Tooltip::new(title).build(window, cx)
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.focus.focus(window, cx);
                this.act(action.clone(), window, cx)
            }))
            .child(Icon::new(icon).size(px(side * 2. / 3.)));
        if self.preview_mode {
            button = button.child(self.record_bounds(id));
        }
        button
    }
    pub(super) fn render_inline_surface(
        &mut self,
        width: f32,
        height: f32,
        mode: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(p) = &self.inline else {
            return div().into_any_element();
        };
        let image = p.image.clone();
        let seen = p.seen.clone();
        let hide = mode == "row" && (p.fullscreen || !p.visible);
        let player = p.player.clone();
        let g = controls(
            width,
            height,
            player
                .as_ref()
                .map(|p| p.info.duration_ms)
                .unwrap_or_default(),
        );
        let error = p.error.clone();
        let loading = p.request.is_some();
        let fullscreen = p.fullscreen;
        let hover = p.hover;
        let preview = p
            .preview
            .as_ref()
            .filter(|(position, _)| Some(*position) == hover)
            .map(|(_, image)| image.clone());
        let play = UiAction::InlinePlay {
            room: p.room.clone(),
            event: p.event.clone(),
            attachment: p.attachment.clone(),
            url: p.url.clone(),
            name: p.name.clone(),
            audio: p.audio,
        };
        let mut surface = div()
            .id(SharedString::from(format!("inline-surface-{mode}")))
            .relative()
            .w(px(width))
            .h(px(height))
            .flex_shrink_0()
            .overflow_hidden()
            .rounded(px(8.))
            .bg(rgb(0x000000))
            .text_color(rgb(0xffffff))
            .on_click(cx.listener(|this, _, window, cx| {
                this.focus.focus(window, cx);
                this.act(UiAction::InlinePause, window, cx)
            }));
        if mode == "row" {
            surface = surface.child(
                canvas(
                    move |bounds, window, _| {
                        let clipped = bounds.intersect(&window.content_mask().bounds);
                        seen.set(
                            f32::from(clipped.size.width) > 40.
                                && f32::from(clipped.size.height) > 40.,
                        );
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            );
        }
        if self.preview_mode {
            surface = surface.child(self.record_bounds(&format!("inline-surface-{mode}")));
        }
        if hide {
            return surface
                .flex()
                .items_center()
                .justify_center()
                .child(div().text_xs().child(t("chat.videoInMiniPlayer")))
                .into_any_element();
        }
        if let Some(image) = image {
            surface = surface.child(
                img(image)
                    .absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(ObjectFit::Contain),
            );
        }
        if loading || error.is_some() {
            surface = surface.child(
                div()
                    .absolute()
                    .inset_0()
                    .bg(rgba(0x00000088))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .child(
                        div()
                            .px_4()
                            .text_xs()
                            .child(error.unwrap_or_else(|| t("chat.videoDownloading").into())),
                    )
                    .when(!loading, |d| {
                        d.child(self.button(
                            SharedString::from(format!("inline-retry-{mode}")),
                            t("chat.videoRetry"),
                            play,
                            cx,
                        ))
                    }),
            );
        }
        surface = surface.child(
            div()
                .absolute()
                .right(px(8. * g.scale))
                .top(px(8. * g.scale))
                .bg(rgba(0x00000088))
                .rounded(px(6.))
                .child(self.player_button(
                    &format!("inline-close-{mode}"),
                    IconName::X,
                    t("chat.closePlayer"),
                    UiAction::InlineClose,
                    24. * g.scale,
                    cx,
                )),
        );
        let Some(player) = player else {
            return surface.into_any_element();
        };
        let accent = self.palette.accent;
        let duration = player.info.duration_ms;
        let position = match self.inline_drag {
            Some(SeekDrag::Seek { position, .. }) => position,
            _ => player.position_ms(),
        };
        let fraction = if duration > 0 {
            (position as f32 / duration as f32).clamp(0., 1.)
        } else {
            0.
        };
        let seek_id = format!("inline-seek-{mode}");
        let seek_key = seek_id.clone();
        let hover_key = seek_id.clone();
        let mut seek = div()
            .id(SharedString::from(seek_id.clone()))
            .relative()
            .h(px(11. * g.scale))
            .w_full()
            .cursor_pointer()
            .child(self.record_bounds(&seek_id))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(3.5 * g.scale))
                    .h(px(3. * g.scale))
                    .rounded_full()
                    .bg(rgba(0xffffff55)),
            )
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top(px(3.5 * g.scale))
                    .h(px(3. * g.scale))
                    .w(relative(fraction))
                    .rounded_full()
                    .bg(accent),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.focus.focus(window, cx);
                    let bounds = this.module_bounds.borrow().get(&seek_key).copied();
                    if let Some(bounds) = bounds.filter(|_| duration > 0) {
                        this.inline_drag = Some(SeekDrag::Seek {
                            bounds,
                            duration,
                            position: 0,
                            popup: false,
                        });
                        this.inline_pointer(event.position, window, cx);
                    }
                }),
            )
            .on_mouse_move(
                cx.listener(move |this, event: &MouseMoveEvent, window, cx| {
                    if this.inline_drag.is_some() {
                        return;
                    }
                    let bounds = this.module_bounds.borrow().get(&hover_key).copied();
                    if let Some(bounds) = bounds {
                        this.hover_inline(
                            Some((fraction_at(event.position, bounds) * duration as f32) as u64),
                            window,
                            cx,
                        );
                        cx.notify();
                    }
                }),
            )
            .on_hover(cx.listener(|this, hover: &bool, window, cx| {
                if !*hover && this.inline_drag.is_none() {
                    this.hover_inline(None, window, cx);
                    cx.notify();
                }
            }));
        seek = seek.child(
            div()
                .absolute()
                .left(px((width - 2. * g.margin - 9. * g.scale) * fraction))
                .top(px(0.5 * g.scale))
                .size(px(9. * g.scale))
                .rounded_full()
                .bg(accent),
        );
        if let Some(target) = hover {
            let mut tooltip = div()
                .absolute()
                .bottom(px(17.))
                .left(px(((target as f32 / duration.max(1) as f32)
                    * (width - 20.)
                    - 80.)
                    .clamp(0., (width - 170.).max(0.))))
                .w(px(160.))
                .bg(rgb(0x111111))
                .rounded(px(6.))
                .p_1()
                .flex()
                .flex_col()
                .items_center();
            if let Some(image) = preview {
                tooltip = tooltip.child(
                    img(image)
                        .w(px(152.))
                        .h(px(86.))
                        .object_fit(ObjectFit::Contain),
                );
            }
            seek = seek.child(tooltip.child(div().text_xs().child(time(target))));
        }
        let volume_key = format!("inline-volume-{mode}");
        let volume_bounds = volume_key.clone();
        let volume_fraction = (self.preferences.video_volume / 1.5).clamp(0., 1.);
        let volume = div()
            .id(SharedString::from(volume_key.clone()))
            .relative()
            .w(px(g.gauge.unwrap_or(0.)))
            .h(px(g.button))
            .mx(px(5. * g.scale))
            .cursor_pointer()
            .flex_shrink_0()
            .child(self.record_bounds(&volume_key))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(g.button / 2. - 1.5 * g.scale))
                    .h(px(3. * g.scale))
                    .rounded_full()
                    .bg(rgba(0xffffff55)),
            )
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top(px(g.button / 2. - 1.5 * g.scale))
                    .h(px(3. * g.scale))
                    .w(relative(volume_fraction))
                    .rounded_full()
                    .bg(accent),
            )
            .child(
                div()
                    .absolute()
                    .left(px(
                        (g.gauge.unwrap_or(0.) - 9. * g.scale).max(0.) * volume_fraction
                    ))
                    .top(px(g.button / 2. - 4.5 * g.scale))
                    .size(px(9. * g.scale))
                    .rounded_full()
                    .bg(accent),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.focus.focus(window, cx);
                    let bounds = this.module_bounds.borrow().get(&volume_bounds).copied();
                    if let Some(bounds) = bounds {
                        this.inline_drag = Some(SeekDrag::Volume { bounds });
                        this.inline_pointer(event.position, window, cx);
                    }
                }),
            );
        let band_height = g.button * 38. / 24.;
        surface = surface.child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom_0()
                .h(px(band_height + 34. * g.scale))
                .bg(linear_gradient(
                    180.,
                    linear_color_stop(rgba(0x00000000), 0.),
                    linear_color_stop(rgba(0x000000cc), 1.),
                )),
        );
        let controls = div()
            .id(SharedString::from(format!("inline-controls-{mode}")))
            .absolute()
            .bottom_0()
            .left_0()
            .right_0()
            .px(px(g.margin))
            .pb(px(g.button * 3. / 24.))
            .flex()
            .flex_col()
            .when(self.preview_mode, |d| {
                d.child(self.record_bounds(&format!("inline-controls-{mode}")))
            })
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(seek)
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(
                        self.player_button(
                            &format!("inline-pause-{mode}"),
                            if player.paused() || player.ended() {
                                IconName::Play
                            } else {
                                IconName::Pause
                            },
                            if player.paused() || player.ended() {
                                t("chat.play")
                            } else {
                                t("chat.pause")
                            },
                            UiAction::InlinePause,
                            g.button,
                            cx,
                        )
                        .mr(px(2. * g.scale)),
                    )
                    .child(self.player_button(
                        &format!("inline-mute-{mode}"),
                        if self.preferences.video_volume == 0. {
                            IconName::VolumeOff
                        } else {
                            IconName::Volume2
                        },
                        t("chat.volume"),
                        UiAction::InlineMute,
                        g.button,
                        cx,
                    ))
                    .when(g.gauge.is_some(), |d| d.child(volume))
                    .when(g.counter.is_some(), |d| {
                        d.child(
                            div()
                                .ml(px(5. * g.scale))
                                .w(px(g.counter_width))
                                .flex_shrink_0()
                                .text_size(px((12. * g.scale).min(g.button * 0.62)))
                                .whitespace_nowrap()
                                .child(if g.counter == Some(true) {
                                    format!("{} / {}", time(position), time(duration))
                                } else {
                                    time(position)
                                }),
                        )
                    })
                    .child(div().flex_1().min_w_0())
                    .child(
                        self.player_button(
                            &format!("inline-fullscreen-{mode}"),
                            if fullscreen {
                                IconName::Minimize
                            } else {
                                IconName::Maximize
                            },
                            t("chat.fullscreen"),
                            UiAction::InlineFullscreen,
                            g.button,
                            cx,
                        )
                        .ml(px(4. * g.scale)),
                    ),
            );
        surface.child(controls).into_any_element()
    }
    /// Recherche dans la fenêtre du lecteur : le fichier est rouvert à la
    /// position voulue, comme le faisaient les boutons ±10 s.
    pub(super) fn seek_popup(&mut self, position: u64, window: &mut Window) {
        let Some(Overlay {
            kind: OverlayKind::Player(player),
            ..
        }) = &self.overlay
        else {
            return;
        };
        let offset = position.min(player.info.duration_ms.saturating_sub(1));
        let path = player.path.clone();
        self.stop_player(window);
        self.start_player_gain(path, offset, self.player_gain);
    }
    /// Barre de position des lecteurs du fil et de la fenêtre : piste fine,
    /// remplissage et pastille à l'accent, glissable. `start` : clic sur la
    /// barre d'un son encore jamais lancé, qui lance la lecture.
    #[allow(clippy::too_many_arguments)]
    fn media_seek_bar(
        &self,
        key: String,
        fraction: f32,
        duration: u64,
        popup: bool,
        start: Option<UiAction>,
        track: Hsla,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let accent = self.palette.accent;
        let bounds_key = key.clone();
        div()
            .id(SharedString::from(key.clone()))
            .relative()
            .flex_1()
            .min_w(px(40.))
            .h(px(20.))
            .cursor_pointer()
            .child(self.record_bounds(&key))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(8.))
                    .h(px(4.))
                    .rounded_full()
                    .bg(track),
            )
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top(px(8.))
                    .h(px(4.))
                    .w(relative(fraction))
                    .rounded_full()
                    .bg(accent),
            )
            .child(media_knob(fraction, accent))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.focus.focus(window, cx);
                    if let Some(action) = start.clone() {
                        this.act(action, window, cx);
                        return;
                    }
                    let bounds = this.module_bounds.borrow().get(&bounds_key).copied();
                    if let Some(bounds) = bounds.filter(|_| duration > 0) {
                        this.inline_drag = Some(SeekDrag::Seek {
                            bounds,
                            duration,
                            position: 0,
                            popup,
                        });
                        this.inline_pointer(event.position, window, cx);
                    }
                }),
            )
    }
    /// Jauge du volume partagé par les sons et les vidéos (0 à 150 %).
    fn media_volume_gauge(
        &self,
        key: String,
        width: f32,
        track: Hsla,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let gain = self.preferences.video_volume;
        let fraction = (gain / 1.5).clamp(0., 1.);
        let accent = self.palette.accent;
        let bounds_key = key.clone();
        div()
            .id(SharedString::from(key.clone()))
            .relative()
            .w(px(width))
            .h(px(20.))
            .flex_shrink_0()
            .cursor_pointer()
            .child(self.record_bounds(&key))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(8.))
                    .h(px(4.))
                    .rounded_full()
                    .bg(track),
            )
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top(px(8.))
                    .h(px(4.))
                    .w(relative(fraction))
                    .rounded_full()
                    .bg(accent),
            )
            .child(media_knob(fraction, accent))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.focus.focus(window, cx);
                    let bounds = this.module_bounds.borrow().get(&bounds_key).copied();
                    if let Some(bounds) = bounds {
                        this.inline_drag = Some(SeekDrag::Volume { bounds });
                        this.inline_pointer(event.position, window, cx);
                    }
                }),
            )
    }
    /// Bouton rond à l'accent : lecture, pause, ou attente du téléchargement.
    fn media_round_button(
        &self,
        key: String,
        playing: bool,
        loading: bool,
        action: UiAction,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let label = if playing {
            t("chat.pause")
        } else {
            t("chat.play")
        };
        let mut button = div()
            .id(SharedString::from(key.clone()))
            .size(px(40.))
            .flex_shrink_0()
            .rounded_full()
            .bg(p.accent)
            .text_color(p.on_accent)
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|s| s.opacity(0.88))
            .tooltip(move |window, cx| {
                gpui_component::tooltip::Tooltip::new(label).build(window, cx)
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.focus.focus(window, cx);
                this.act(action.clone(), window, cx)
            }))
            .child(if loading {
                gpui_component::spinner::Spinner::new()
                    .color(p.on_accent)
                    .into_any_element()
            } else {
                Icon::new(if playing {
                    IconName::Pause
                } else {
                    IconName::Play
                })
                .size(px(18.))
                .into_any_element()
            });
        if self.preview_mode {
            button = button.child(self.record_bounds(&key));
        }
        button
    }
    /// Haut-parleur : coupe le son ou remet le volume d'avant.
    fn media_mute_button(&self, key: String, color: Hsla, cx: &mut Context<Self>) -> Stateful<Div> {
        let mut button = div()
            .id(SharedString::from(key.clone()))
            .size(px(28.))
            .flex_shrink_0()
            .rounded(px(8.))
            .flex()
            .items_center()
            .justify_center()
            .text_color(color)
            .cursor_pointer()
            .hover(|s| s.bg(rgba(0xffffff1a)))
            .tooltip(|window, cx| {
                gpui_component::tooltip::Tooltip::new(t("chat.volume")).build(window, cx)
            })
            .on_click(cx.listener(|this, _, window, cx| {
                cx.stop_propagation();
                this.act(UiAction::InlineMute, window, cx)
            }))
            .child(
                Icon::new(if self.preferences.video_volume == 0. {
                    IconName::VolumeOff
                } else {
                    IconName::Volume2
                })
                .size(px(16.)),
            );
        if self.preview_mode {
            button = button.child(self.record_bounds(&key));
        }
        button
    }
    /// Carte d'un son dans le fil : ▶ rond, nom, barre, temps et volume.
    /// La lecture passe par le lecteur intégré des vidéos : un seul média à
    /// la fois, arrêt au changement de salon, volume partagé.
    pub(super) fn render_audio_card(
        &mut self,
        room: &str,
        event: &str,
        attachment: &sion_matrix::PieceJointe,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let id = attachment.id.clone();
        let active = self
            .inline
            .as_ref()
            .filter(|i| i.audio && i.room == room && i.event == event && i.attachment == id);
        let loading = active.is_some_and(|i| i.request.is_some());
        let failed = active.is_some_and(|i| i.error.is_some());
        let player = active.and_then(|i| i.player.clone());
        let playing = player
            .as_ref()
            .is_some_and(|pl| !pl.paused() && !pl.ended());
        let duration = player
            .as_ref()
            .map(|pl| pl.info.duration_ms)
            .unwrap_or_default();
        let position = match (&player, &self.inline_drag) {
            (
                Some(_),
                Some(SeekDrag::Seek {
                    position,
                    popup: false,
                    ..
                }),
            ) => *position,
            // Fin du son : retour au début, prêt à être relancé.
            (Some(pl), _) if pl.ended() => 0,
            (Some(pl), _) => pl.position_ms(),
            _ => 0,
        };
        let fraction = if duration > 0 {
            (position as f32 / duration as f32).clamp(0., 1.)
        } else {
            0.
        };
        let start = UiAction::InlinePlay {
            room: room.into(),
            event: event.into(),
            attachment: id.clone(),
            url: attachment.url.clone(),
            name: attachment.name.clone(),
            audio: true,
        };
        let toggle = if player.is_some() {
            UiAction::InlinePause
        } else if loading {
            UiAction::InlineClose
        } else {
            start.clone()
        };
        let time_text = if loading {
            t("chat.videoDownloading").to_owned()
        } else if duration > 0 {
            format!("{} / {}", time(position), time(duration))
        } else {
            time(position)
        };
        // Carte étroite : le curseur de volume cède la place, le haut-parleur reste.
        let gauge = (width >= 330.)
            .then(|| self.media_volume_gauge(format!("audio-volume-{id}"), 72., p.highest, cx));
        let seek = self.media_seek_bar(
            format!("audio-seek-{id}"),
            fraction,
            duration,
            false,
            (player.is_none() && !loading).then(|| start.clone()),
            p.highest,
            cx,
        );
        div()
            .id(SharedString::from(format!("audio-{id}")))
            .relative()
            .flex_shrink_0()
            .w(px(width))
            .rounded(px(12.))
            .p_3()
            .bg(p.card)
            .border_1()
            .border_color(p.border)
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(self.media_round_button(
                        format!("audio-play-{id}"),
                        playing,
                        loading,
                        toggle,
                        cx,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().text_ellipsis().child(attachment.name.clone()))
                            .child(
                                self.caption(format!(
                                    "{} · {}",
                                    attachment.mime_type,
                                    super::chat::format_bytes(attachment.size.max(0) as u64)
                                ))
                                .text_ellipsis(),
                            ),
                    )
                    .child(self.icon_button(
                        SharedString::from(format!("save-{id}")),
                        IconName::Download,
                        UiAction::Save(attachment.url.clone(), attachment.name.clone()),
                        cx,
                    )),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(seek)
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_xs()
                            .text_color(p.muted)
                            .whitespace_nowrap()
                            .child(time_text),
                    )
                    .child(self.media_mute_button(format!("audio-mute-{id}"), p.muted, cx))
                    .children(gauge),
            )
            .when(failed, |d| {
                d.child(
                    div()
                        .text_xs()
                        .text_color(p.error)
                        .child(t("chat.audioPlayFailed")),
                )
            })
    }
    /// Fenêtre du lecteur (fichier ouvert hors du fil) : la vidéo et sa bande
    /// de contrôles, celle du fil ; un son seul n'a que la rangée de la carte
    /// d'un son, sans cadre noir.
    pub(super) fn render_popup_player(
        &mut self,
        player: Arc<crate::media::Player>,
        video_height: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let body = self.popup_player_body(player, video_height, cx);
        // La fenêtre masque la racine : glisser la barre ou la jauge doit se
        // suivre et se relâcher ici aussi.
        div()
            .w_full()
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                this.inline_pointer(event.position, window, cx)
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, window, cx| this.inline_release(window, cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, window, cx| this.inline_release(window, cx)),
            )
            .child(body)
            .into_any_element()
    }
    fn popup_player_body(
        &mut self,
        player: Arc<crate::media::Player>,
        video_height: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let duration = player.info.duration_ms;
        let position = match &self.inline_drag {
            Some(SeekDrag::Seek {
                position,
                popup: true,
                ..
            }) => *position,
            _ if player.ended() => 0,
            _ => player.position_ms(),
        };
        let fraction = if duration > 0 {
            (position as f32 / duration as f32).clamp(0., 1.)
        } else {
            0.
        };
        let playing = !player.paused() && !player.ended();
        let counter = format!("{} / {}", time(position), time(duration));
        if !popup_has_video(&player) {
            let seek = self.media_seek_bar(
                "player-seek".into(),
                fraction,
                duration,
                true,
                None,
                p.highest,
                cx,
            );
            return div()
                .w_full()
                .flex()
                .items_center()
                .gap_3()
                .child(self.media_round_button(
                    "player-pause".into(),
                    playing,
                    false,
                    UiAction::PlayerPause,
                    cx,
                ))
                .child(seek)
                .child(
                    div()
                        .flex_shrink_0()
                        .text_xs()
                        .text_color(p.muted)
                        .whitespace_nowrap()
                        .child(counter),
                )
                .child(self.media_mute_button("player-mute".into(), p.muted, cx))
                .child(self.media_volume_gauge("player-volume".into(), 96., p.highest, cx))
                .into_any_element();
        }
        let image = self.player_image.clone();
        let seek = self.media_seek_bar(
            "player-seek".into(),
            fraction,
            duration,
            true,
            None,
            rgba(0xffffff4d).into(),
            cx,
        );
        div()
            .id("player-surface")
            .relative()
            .w_full()
            .h(px(video_height))
            .rounded_lg()
            .overflow_hidden()
            .bg(rgb(0x08090d))
            .text_color(rgb(0xffffff))
            .cursor_pointer()
            .on_click(
                cx.listener(|this, _, window, cx| this.act(UiAction::PlayerPause, window, cx)),
            )
            .children(
                self.preview_mode
                    .then(|| self.record_bounds("player-surface")),
            )
            .children(image.map(|image| {
                img(image)
                    .absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(ObjectFit::Contain)
            }))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .h(px(96.))
                    .bg(linear_gradient(
                        180.,
                        linear_color_stop(rgba(0x00000000), 0.),
                        linear_color_stop(rgba(0x000000cc), 1.),
                    )),
            )
            .child(
                div()
                    .id("player-controls")
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .px_3()
                    .pb_2()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .on_click(|_, _, cx| cx.stop_propagation())
                    // Rangée : dans la colonne, `flex_1` écraserait la hauteur.
                    .child(div().w_full().flex().child(seek))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(self.player_button(
                                "player-pause",
                                if playing {
                                    IconName::Pause
                                } else {
                                    IconName::Play
                                },
                                if playing {
                                    t("chat.pause")
                                } else {
                                    t("chat.play")
                                },
                                UiAction::PlayerPause,
                                32.,
                                cx,
                            ))
                            .child(self.media_mute_button(
                                "player-mute".into(),
                                rgb(0xffffff).into(),
                                cx,
                            ))
                            .child(self.media_volume_gauge(
                                "player-volume".into(),
                                72.,
                                rgba(0xffffff4d).into(),
                                cx,
                            ))
                            .child(div().ml_2().text_xs().whitespace_nowrap().child(counter)),
                    ),
            )
            .into_any_element()
    }
    pub(super) fn render_inline_floating(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Un son se joue dans sa carte : ni plein écran ni mini-lecteur.
        let Some(p) = self.inline.as_ref().filter(|p| !p.audio) else {
            return div().into_any_element();
        };
        if p.fullscreen {
            let width = f32::from(window.viewport_size().width);
            let height = f32::from(window.viewport_size().height);
            return div()
                .absolute()
                .inset_0()
                .bg(rgb(0x000000))
                .child(self.render_inline_surface(width, height, "full", cx))
                .into_any_element();
        }
        if p.visible {
            return div().into_any_element();
        }
        let bounds = self
            .module_bounds
            .borrow()
            .get("chat-message-list")
            .copied()
            .or_else(|| self.module_bounds.borrow().get("chat").copied());
        let bounds = bounds.unwrap_or(Bounds {
            origin: point(px(0.), px(0.)),
            size: window.viewport_size(),
        });
        let width = (f32::from(bounds.size.width) - 32.).clamp(120., 320.);
        let height = (f32::from(bounds.size.height) - 32.).clamp(110., 280.);
        div()
            .absolute()
            .left((bounds.right() - px(width + 16.)).max(px(0.)))
            .top((bounds.bottom() - px(height + 16.)).max(px(0.)))
            .child(self.render_inline_surface(width, height, "mini", cx))
            .into_any_element()
    }
}
fn fraction_at(position: Point<Pixels>, bounds: Bounds<Pixels>) -> f32 {
    fraction(position, bounds)
}

#[cfg(debug_assertions)]
impl SionApp {
    pub(super) fn popup_status(&self) -> Value {
        match &self.overlay {
            Some(Overlay {
                kind: OverlayKind::Player(player),
                title,
                ..
            }) => json!({
                "title":title,"video":popup_has_video(player),"paused":player.paused(),
                "ended":player.ended(),"position":player.position_ms(),
                "duration":player.info.duration_ms,"gain":self.player_gain,
            }),
            _ => Value::Null,
        }
    }
    pub(super) fn inline_status(&self) -> Value {
        self.inline.as_ref().map(|p|json!({
            "id":p.id,"audio":p.audio,"room":p.room,"event":p.event,"request":p.request,"error":p.error,
            "paused":p.player.as_ref().map(|p|p.paused()),"ended":p.player.as_ref().map(|p|p.ended()),
            "position":p.player.as_ref().map(|p|p.position_ms()),"duration":p.player.as_ref().map(|p|p.info.duration_ms),
            "player_id":p.player.as_ref().map(|p|p.id),"native":p.player.as_ref().map(|p|p.native_decoding()),
            "frame":p.image.is_some(),"visible":p.visible,"fullscreen":p.fullscreen,
            "frame_player":p.frame_player,
            "gain":self.preferences.video_volume,"hover":p.hover,"thumbnail":p.preview.is_some(),
            "popup_player":self.overlay.as_ref().is_some_and(|o|matches!(o.kind,OverlayKind::Player(_))),
        })).unwrap_or(Value::Null)
    }
}
