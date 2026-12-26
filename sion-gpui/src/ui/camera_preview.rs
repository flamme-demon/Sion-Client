//! Private preview dialog of the camera.
//!
//! The camera button turns nothing on: it opens this dialog, the engine starts
//! a **private** capture (`VoiceCommand::CameraPreview`) and only the "Enable"
//! action publishes the displayed attempt. Closing, Escape, the veil or a
//! change of room send `CameraStop` with the token of the attempt seen: no late
//! track survives the cancellation.
//!
//! The picture never goes through `videos`/`FrameMailbox`: it is read from
//! `VoiceService::camera_preview_frame()` and converted outside the GPUI
//! thread, a single conversion at a time, deduplicated by `PreviewFrame::seq`.

use super::*;
use gpui_component::menu::{DropdownMenu, PopupMenuItem};

/// Local state of the dialog. The phase, the attempt and the error come from
/// the engine (`VoiceSnapshot::camera_state`); nothing is duplicated here.
#[derive(Default)]
pub(super) struct CameraModal {
    pub selected: Option<String>,
    pub awaiting_publish: bool,
    /// Attempt and session requested by the current "Enable" click: only a
    /// `Published` ACK that carries both tokens closes the preview.
    pub publish: Option<(u64, u64)>,
    pub seq_seen: u64,
    /// Attempt whose picture is displayed: a change of attempt empties the
    /// previous picture.
    pub attempt_seen: u64,
    /// Effect revision of the displayed picture: a different preparation or
    /// commit removes the private copy without waiting for the next frame.
    pub revision_seen: u64,
    pub local_error: Option<String>,
    /// Effects panel open in the preview (by default: open when the camera is
    /// already published, closed in a private preview).
    pub effects_open: bool,
    /// Active tab: 0 background, 1 filter, 2 settings, 3 accessory.
    pub effects_tab: u8,
    /// Wake-up that cancels the preview pump. The channel closes when the
    /// dialog disappears (closing, departure, change of room), which wakes the
    /// task even when the engine sends no more picture.
    pub pump_cancel: tokio::sync::watch::Sender<u64>,
}

impl SionApp {
    /// Entry point of the camera button: nothing is ever published there. A
    /// camera already published is cut at the second click.
    pub(super) fn camera_button_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let status = self.voice.camera_state.clone();
        if status.published() {
            #[cfg(debug_assertions)]
            if self.preview_mode {
                self.preview_camera_counts[1] += 1;
                self.voice.camera = false;
                self.voice.camera_state = Default::default();
                self.preview_camera_write();
                cx.notify();
                return;
            }
            self.backend
                .voice
                .dispatch(crate::voice::VoiceCommand::CameraStop {
                    attempt: status.attempt,
                });
            return;
        }
        self.open_camera_modal(window, cx);
    }

    pub(super) fn open_camera_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.camera_modal.is_some() {
            return;
        }
        self.camera_modal_token = self.camera_modal_token.wrapping_add(1);
        let published = self.voice.camera_state.published();
        self.camera_modal = Some(CameraModal {
            selected: (!self.preferences.camera_device.is_empty())
                .then(|| self.preferences.camera_device.clone()),
            attempt_seen: self.voice.camera_state.attempt,
            effects_open: published,
            ..Default::default()
        });
        self.camera_devices_loading = true;
        self.camera_devices.clear();
        self.camera_effects_status_error = None;
        self.camera_effects_apply_error = None;
        self.drop_camera_image(window);
        // No default activation: the focus stays on the root, where the Tab
        // trap and the Escape of the window work.
        self.focus.focus(window, cx);
        #[cfg(debug_assertions)]
        if self.preview_mode {
            self.preview_camera_open(window, cx);
            cx.notify();
            return;
        }
        {
            self.backend
                .voice
                .dispatch(crate::voice::VoiceCommand::CameraDevices);
            let phase = self.voice.camera_state.phase;
            if !phase.active() {
                self.backend
                    .voice
                    .dispatch(crate::voice::VoiceCommand::CameraPreview(None));
            }
            self.spawn_camera_preview_pump(window, cx);
        }
        if published {
            self.start_camera_effects_poll(window, cx);
        }
        cx.notify();
    }

    /// ✦ entry of the published local tile: same dialog, panel open, without
    /// restarting the capture nor the track.
    pub(super) fn open_camera_effects(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.camera_modal.is_none() {
            self.open_camera_modal(window, cx);
        }
        if let Some(modal) = self.camera_modal.as_mut() {
            modal.effects_open = true;
        }
        self.start_camera_effects_poll(window, cx);
        cx.notify();
    }

    /// Releases the preview surface without touching the camera: confirmed
    /// publication, end of the call or change of room. No `CameraStop`, no
    /// rollback of the effects (a setting requested right before the ACK stays)
    /// and no entry removed from `videos`.
    pub(super) fn release_camera_modal(&mut self, window: &mut Window, cx: &mut App) {
        if self.camera_modal.take().is_none() {
            return;
        }
        self.camera_background_requests.cancel();
        self.camera_pump_running = false;
        self.camera_effects_polling = false;
        self.drop_camera_image(window);
        self.focus.focus(window, cx);
    }

    /// Closes the dialog without sending a stop: the engine has already
    /// invalidated the attempt (change of room, end of the call, inactive
    /// state).
    pub(super) fn abandon_camera_modal(&mut self, window: &mut Window, cx: &mut App) {
        self.release_camera_modal(window, cx);
    }

    /// Closes the dialog. A published camera (live editor) stays published; an
    /// attempt that is still private is cancelled with its token.
    pub(super) fn close_camera_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(_modal) = self.camera_modal.take() else {
            return;
        };
        // An import still in progress becomes late: its result must no longer
        // apply to the next opening.
        self.camera_background_requests.cancel();
        self.camera_pump_running = false;
        self.camera_effects_polling = false;
        // An unconfirmed edit is not kept at the closing.
        self.camera_effects.rollback();
        self.drop_camera_image(window);
        #[cfg(debug_assertions)]
        if self.preview_mode {
            if !self.voice.camera_state.published() {
                self.preview_camera_stopped(cx);
            } else {
                self.preview_camera_write();
            }
            cx.notify();
            return;
        }
        if !self.voice.camera_state.published() {
            let attempt = self.voice.camera_state.attempt;
            if attempt != 0 {
                self.backend
                    .voice
                    .dispatch(crate::voice::VoiceCommand::CameraStop { attempt });
            }
        }
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// "Enable": only the ready attempt that the UI shows. The same predicate
    /// as the painted button (`can_activate`): a network failure that can be
    /// retried leaves the `Ready` phase and must stay clickable.
    pub(super) fn activate_camera(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(modal) = self.camera_modal.as_mut() else {
            return;
        };
        let status = self.voice.camera_state.clone();
        if !crate::camera_effects_service::can_activate(
            status.phase,
            modal.awaiting_publish,
            modal.local_error.as_deref(),
        ) {
            return;
        }
        modal.publish = Some((status.attempt, status.session));
        #[cfg(debug_assertions)]
        if self.preview_mode {
            self.preview_camera_activated(window, cx);
            return;
        }
        #[cfg(not(debug_assertions))]
        let _ = window;
        modal.awaiting_publish = true;
        self.backend
            .voice
            .dispatch(crate::voice::VoiceCommand::CameraPublish {
                attempt: status.attempt,
                session: status.session,
            });
        cx.notify();
    }

    /// Selector: the chosen device is remembered then the new attempt replaces
    /// the old one (new token, old capture cut).
    pub(super) fn select_camera_device(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(modal) = self.camera_modal.as_mut() else {
            return;
        };
        modal.selected = Some(id.clone());
        modal.awaiting_publish = false;
        modal.local_error = None;
        self.preferences.camera_device = id.clone();
        self.persist();
        #[cfg(debug_assertions)]
        if self.preview_mode {
            self.preview_camera_device(id, window, cx);
            return;
        }
        #[cfg(not(debug_assertions))]
        let _ = window;
        self.backend
            .voice
            .dispatch(crate::voice::VoiceCommand::CameraPreview(Some(id)));
        cx.notify();
    }

    pub(super) fn retry_camera_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(not(debug_assertions))]
        let _ = window;
        let Some(modal) = self.camera_modal.as_mut() else {
            return;
        };
        modal.awaiting_publish = false;
        modal.local_error = None;
        let device = modal.selected.clone();
        #[cfg(debug_assertions)]
        if self.preview_mode {
            self.preview_camera_device(device.unwrap_or_default(), window, cx);
            return;
        }
        self.backend
            .voice
            .dispatch(crate::voice::VoiceCommand::CameraPreview(device));
        cx.notify();
    }

    /// Reaction to `VoiceEvent::State`. Returns true when the dialog was
    /// closed.
    pub(super) fn sync_camera_state(
        &mut self,
        state: &crate::voice::VoiceSnapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.camera_modal.is_none() {
            return false;
        }
        if state.room.is_none() {
            // Change of room / end of the call: the engine has already
            // invalidated the attempt, no stop is sent again and the picture is
            // released.
            self.release_camera_modal(window, cx);
            return true;
        }
        let status = &state.camera_state;
        let mut clear_image = false;
        let mut wake_preview = false;
        let mut published = false;
        let mut retryable = false;
        {
            let Some(modal) = self.camera_modal.as_mut() else {
                return false;
            };
            if modal.attempt_seen != status.attempt {
                modal.attempt_seen = status.attempt;
                modal.seq_seen = 0;
                modal.revision_seen = 0;
                clear_image = true;
                // A first frame may have arrived before this event: without a
                // wake-up, the pump would wait for a second one that may never
                // come (slow camera, or stopped after the first one).
                wake_preview = true;
            }
            if !status.phase.active() {
                clear_image = true;
            }
            // Only the ACK of the attempt AND the session requested by the
            // "Enable" click closes the preview. A published state replayed
            // after a reopening (live editor) or a late track of another
            // attempt does not close another dialog.
            if let Some((attempt, session)) = modal.publish {
                if status.attempt == attempt
                    && status.session == session
                    && status.phase == crate::camera_state::CameraPhase::Published
                {
                    published = true;
                } else if status.attempt == attempt
                    && status.session == session
                    && ((status.phase == crate::camera_state::CameraPhase::Ready
                        && status.error.is_some())
                        || status.phase == crate::camera_state::CameraPhase::Error)
                {
                    // Network failure that can be retried (Ready + error): the
                    // capture stays ready, the dialog stays open with the error
                    // and "Enable" starts again on the same attempt. A
                    // permanent failure also keeps the surface so that the
                    // error can be read.
                    retryable = true;
                    modal.awaiting_publish = false;
                    modal.publish = None;
                }
            }
        }
        if wake_preview {
            self.backend.voice.notify_camera_preview();
        }
        if clear_image {
            self.drop_camera_image(window);
        }
        if retryable {
            cx.notify();
        }
        if published {
            // Confirmed publication: the private preview has done its job. The
            // surface is released without `CameraStop` and without a rollback:
            // the published track, the tile and the requested setting stay in
            // place.
            self.release_camera_modal(window, cx);
            cx.notify();
            return true;
        }
        false
    }

    fn drop_camera_image(&mut self, window: &mut Window) {
        if let Some(image) = self.camera_image.take() {
            let _ = window.drop_image(image);
        }
    }

    /// A single bounded task: reads the last engine frame, converts I420 → RGBA
    /// outside the GPUI thread, replaces the `RenderImage` (the old one is
    /// freed). The engine wakes it through a coalesced `watch` channel (last
    /// version only): no frame queue, the first reading is done without
    /// waiting, then `seq` deduplicates.
    fn spawn_camera_preview_pump(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.camera_pump_running {
            return;
        }
        let Some(cancel) = self
            .camera_modal
            .as_ref()
            .map(|modal| modal.pump_cancel.subscribe())
        else {
            return;
        };
        self.camera_pump_running = true;
        let voice = self.backend.voice.clone();
        let token = self.camera_modal_token;
        let mut updates = voice.camera_preview_updates();
        cx.spawn_in(window, async move |view, cx| {
            let mut cancel = cancel;
            loop {
                let open = view
                    .update_in(cx, |this, _, _| {
                        this.camera_modal.is_some() && this.camera_modal_token == token
                    })
                    .unwrap_or(false);
                if !open {
                    break;
                }
                // Immediate first reading: since the channel only holds the
                // last version, a frame already there does not wait for a tick.
                if let Some((attempt, frame)) = voice.camera_preview_frame() {
                    let stamp = crate::camera::PreviewStamp {
                        attempt,
                        seq: frame.seq,
                        revision: frame.revision,
                    };
                    // Immediate bootstrap: the engine decides even when the UI
                    // has not received the State event of this attempt yet. The
                    // dialog is rebased and the picture of the old attempt
                    // thrown away.
                    let (last_seq, rebased) = view
                        .update_in(cx, |this, _, _| {
                            this.camera_modal.as_ref().map_or((0, false), |modal| {
                                let (base_attempt, last_seq) = crate::camera::preview_rebase(
                                    modal.attempt_seen,
                                    modal.seq_seen,
                                    stamp,
                                );
                                (last_seq, base_attempt != modal.attempt_seen)
                            })
                        })
                        .unwrap_or((0, false));
                    if voice.camera_preview_is(attempt, stamp.seq, stamp.revision, last_seq) {
                        if rebased {
                            let _ = view.update_in(cx, |this, window, _| {
                                if this.camera_modal_token != token {
                                    return;
                                }
                                let Some(modal) = this.camera_modal.as_mut() else {
                                    return;
                                };
                                modal.attempt_seen = attempt;
                                modal.seq_seen = 0;
                                modal.revision_seen = 0;
                                this.drop_camera_image(window);
                            });
                        }
                        let seq = stamp.seq;
                        let revision = stamp.revision;
                        let image = cx
                            .background_executor()
                            .spawn(async move { camera_render_image(frame) })
                            .await;
                        let _ = view.update_in(cx, |this, window, cx| {
                            // The dialog may have been closed, reopened, or the
                            // capture replaced during the conversion: this
                            // frame belongs to the old surface and must not be
                            // adopted.
                            if this.camera_modal_token != token {
                                return;
                            }
                            let Some(modal) = this.camera_modal.as_mut() else {
                                return;
                            };
                            // End: same cheap rule as the engine; the slot, the
                            // attempt or the revision may have changed during
                            // the conversion.
                            let last_seq = modal.seq_seen;
                            if !this
                                .backend
                                .voice
                                .camera_preview_is(attempt, seq, revision, last_seq)
                            {
                                return;
                            }
                            modal.seq_seen = seq;
                            modal.revision_seen = revision;
                            if let Some(image) = image
                                && let Some(old) = this.camera_image.replace(image) {
                                    let _ = window.drop_image(old);
                                }
                            cx.notify();
                        });
                    }
                } else {
                    // Empty slot or effect revision replaced: the displayed
                    // copy is no longer the requested one. It is removed only
                    // once; a burst of the same revision does not flicker.
                    let _ = view.update_in(cx, |this, window, _| {
                        if this.camera_modal_token != token {
                            return;
                        }
                        let Some(modal) = this.camera_modal.as_mut() else {
                            return;
                        };
                        let control = crate::camera_effects::control();
                        let revision = control.revision();
                        if this.camera_image.is_some()
                            && (control.applying() || modal.revision_seen != revision)
                        {
                            modal.revision_seen = revision;
                            this.drop_camera_image(window);
                        }
                    });
                }
                // No new picture: wait for the wake-up of the engine, or for
                // the closing of the dialog (the cancellation channel closes
                // when `CameraModal` is freed). `changed()` is cancel-safe: no
                // frame is lost between two turns.
                let closed = tokio::select! {
                    changed = updates.changed() => changed.is_err(),
                    _ = cancel.changed() => true,
                };
                if closed {
                    break;
                }
            }
            let _ = view.update_in(cx, |this, _, _| {
                // Only the pump of the current dialog gives the flag back: an
                // old pump that stops after a reopening must not allow a second
                // task in parallel.
                if this.camera_modal_token == token {
                    this.camera_pump_running = false;
                }
            });
        })
        .detach();
    }


    /// Effects panel: implementation shared with Settings → Camera in
    /// `camera_effects_ui.rs` (same tiles, same actions).
    fn camera_effects_slot(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.camera_effects_panel(cx)
    }

    /// Blur step: 4–24, step of 2, bounds included.
    pub(super) fn adjust_camera_blur(&mut self, steps: i8, cx: &mut Context<Self>) {
        let current = self.camera_effects.editing["blur"]
            .as_u64()
            .unwrap_or(12)
            .clamp(4, 24) as u8;
        let next = if steps <= -99 {
            4
        } else if steps >= 99 {
            24
        } else {
            crate::camera_effects_service::blur_step(current, steps)
        };
        self.apply_camera_effect_patch("blur", json!(next), cx);
    }

    /// A single logic for the effects: immediate edit, growing version, only a
    /// success is persisted, failure = back to the last configuration confirmed
    /// by the engine.
    pub(super) fn apply_camera_effect_patch(
        &mut self,
        key: &str,
        value: Value,
        cx: &mut Context<Self>,
    ) {
        let next =
            crate::camera_effects_service::patch(self.camera_effects.editing.clone(), key, value);
        self.apply_camera_effects_value(next, cx);
    }

    /// Applies a complete object (import of a background: path + name + mode in
    /// a single version, so as never to persist an intermediate state).
    pub(super) fn apply_camera_effects_value(&mut self, next: Value, cx: &mut Context<Self>) {
        let next =
            crate::camera_effects_service::with_accent(next, &theme::tokens(&self.preferences));
        let version = self.camera_effects.request(next.clone());
        self.camera_effects_apply_error = None;
        self.camera_effects_ready = false;
        #[cfg(debug_assertions)]
        if self.preview_mode {
            self.preview_camera_effects_apply(version, next, cx);
            return;
        }
        {
            let settings =
                serde_json::from_value::<sion_camera_effects::Settings>(next).unwrap_or_default();
            self.backend
                .voice
                .dispatch(crate::voice::VoiceCommand::CameraEffects { version, settings });
        }
        cx.notify();
    }

    pub(super) fn reset_camera_effects(&mut self, cx: &mut Context<Self>) {
        let next = crate::camera_effects_service::reset_keeping_background(
            self.camera_effects.editing.clone(),
        );
        let next =
            crate::camera_effects_service::with_accent(next, &theme::tokens(&self.preferences));
        let version = self.camera_effects.request(next.clone());
        self.camera_effects_apply_error = None;
        self.camera_effects_ready = false;
        #[cfg(debug_assertions)]
        if self.preview_mode {
            self.preview_camera_effects_apply(version, next, cx);
            return;
        }
        {
            let settings =
                serde_json::from_value::<sion_camera_effects::Settings>(next).unwrap_or_default();
            self.backend
                .voice
                .dispatch(crate::voice::VoiceCommand::CameraEffects { version, settings });
        }
        cx.notify();
    }

    /// Probes the state of the processor every 800 ms, a single task, stopped
    /// with the panel.
    pub(super) fn start_camera_effects_poll(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.camera_effects_polling {
            return;
        }
        self.camera_effects_polling = true;
        #[cfg(debug_assertions)]
        if self.preview_mode {
            self.camera_effects_ready = self.voice.camera_state.attempt != 0;
            return;
        }
        let voice = self.backend.voice.clone();
        cx.spawn_in(window, async move |view, cx| {
            loop {
                let open = view
                    .update_in(cx, |this, _, _| {
                        this.camera_modal
                            .as_ref()
                            .is_some_and(|modal| modal.effects_open)
                    })
                    .unwrap_or(false);
                if !open {
                    break;
                }
                voice.dispatch(crate::voice::VoiceCommand::CameraEffectsStatus);
                cx.background_executor()
                    .timer(Duration::from_millis(800))
                    .await;
            }
            let _ = view.update_in(cx, |this, _, _| {
                this.camera_effects_polling = false;
            });
        })
        .detach();
    }

    pub(super) fn render_camera_preview(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(modal) = self.camera_modal.as_ref() else {
            return div().into_any_element();
        };
        let p = self.palette;
        let status = self.voice.camera_state.clone();
        let published = status.published();
        let effects_open = modal.effects_open;
        let busy = matches!(status.phase, crate::camera_state::CameraPhase::Publishing);
        let selected_label = modal
            .selected
            .as_ref()
            .and_then(|id| {
                self.camera_devices
                    .iter()
                    .find(|device| &device.id == id)
                    .map(|device| device.label.clone())
            })
            .or_else(|| {
                status.device_id.as_ref().and_then(|id| {
                    self.camera_devices
                        .iter()
                        .find(|device| &device.id == id)
                        .map(|device| device.label.clone())
                })
            })
            .unwrap_or_else(|| t("camera.device").to_owned());
        let error = modal
            .local_error
            .clone()
            .or_else(|| self.camera_effects_apply_error.clone())
            .or_else(|| status.error.clone());
        // Publication error: the capture stays ready and can be tried again.
        // Only a local error (device, import) blocks.
        let can_activate = crate::camera_effects_service::can_activate(
            status.phase,
            modal.awaiting_publish,
            modal.local_error.as_deref(),
        );

        let mut preview = div()
            .id("camera-preview-frame")
            .relative()
            .w_full()
            .h(px(232.))
            .rounded(px(14.))
            .overflow_hidden()
            .bg(rgb(0x000000))
            .child(self.record_bounds("camera-preview-frame"));
        if let Some(image) = self.camera_image.clone() {
            preview = preview.child(
                img(image)
                    .w_full()
                    .h_full()
                    .object_fit(ObjectFit::ScaleDown),
            );
        } else {
            let waiting = if self.camera_devices_loading {
                t("common.loading").to_owned()
            } else if self.camera_devices.is_empty() {
                t("camera.noDevice").to_owned()
            } else {
                t("camera.waiting").to_owned()
            };
            preview = preview.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(rgb(0xffffff))
                    .text_size(px(12.))
                    .child(waiting)
                    .child(self.record_bounds("camera-waiting")),
            );
        }

        preview = preview.child(
            self.control("camera-effects-toggle", UiAction::CameraEffectsToggle, cx)
                .absolute()
                .bottom(px(7.))
                .right(px(7.))
                .flex()
                .items_center()
                .justify_center()
                .gap(px(5.))
                .h(px(30.))
                .px(px(9.))
                .rounded(px(9.))
                .border_1()
                .border_color(if effects_open {
                    p.accent
                } else {
                    p.outline_variant
                })
                .bg(p.high)
                .text_size(px(11.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.accent)
                .child("✦")
                .child(t("camera.effects.title"))
                .child(self.record_bounds("camera-effects-toggle")),
        );

        let mut left = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap(px(14.))
            .child(preview);

        if !published && !self.camera_devices.is_empty() {
            let view = cx.entity().downgrade();
            let choices = self
                .camera_devices
                .iter()
                .map(|device| (device.id.clone(), device.label.clone()))
                .collect::<Vec<_>>();
            let field = Button::new("camera-device")
                .ghost()
                .w_full()
                .h(px(38.))
                .px(px(12.))
                .rounded(px(12.))
                .border_1()
                .border_color(p.border)
                .bg(p.high)
                .text_size(px(13.))
                .text_color(p.text)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .child(selected_label),
                )
                .dropdown_caret(true)
                .dropdown_menu(move |mut menu, _, _| {
                    for (id, label) in &choices {
                        let view = view.clone();
                        let id = id.clone();
                        menu = menu.item(PopupMenuItem::new(label.clone()).on_click(
                            move |_, window, cx| {
                                let _ = view.update(cx, |this, cx| {
                                    this.act(UiAction::CameraDevice(id.clone()), window, cx)
                                });
                            },
                        ));
                    }
                    menu
                });
            left = left.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .text_size(px(12.))
                    .text_color(p.muted)
                    .child(t("camera.device"))
                    .child(
                        div()
                            .relative()
                            .w_full()
                            .child(field)
                            .child(self.record_bounds("camera-device")),
                    ),
            );
        }

        if !published
            && status.phase == crate::camera_state::CameraPhase::Error
            && !self.camera_devices.is_empty()
        {
            left = left.child(
                self.control("camera-retry", UiAction::CameraRetry, cx)
                    .relative()
                    .w_full()
                    .px(px(12.))
                    .py(px(8.))
                    .rounded(px(12.))
                    .border_1()
                    .border_color(p.border)
                    .bg(p.high)
                    .text_size(px(12.))
                    .text_color(p.text)
                    .child(t("camera.retry"))
                    .child(self.record_bounds("camera-retry")),
            );
        }

        let effects = self.camera_effects_slot(cx);
        let narrow = f32::from(window.viewport_size().width) < 900.;
        let mut body = div()
            .id("camera-modal-body")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(px(14.))
            .overflow_y_scroll();
        if let Some(effects) = effects {
            let layout = if narrow {
                div().flex().flex_col().gap(px(16.)).child(left)
            } else {
                div()
                    .flex()
                    .items_start()
                    .gap(px(24.))
                    .child(left)
                    .child(div().w(px(1.5)).flex_shrink_0())
            };
            body = body.child(layout.child(effects));
        } else {
            body = body.child(left);
        }

        if error
            .as_deref()
            .is_some_and(|error| !error.trim().is_empty())
        {
            body = body.child(
                div()
                    .relative()
                    .text_size(px(12.))
                    .text_color(p.error)
                    .child(error.unwrap_or_default())
                    .child(self.record_bounds("camera-error")),
            );
        }

        let mut footer = div()
            .flex()
            .flex_shrink_0()
            .justify_end()
            .items_center()
            .gap(px(8.))
            .mt(px(20.))
            .pt(px(16.))
            .border_t_1()
            .border_color(p.border);
        // Live editor (published camera): no "Done" footer. It is closed with
        // ×, Escape or the veil, without stopping the camera.
        if !published {
            footer = footer
                .child(
                    self.control("camera-cancel", UiAction::CameraModalClose, cx)
                        .px(px(15.))
                        .py(px(9.))
                        .min_h(px(36.))
                        .rounded(px(12.))
                        .bg(p.high)
                        .text_size(px(12.))
                        .text_color(p.text)
                        .child(t("common.cancel"))
                        .child(self.record_bounds("camera-cancel")),
                )
                .child(if can_activate {
                    self.filled_button(
                        "camera-activate",
                        t("camera.activate").to_owned(),
                        UiAction::CameraActivate,
                        cx,
                    )
                    .relative()
                    .child(self.record_bounds("camera-activate"))
                } else {
                    div()
                        .id("camera-activate")
                        .relative()
                        .flex()
                        .items_center()
                        .justify_center()
                        .px(px(15.))
                        .py(px(9.))
                        .min_h(px(36.))
                        .rounded(px(12.))
                        .bg(p.accent.opacity(0.45))
                        .text_size(px(13.))
                        .text_color(p.on_accent.opacity(0.6))
                        .child(t("camera.activate"))
                        .child(self.record_bounds("camera-activate"))
                });
        }

        let dialog = div()
            .id("camera-dialog")
            .relative()
            .flex()
            .flex_col()
            .w(px(if effects_open { 840. } else { 460. }))
            .max_w_full()
            .max_h(relative(0.94))
            .p(px(24.))
            .rounded(px(20.))
            .border_1()
            .border_color(p.border)
            .bg(p.surface)
            .text_color(p.text)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(self.record_bounds("camera-dialog"));
        let header = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(17.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(Icon::new(IconName::CameraOn).size(px(18.)))
                    .child(t("camera.title"))
                    .child(self.record_bounds("camera-title")),
            )
            .child(
                self.icon_control("camera-close", IconName::X, UiAction::CameraModalClose, cx)
                    .w(px(32.))
                    .h(px(32.))
                    .rounded(px(10.))
                    .tooltip(|window, cx| {
                        gpui_component::tooltip::Tooltip::new(t("common.close")).build(window, cx)
                    })
                    .relative()
                    .child(self.record_bounds("camera-close")),
            );
        let hint = div()
            .flex_shrink_0()
            .my(px(12.))
            .text_size(px(12.))
            .text_color(p.muted)
            .child(t(if published {
                "camera.effects.liveHint"
            } else {
                "camera.previewHint"
            }));
        let status_line = if busy {
            Some(t("common.loading").to_owned())
        } else {
            None
        };
        let mut dialog = dialog
            .child(header)
            .child(hint)
            .when_some(status_line, |dialog, line| {
                dialog.child(
                    div()
                        .flex_shrink_0()
                        .pb(px(8.))
                        .text_size(px(12.))
                        .text_color(p.accent)
                        .child(line),
                )
            })
            .child(self.with_scrollbar(
                "camera-modal-body",
                ScrollbarAxis::Vertical,
                body,
            ));
        if !published {
            dialog = dialog.child(footer);
        }

        self.modal_backdrop(
            "camera-backdrop",
            gpui::rgba(0x000000aa),
            Some(Self::camera_backdrop_close),
            cx,
        )
        .flex()
        .items_center()
        .justify_center()
        .p(px(16.))
        .child(dialog)
        .into_any_element()
    }

    fn camera_backdrop_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_camera_modal(window, cx);
    }
}

#[cfg(debug_assertions)]
impl SionApp {
    fn preview_camera_devices() -> Vec<crate::camera::CameraDevice> {
        vec![
            crate::camera::CameraDevice {
                id: "fixture-camera-0".into(),
                label: "Caméra de test".into(),
                front: true,
            },
            crate::camera::CameraDevice {
                id: "fixture-camera-1".into(),
                label: "Caméra miroir".into(),
                front: false,
            },
        ]
    }

    pub(super) fn preview_camera_write(&self) {
        let status = &self.voice.camera_state;
        let modal = self.camera_modal.as_ref();
        let value = json!({
            "attempt": status.attempt,
            "session": status.session,
            "phase": status.phase.label(),
            "published": status.published(),
            "camera": self.voice.camera,
            "device": status.device_id,
            "activations": self.preview_camera_counts[0],
            "stops": self.preview_camera_counts[1],
            "previews": self.preview_camera_counts[2],
            "open": modal.is_some(),
            "room": self.voice.room,
            "effects": self.camera_effects.editing,
            "effectsApplied": self.camera_effects.applied,
            "effectsVersion": self.camera_effects.version,
            "effectsReady": self.camera_effects_ready,
            "effectsError": self.camera_effects_apply_error,
            "backgroundImportPending": self.camera_background_requests.pending().is_some(),
            "effectsTab": modal.map(|modal| modal.effects_tab),
            "effectsOpen": modal.map(|modal| modal.effects_open),
            "cameraSettings": self.preferences.camera_settings,
        });
        let _ = std::fs::write(
            self.backend.directory.join("preview-camera.json"),
            value.to_string(),
        );
    }

    pub(super) fn preview_camera_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let live = self.voice.camera_state.published();
        let devices = Self::preview_camera_devices();
        let selected = self
            .camera_modal
            .as_ref()
            .and_then(|modal| modal.selected.clone())
            .or_else(|| devices.first().map(|device| device.id.clone()));
        self.camera_devices = devices;
        self.camera_devices_loading = false;
        self.preview_camera_command(window, cx);
        if live {
            // Live editor from ✦: the published attempt and the capture stay
            // intact, no new preparation.
            if let Some(modal) = self.camera_modal.as_mut() {
                modal.selected = self
                    .voice
                    .camera_state
                    .device_id
                    .clone()
                    .or(selected);
                modal.attempt_seen = self.voice.camera_state.attempt;
            }
            self.preview_camera_write();
            cx.notify();
            return;
        }
        if let Some(modal) = self.camera_modal.as_mut() {
            modal.selected = selected.clone();
            modal.attempt_seen = 1;
        }
        self.voice.camera = false;
        self.voice.camera_state = crate::camera_state::CameraStatus {
            attempt: 1,
            session: 1,
            phase: crate::camera_state::CameraPhase::Preparing,
            device_id: selected,
            error: None,
        };
        self.preview_camera_write();
        self.preview_camera_ready_later(1, 1, 1400, window, cx);
        cx.notify();
    }

    /// Control channel of the fixture: replays a publication ACK already seen
    /// after the live editor was reopened. It must close no surface.
    fn preview_camera_command(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use std::sync::atomic::{AtomicBool, Ordering};
        static STARTED: AtomicBool = AtomicBool::new(false);
        if STARTED.swap(true, Ordering::Relaxed) {
            return;
        }
        let command = self
            .backend
            .directory
            .join("preview-camera-command.json");
        cx.spawn_in(window, async move |view, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(30))
                    .await;
                let Ok(bytes) = std::fs::read(&command) else {
                    continue;
                };
                let Ok(value) = serde_json::from_slice::<Value>(&bytes) else {
                    continue;
                };
                let _ = std::fs::remove_file(&command);
                let updated = view.update_in(cx, |this, window, cx| {
                    if value["action"].as_str() == Some("replay-published") {
                        let mut state = this.voice.clone();
                        state.camera_state.phase = crate::camera_state::CameraPhase::Published;
                        state.camera_state.error = None;
                        // Same path as the engine: the state goes through
                        // `sync_camera_state` before it is assigned.
                        let _ = this.sync_camera_state(&state, window, cx);
                        this.voice = state;
                        this.preview_camera_write();
                        cx.notify();
                    }
                });
                if updated.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn preview_camera_ready_later(
        &mut self,
        attempt: u64,
        seq: u64,
        delay: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |view, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(delay))
                .await;
            let _ = view.update_in(cx, |this, window, cx| {
                if this.voice.camera_state.attempt != attempt || this.camera_modal.is_none() {
                    return;
                }
                this.voice.camera_state.phase = crate::camera_state::CameraPhase::Ready;
                if let Some(fixture) = this.camera_modal.as_mut() {
                    fixture.seq_seen = 0;
                }
                if let Some(old) = this.camera_image.replace(preview_camera_fixture_image(seq)) {
                    let _ = window.drop_image(old);
                }
                this.preview_camera_write();
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn preview_camera_activated(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(modal) = self.camera_modal.as_mut() else {
            return;
        };
        modal.awaiting_publish = true;
        self.preview_camera_counts[0] += 1;
        // First activation under this flag: network failure that can be
        // retried, like `CameraMachine::publish_failed` (ready phase, unchanged
        // token).
        let fail = std::env::var_os("SION_GPUI_PREVIEW_CAMERA_FAIL_FIRST").is_some()
            && self.preview_camera_counts[0] == 1;
        self.voice.camera_state.phase = crate::camera_state::CameraPhase::Publishing;
        self.voice.camera_state.error = None;
        self.preview_camera_write();
        let attempt = self.voice.camera_state.attempt;
        let session = self.voice.camera_state.session;
        cx.spawn_in(window, async move |view, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(260))
                .await;
            let _ = view.update_in(cx, |this, window, cx| {
                if this.voice.camera_state.attempt != attempt || this.camera_modal.is_none() {
                    return;
                }
                let mut state = this.voice.clone();
                if fail {
                    state.camera_state.phase = crate::camera_state::CameraPhase::Ready;
                    state.camera_state.error =
                        Some("Publication caméra refusée (essai de contrôle)".into());
                    state.camera = false;
                } else {
                    state.camera_state.phase = crate::camera_state::CameraPhase::Published;
                    state.camera_state.session = session;
                    state.camera_state.error = None;
                    state.camera = true;
                }
                // Same path as the engine: `sync_camera_state` receives the
                // state BEFORE it is assigned and decides alone whether to
                // close.
                let _ = this.sync_camera_state(&state, window, cx);
                this.voice = state;
                this.preview_camera_write();
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Fixture: applies a setting after a short delay, like the engine
    /// (preparation then ready). No device, no call.
    pub(super) fn preview_camera_effects_apply(
        &mut self,
        version: u64,
        settings: Value,
        cx: &mut Context<Self>,
    ) {
        self.preview_camera_write();
        cx.spawn(async move |view, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(260))
                .await;
            let _ = view.update(cx, |this, cx| {
                if this.camera_effects.applied(version, settings.clone()) {
                    this.preferences.camera_settings = settings;
                    this.camera_effects_ready = true;
                    this.camera_effects_apply_error = None;
                    this.persist();
                }
                this.preview_camera_write();
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn preview_camera_stopped(&mut self, cx: &mut Context<Self>) {
        self.preview_camera_counts[1] += 1;
        self.voice.camera = false;
        self.voice.camera_state = Default::default();
        self.preview_camera_write();
        cx.notify();
    }

    pub(super) fn preview_camera_device(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(modal) = self.camera_modal.as_mut() else {
            return;
        };
        modal.awaiting_publish = false;
        modal.selected = Some(id.clone());
        self.preview_camera_counts[2] += 1;
        self.voice.camera = false;
        self.voice.camera_state = crate::camera_state::CameraStatus {
            attempt: self.voice.camera_state.attempt + 1,
            session: self.voice.camera_state.session,
            phase: crate::camera_state::CameraPhase::Preparing,
            device_id: Some(id),
            error: None,
        };
        let attempt = self.voice.camera_state.attempt;
        self.preview_camera_write();
        self.preview_camera_ready_later(attempt, attempt, 320, window, cx);
        cx.notify();
    }
}

#[cfg(debug_assertions)]
fn preview_camera_fixture_image(seed: u64) -> Arc<RenderImage> {
    // Proof picture: coloured gradient, never a real webcam.
    let (width, height) = (320u32, 180u32);
    let mut rgba = image::RgbaImage::new(width, height);
    for (x, y, pixel) in rgba.enumerate_pixels_mut() {
        let r = (40 + (x * 180 / width) + (seed as u32 % 23)) as u8;
        let g = (60 + (y * 120 / height)) as u8;
        let b = (90 + ((x + y) * 70 / (width + height))) as u8;
        *pixel = image::Rgba([r, g, b, 255]);
    }
    Arc::new(RenderImage::new(vec![image::Frame::new(rgba)]))
}

/// I420 → RGBA conversion outside the GPUI thread. The same API as `video_pump`
/// (`to_argb`, RGBA buffer) avoids a second channel convention.
fn camera_render_image(frame: crate::camera::PreviewFrame) -> Option<Arc<RenderImage>> {
    crate::camera::preview_render_image(frame)
}
