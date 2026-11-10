use super::*;
use crate::chat_video::{Imported, Info, Step};

pub(super) struct VideoImport {
    room: String,
    owner: String,
    url: Entity<InputState>,
    start: Entity<InputState>,
    end: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
    pub request: Option<u64>,
    ready: Option<bool>,
    info: Option<Info>,
    pub height: Option<u32>,
    limit: u64,
    phase: &'static str,
    progress: Option<u64>,
    error: Option<String>,
}

impl SionApp {
    pub(super) fn video_url(&self, cx: &App) -> String {
        self.chat_video
            .as_ref()
            .map(|v| v.url.read(cx).value().trim().to_owned())
            .unwrap_or_default()
    }
    pub(super) fn cancel_chat_video(&mut self) {
        if let Some(video) = self.chat_video.take() {
            if let Some(id) = video.request {
                self.backend.dispatch(Action::CancelChatVideo(id));
            }
        }
    }
    pub(super) fn sync_chat_video(&mut self) {
        if self.chat_video.as_ref().is_some_and(|v| {
            !self.can_write()
                || v.owner != self.user_id()
                || self.preferences.active_room.as_ref() != Some(&v.room)
                || !self
                    .overlay
                    .as_ref()
                    .is_some_and(|o| matches!(o.kind, OverlayKind::ChatVideo))
        }) {
            self.cancel_chat_video();
            if self
                .overlay
                .as_ref()
                .is_some_and(|o| matches!(o.kind, OverlayKind::ChatVideo))
            {
                self.overlay = None;
            }
        }
    }
    pub(super) fn open_chat_video(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_write() || self.edit.is_some() {
            return;
        }
        let Some(room) = self.preferences.active_room.clone() else {
            return;
        };
        self.cancel_chat_video();
        self.close_emoji_picker(window, cx);
        let url =
            cx.new(|cx| InputState::new(window, cx).placeholder(t("extAudio.urlPlaceholder")));
        let start = cx.new(|cx| InputState::new(window, cx).placeholder("1:30"));
        let end = cx.new(|cx| InputState::new(window, cx).placeholder("1:55"));
        let mut subscriptions =
            vec![cx.subscribe_in(&url, window, |this, _, event, window, cx| {
                if let Some(video) = &mut this.chat_video {
                    match event {
                        InputEvent::Change => {
                            if let Some(id) = video.request.take() {
                                this.backend.dispatch(Action::CancelChatVideo(id));
                            }
                            video.info = None;
                            video.height = None;
                            video.error = None;
                            video.progress = None;
                            video.phase = "idle";
                        }
                        InputEvent::PressEnter { secondary: false } => {
                            this.act(UiAction::VideoAnalyze, window, cx)
                        }
                        _ => {}
                    }
                }
                cx.notify();
            })];
        for input in [&start, &end] {
            subscriptions.push(cx.subscribe(input, |_, _, _: &InputEvent, cx| cx.notify()));
        }
        url.update(cx, |input, cx| input.focus(window, cx));
        self.overlay = Some(Overlay {
            kind: OverlayKind::ChatVideo,
            title: t("extVideo.title").into(),
            room: room.clone(),
            target: String::new(),
            fields: Vec::new(),
            flags: BTreeMap::new(),
            data: Value::Null,
            request: None,
            error: None,
            success: None,
        });
        self.chat_video = Some(VideoImport {
            room,
            owner: self.user_id().into(),
            url,
            start,
            end,
            _subscriptions: subscriptions,
            request: None,
            ready: None,
            info: None,
            height: None,
            limit: crate::composer::FALLBACK_LIMIT,
            phase: "idle",
            progress: None,
            error: None,
        });
        self.start_chat_video(Step::Detect);
    }
    pub(super) fn start_chat_video(&mut self, step: Step) {
        if self.chat_video.as_ref().is_none_or(|v| v.request.is_some()) {
            return;
        }
        if matches!(&step, Step::Probe { url } if url.trim().is_empty()) {
            return;
        }
        let id = self.next_request();
        let video = self.chat_video.as_mut().unwrap();
        video.request = Some(id);
        video.error = None;
        video.progress = None;
        video.phase = match step {
            Step::Detect => "detect",
            Step::Install => "install",
            Step::Probe { .. } => "probe",
            Step::Download { .. } => "download",
        };
        self.backend.dispatch(Action::ChatVideo {
            id,
            owner: video.owner.clone(),
            step,
        });
    }
    pub(super) fn download_chat_video(&mut self, cx: &Context<Self>) {
        let Some(video) = &mut self.chat_video else {
            return;
        };
        if video.request.is_some() {
            return;
        }
        let (Some(info), Some(height)) = (&video.info, video.height) else {
            return;
        };
        let range = match info.range(&video.start.read(cx).value(), &video.end.read(cx).value()) {
            Ok(range) => range,
            Err(error) => {
                video.error = Some(error.to_string());
                return;
            }
        };
        let step = Step::Download {
            url: video.url.read(cx).value().trim().to_owned(),
            height,
            range,
            title: info.title.clone(),
            duration: info.duration,
        };
        self.start_chat_video(step);
    }
    pub(super) fn chat_video_progress(&mut self, id: u64, phase: &'static str, percent: u64) {
        if let Some(video) = self.chat_video.as_mut().filter(|v| v.request == Some(id)) {
            video.phase = phase;
            video.progress = Some(percent.min(100));
        }
    }
    pub(super) fn chat_video_result(
        &mut self,
        id: u64,
        result: Result<Imported, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sync_chat_video();
        let Some(video) = self.chat_video.as_mut().filter(|v| v.request == Some(id)) else {
            return;
        };
        video.request = None;
        video.phase = "idle";
        video.progress = None;
        match result {
            Err(error) => video.error = Some(error),
            Ok(Imported::Ready { installed, limit }) => {
                video.ready = Some(installed);
                video.limit = limit;
            }
            Ok(Imported::Info(info)) => {
                video.height = info.preferred(video.limit);
                video.info = Some(info);
            }
            Ok(Imported::File(file)) => {
                let room = video.room.clone();
                let file = file.adopt();
                if !self.queue_attachment(&room, file.clone(), None) {
                    self.backend.dispatch(Action::DiscardAttachment(file));
                }
                self.persist();
                self.act(UiAction::Close, window, cx);
            }
        }
    }
    fn video_button(
        &self,
        id: &'static str,
        label: &'static str,
        action: UiAction,
        enabled: bool,
        primary: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        self.control(id, if enabled { action } else { UiAction::Noop }, cx)
            .relative()
            .px(px(14.))
            .py(px(8.))
            .min_h(px(36.))
            .rounded(px(10.))
            .text_size(px(13.))
            .bg(if primary { p.accent } else { p.highest })
            .text_color(if primary { p.on_accent } else { p.text })
            .opacity(if enabled { 1. } else { 0.5 })
            .child(label)
            .child(self.record_bounds(id))
    }
    pub(super) fn render_chat_video(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(video) = &self.chat_video else {
            return div().into_any_element();
        };
        let p = self.palette;
        let busy = video.request.is_some();
        let ready = video.ready;
        let info = video.info.clone();
        let height = video.height;
        let limit = video.limit;
        let phase = video.phase;
        let percent = video.progress;
        let error = video.error.clone();
        let range = info.as_ref().and_then(|i| {
            i.range(&video.start.read(cx).value(), &video.end.read(cx).value())
                .ok()
                .flatten()
        });
        let inputs = [video.url.clone(), video.start.clone(), video.end.clone()];
        let address_empty = inputs[0].read(cx).value().trim().is_empty();
        let field = |index: usize, id: &'static str| {
            div()
                .relative()
                .flex_1()
                .min_w_0()
                .h(px(36.))
                .px(px(12.))
                .border_1()
                .border_color(p.border)
                .rounded(px(10.))
                .bg(p.high)
                .child(
                    Input::new(&inputs[index])
                        .appearance(false)
                        .bordered(false)
                        .disabled(busy && phase != "probe")
                        .text_size(px(13.)),
                )
                .child(self.record_bounds(id))
        };
        let mut body = div()
            .id("video-import-body")
            .relative()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(12.))
            .px(px(20.))
            .py(px(16.))
            .max_h((window.viewport_size().height - px(160.)).max(px(100.)))
            .overflow_y_scroll()
            .child(self.record_bounds("video-import-body"));
        if ready == Some(false) {
            body = body
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(p.muted)
                        .child(t("extAudio.notInstalled")),
                )
                .child(self.video_button(
                    "video-install",
                    t("extAudio.install"),
                    UiAction::VideoInstall,
                    !busy,
                    true,
                    cx,
                ));
        } else {
            body = body.child(
                div()
                    .flex()
                    .gap(px(6.))
                    .items_center()
                    .child(field(0, "video-url"))
                    .child(self.video_button(
                        "video-analyze",
                        if phase == "probe" || phase == "detect" {
                            t("extAudio.analyzing")
                        } else {
                            t("extAudio.analyze")
                        },
                        UiAction::VideoAnalyze,
                        ready == Some(true) && !address_empty && !busy,
                        false,
                        cx,
                    )),
            );
            if let Some(info) = &info {
                body = body.child(div().text_size(px(12.)).text_color(p.muted).child(format!(
                    "{} · {}",
                    info.title,
                    duration(info.duration)
                )));
                if info.duration > 300. {
                    body = body
                        .child(div().text_size(px(11.)).text_color(p.muted).child(t_args(
                            "extAudio.longHint",
                            &[("dur", duration(info.duration))],
                        )))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .child(div().text_size(px(12.)).child(t("extAudio.start")))
                                .child(field(1, "video-start"))
                                .child(div().text_size(px(12.)).child(t("extAudio.end")))
                                .child(field(2, "video-end")),
                        );
                }
                let mut options = div().flex().flex_col().gap(px(4.));
                for format in &info.options {
                    let selected = Some(format.height) == height;
                    let estimate = range
                        .map(|(s, e)| (format.size as f64 * (e - s) / info.duration).round() as u64)
                        .unwrap_or(format.size);
                    let badge = if estimate == 0 {
                        t("extVideo.recodeIfTooBig").to_owned()
                    } else if estimate > limit {
                        t_args("extVideo.compressToAv1", &[("size", size(limit))])
                    } else {
                        t("extVideo.asIs").to_owned()
                    };
                    let dot = div()
                        .size(px(14.))
                        .flex_shrink_0()
                        .rounded_full()
                        .border_2()
                        .border_color(if selected { p.accent } else { p.outline })
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(selected, |d| {
                            d.child(div().size(px(6.)).rounded_full().bg(p.accent))
                        });
                    options = options.child(
                        self.control(
                            SharedString::from(format!("video-quality-{}", format.height)),
                            if busy {
                                UiAction::Noop
                            } else {
                                UiAction::VideoQuality(format.height)
                            },
                            cx,
                        )
                        .relative()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .px(px(10.))
                        .py(px(8.))
                        .rounded(px(10.))
                        .border_1()
                        .border_color(if selected { p.accent } else { p.border })
                        .when(selected, |d| d.bg(p.accent_container))
                        .child(dot)
                        .child(
                            div()
                                .min_w(px(52.))
                                .text_size(px(13.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(if format.height == 0 {
                                    t("extVideo.original").into()
                                } else {
                                    format!("{}p", format.height)
                                }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(11.))
                                .text_color(p.muted)
                                .child(format!("{} · {}", format.codec, badge)),
                        )
                        .child(div().text_size(px(12.)).text_color(p.muted).child(
                            if estimate == 0 {
                                t("extVideo.sizeUnknown").to_owned()
                            } else {
                                format!("~{}", size(estimate))
                            },
                        ))
                        .child(self.record_bounds(&format!("video-quality-{}", format.height))),
                    );
                }
                body = body
                    .child(options)
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(p.muted)
                            .child(t_args("extVideo.serverLimit", &[("size", size(limit))])),
                    )
                    .child(
                        div()
                            .text_size(px(10.))
                            .text_color(p.muted)
                            .child(t("extVideo.recodeHint")),
                    );
            }
        }
        if let Some(error) = error {
            body = body.child(
                div()
                    .relative()
                    .px(px(10.))
                    .py(px(6.))
                    .rounded(px(8.))
                    .bg(p.error_container)
                    .text_color(p.error)
                    .text_size(px(12.))
                    .child(error)
                    .child(self.record_bounds("video-error")),
            );
        }
        if matches!(phase, "download" | "convert" | "install") {
            let label = match phase {
                "convert" => t("extVideo.phaseConvert"),
                "install" => t("extAudio.install"),
                _ => t("extVideo.phaseDownload"),
            };
            body = body
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .text_size(px(12.))
                        .child(label)
                        .child(
                            percent
                                .map(|p| format!("{p}%"))
                                .unwrap_or_else(|| "…".into()),
                        ),
                )
                .child(
                    div()
                        .relative()
                        .h(px(8.))
                        .rounded_full()
                        .overflow_hidden()
                        .bg(p.highest)
                        .child(
                            div()
                                .h_full()
                                .w(relative(percent.unwrap_or(0) as f32 / 100.))
                                .rounded_full()
                                .bg(p.accent),
                        )
                        .child(self.record_bounds("video-progress")),
                );
        }
        let footer = div()
            .relative()
            .flex_shrink_0()
            .flex()
            .flex_wrap()
            .justify_end()
            .gap(px(8.))
            .px(px(20.))
            .pt(px(12.))
            .pb(px(20.))
            .border_t_1()
            .border_color(p.border)
            .child(self.video_button(
                "video-cancel",
                t("poll.cancel"),
                UiAction::Close,
                true,
                false,
                cx,
            ))
            .when(ready != Some(false), |d| {
                d.child(self.video_button(
                    "video-download",
                    if matches!(phase, "download" | "convert") {
                        t("extVideo.downloading")
                    } else {
                        t("extVideo.download")
                    },
                    UiAction::VideoDownload,
                    info.is_some() && height.is_some() && !busy,
                    true,
                    cx,
                ))
            })
            .child(self.record_bounds("video-import-footer"));
        div()
            .id("video-import-backdrop")
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .p(px(16.))
            .bg(rgba(0x00000080))
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.act(UiAction::Close, window, cx)),
            )
            .child(
                div()
                    .id("video-import-dialog")
                    .relative()
                    .w(px(500.))
                    .max_w_full()
                    .max_h(window.viewport_size().height - px(32.))
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .rounded(px(16.))
                    .bg(p.high)
                    .text_color(p.text)
                    .shadow_lg()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .px(px(20.))
                            .pt(px(20.))
                            .flex_shrink_0()
                            .text_size(px(15.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(t("extVideo.title")),
                    )
                    .child(body)
                    .child(footer)
                    .child(self.record_bounds("video-import-dialog")),
            )
            .into_any_element()
    }
    #[cfg(debug_assertions)]
    pub(super) fn chat_video_status(&self, cx: &App) -> Value {
        self.chat_video.as_ref().map(|v| json!({"url":v.url.read(cx).value().to_string(),"start":v.start.read(cx).value().to_string(),"end":v.end.read(cx).value().to_string(),"room":v.room,"owner":v.owner,"request":v.request,"ready":v.ready,"height":v.height,"limit":v.limit,"phase":v.phase,"progress":v.progress,"info":v.info,"error":v.error})).unwrap_or(Value::Null)
    }
}

fn duration(value: f64) -> String {
    let sec = value.max(0.).round() as u64;
    if sec >= 3600 {
        format!("{}:{:02}:{:02}", sec / 3600, sec / 60 % 60, sec % 60)
    } else {
        format!("{}:{:02}", sec / 60, sec % 60)
    }
}
fn size(bytes: u64) -> String {
    if bytes >= 1_000_000 {
        format!("{:.1} {}", bytes as f64 / 1_048_576., t("gpui.megabytes"))
    } else {
        format!("{} {}", bytes.div_ceil(1024), t("gpui.kilobytes"))
    }
}
