use super::*;
use super::video_sites::{BrowserFlow, BrowserPanel, BrowserPick};
use crate::{
    chat_video::{FetchedSource, Imported, Info, Step},
    video_browser::Site,
    ytdlp::{Browser, BrowserAccess},
};

/// Shortest excerpt accepted by the trimmer of the video of the chat.
const CHAT_VIDEO_MIN_SECONDS: f64 = 1.0;
/// Height of the screen of the trimmer: the video fits in it without
/// distortion.
const CHAT_VIDEO_SCREEN_HEIGHT: f32 = 240.;
/// Width of the dialog while trimming (otherwise 500 px): a wider track makes
/// the handles more precise on a long video.
const CHAT_VIDEO_TRIM_WIDTH: f32 = 600.;

/// Consent local to this dialog and to this exact URL. The choice survives
/// neither a change of URL, nor the closing, nor a change of room/account; it
/// is never asked for again automatically.
struct AuthorizedBrowser {
    url: String,
    access: BrowserAccess,
    verified: bool,
}

struct BrowserRetry {
    /// Site of the refused link: texts of the panel and memory of the profile.
    site: Site,
    browser: Option<Browser>,
    error: Option<String>,
    authorized: Option<AuthorizedBrowser>,
    /// Browsers present on the device, listed when the panel opens.
    browsers: Vec<crate::browser_presence::PresentBrowser>,
    /// "Other profile" unfolded: field of the folder or the name of the
    /// profile.
    advanced: bool,
    /// "Always use this profile for this site" box.
    always: bool,
    /// Probe started at once with the "Always" profile of the site: the panel
    /// only shows on a failure.
    auto: bool,
    /// Silent refusal of X: post reserved to connected accounts, or without a
    /// video.
    hidden: bool,
}

impl BrowserRetry {
    fn new(app: &SionApp, site: Site) -> Self {
        Self {
            site,
            browser: app.remembered_browser(site),
            error: None,
            authorized: None,
            browsers: crate::browser_presence::present(),
            advanced: false,
            always: app.remembered_always(site),
            auto: false,
            hidden: false,
        }
    }
}

/// Snapshot of the panel for the render (the state would stay borrowed
/// otherwise).
struct RetryView {
    site: Site,
    browser: Option<Browser>,
    error: Option<String>,
    /// Allowed source, and whether its analysis succeeded.
    access: Option<(BrowserAccess, bool)>,
    browsers: Vec<crate::browser_presence::PresentBrowser>,
    advanced: bool,
    always: bool,
    auto: bool,
    hidden: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RequestKind {
    Probe,
    ProbeBrowser,
    Download,
    DownloadBrowser,
    Fetch,
    Finish,
    Other,
}

/// Target of the request really in flight. The consent and the check are made
/// on this target, never on the URL field, which may have changed.
struct PendingRequest {
    kind: RequestKind,
    url: String,
}

pub(super) struct VideoImport {
    room: String,
    owner: String,
    url: Entity<InputState>,
    profile: Entity<InputState>,
    /// Video downloaded in full, opened in the trimmer. Dropping it (closing,
    /// change of room or account) deletes it.
    source: Option<FetchedSource>,
    retry: Option<BrowserRetry>,
    probe_browser: bool,
    pending: Option<PendingRequest>,
    /// Automatic import requested: the probe chains the download itself instead
    /// of waiting for the list to be confirmed.
    auto: bool,
    /// Token of the current typing: each change of the URL increments it, which
    /// invalidates the delayed retry already scheduled.
    auto_generation: u64,
    /// Length of the URL at the previous change: a link that arrives in one go
    /// (paste) is probed without waiting for the end of the typing.
    url_len: usize,
    _subscriptions: Vec<Subscription>,
    pub request: Option<u64>,
    ready: Option<bool>,
    info: Option<Info>,
    pub height: Option<u32>,
    limit: u64,
    phase: &'static str,
    progress: Option<u64>,
    error: Option<String>,
    #[cfg(debug_assertions)]
    changes: u64,
    #[cfg(debug_assertions)]
    presses: u64,
    #[cfg(debug_assertions)]
    late_results: u64,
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
            if video.source.is_some() {
                // The playback releases the file before it is deleted (Windows
                // refuses to erase an open file).
                self.stop_import_audition("close");
                self.clear_import_trim();
            }
            drop(video);
        }
    }

    /// The dialog shows the trimmer on the downloaded video.
    pub(super) fn chat_video_trimming(&self) -> bool {
        self.chat_video
            .as_ref()
            .is_some_and(|video| video.source.is_some())
    }

    /// Opens the trimmer of the memes on the whole video: all of it is
    /// selected, with playback, frames and waveform as for a meme.
    fn open_chat_video_trimmer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((path, duration)) = self
            .chat_video
            .as_ref()
            .and_then(|video| video.source.as_ref())
            .map(|source| (source.path().to_path_buf(), source.duration))
        else {
            return;
        };
        self.stop_import_audition("source");
        self.clear_import_trim();
        self.import_trim = Some(audio_trim::Trimmer::new(
            duration,
            CHAT_VIDEO_MIN_SECONDS.min(duration),
            duration,
        ));
        self.ensure_trim_inputs(window, cx);
        self.start_import_trim_peaks(path.clone(), duration, window, cx);
        self.start_import_trim_frames(path, duration, window, cx);
        self.refresh_meme_still(window, cx);
        // "Import", which had the focus, disappears with the trimmer: without
        // giving the focus back to the window, Escape would no longer close the
        // dialog.
        self.focus.focus(window, cx);
    }

    /// "Attach": the chosen excerpt (nothing is cut when the whole video stays
    /// selected), converted when the limit of the server requires it.
    pub(super) fn attach_chat_video(&mut self, cx: &Context<Self>) {
        let _ = cx;
        let Some(video) = &self.chat_video else {
            return;
        };
        if video.request.is_some() {
            return;
        }
        let (Some(source), Some(trim)) = (&video.source, &self.import_trim) else {
            return;
        };
        let region = trim.region();
        let full = region.start <= 0.05 && region.end >= source.duration - 0.05;
        let step = Step::Finish {
            source: source.path().to_path_buf(),
            range: (!full).then_some((region.start, region.end)),
            title: video
                .info
                .as_ref()
                .map(|info| info.title.clone())
                .unwrap_or_default(),
        };
        self.stop_import_audition("attach");
        self.start_chat_video(step);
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
        let profile = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t("common.default"))
        });
        let mut subscriptions =
            vec![cx.subscribe_in(&url, window, |this, _, event, window, cx| {
                if let Some(video) = &mut this.chat_video {
                    match event {
                        InputEvent::Change => {
                            #[cfg(debug_assertions)]
                            {
                                video.changes += 1;
                            }
                            // Only a request on the old link (probe, download)
                            // is stale. The detection of yt-dlp goes on: it
                            // will resume the link typed while it was running
                            // (`auto_resume_detect`).
                            if matches!(video.phase, "probe" | "download") {
                                if let Some(id) = video.request.take() {
                                    this.backend.dispatch(Action::CancelChatVideo(id));
                                }
                                video.progress = None;
                                video.phase = "idle";
                                video.probe_browser = false;
                                video.pending = None;
                            }
                            video.info = None;
                            video.height = None;
                            video.error = None;
                            video.retry = None;
                            video.auto = false;
                            // A keystroke invalidates the scheduled retry, even
                            // when this URL is unusable.
                            video.auto_generation = video.auto_generation.wrapping_add(1);
                            let generation = video.auto_generation;
                            let value = video.url.read(cx).value().trim().to_owned();
                            let length = value.chars().count();
                            let pasted = length >= video.url_len + 8;
                            video.url_len = length;
                            if this.preferences.video_import_auto
                                && crate::chat_video::url(&value).is_ok()
                            {
                                // 700 ms: the time to finish typing a link
                                // without starting a probe. When pasted, it is
                                // complete.
                                let delay = if pasted { 0 } else { 700 };
                                cx.spawn_in(window, async move |this, cx| {
                                    cx.background_executor()
                                        .timer(Duration::from_millis(delay))
                                        .await;
                                    let _ = this.update_in(cx, |this, _, cx| {
                                        this.auto_import_debounced(generation, value, cx)
                                    });
                                })
                                .detach();
                            }
                        }
                        InputEvent::PressEnter { secondary: false, .. } => {
                            #[cfg(debug_assertions)]
                            {
                                video.presses += 1;
                            }
                            if this.preferences.video_import_auto {
                                this.act(UiAction::VideoAutoImport, window, cx)
                            } else {
                                this.act(UiAction::VideoAnalyze, window, cx)
                            }
                        }
                        _ => {}
                    }
                }
                cx.notify();
            })];
        subscriptions.push(cx.subscribe_in(
            &profile,
            window,
            |this, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    if let Some(video) = this.chat_video.as_mut() {
                        if let Some(retry) = &mut video.retry {
                            retry.error = None;
                            retry.authorized = None;
                        }
                        // Changing the profile invalidates the analysis that
                        // may have been obtained with the old choice.
                        video.info = None;
                        video.height = None;
                        video.error = None;
                    }
                    cx.notify();
                }
            },
        ));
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
            profile,
            source: None,
            retry: None,
            probe_browser: false,
            pending: None,
            auto: false,
            auto_generation: 0,
            url_len: 0,
            _subscriptions: subscriptions,
            request: None,
            ready: None,
            info: None,
            height: None,
            limit: crate::composer::FALLBACK_LIMIT,
            phase: "idle",
            progress: None,
            error: None,
            #[cfg(debug_assertions)]
            changes: 0,
            #[cfg(debug_assertions)]
            presses: 0,
            #[cfg(debug_assertions)]
            late_results: 0,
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
        video.phase = match &step {
            Step::Detect => "detect",
            Step::Install => "install",
            Step::Probe { .. } | Step::ProbeBrowser { .. } => "probe",
            Step::Download { .. } | Step::DownloadBrowser { .. } | Step::Fetch { .. } => {
                "download"
            }
            Step::Finish { .. } => "prepare",
        };
        video.probe_browser = matches!(&step, Step::ProbeBrowser { .. });
        video.pending = Some(match &step {
            Step::Probe { url } => PendingRequest {
                kind: RequestKind::Probe,
                url: url.clone(),
            },
            Step::ProbeBrowser { url, .. } => PendingRequest {
                kind: RequestKind::ProbeBrowser,
                url: url.clone(),
            },
            Step::Download { url, .. } => PendingRequest {
                kind: RequestKind::Download,
                url: url.clone(),
            },
            Step::DownloadBrowser { url, .. } => PendingRequest {
                kind: RequestKind::DownloadBrowser,
                url: url.clone(),
            },
            Step::Fetch { url, .. } => PendingRequest {
                kind: RequestKind::Fetch,
                url: url.clone(),
            },
            Step::Finish { .. } => PendingRequest {
                kind: RequestKind::Finish,
                url: String::new(),
            },
            Step::Detect | Step::Install => PendingRequest {
                kind: RequestKind::Other,
                url: String::new(),
            },
        });
        self.backend.dispatch(Action::ChatVideo {
            id,
            owner: video.owner.clone(),
            step,
        });
    }
    /// "Import": the whole video is downloaded then opened in the trimmer,
    /// entirely selected; the user keeps a passage or attaches it as it is.
    pub(super) fn download_chat_video(&mut self, cx: &Context<Self>) {
        self.download_chat_video_as(false, cx);
    }

    /// Automatic import: the best quality under the limit, attached without
    /// going through the trimmer (a long video is never chosen alone, see
    /// `Info::auto_pick`).
    fn download_chat_video_direct(&mut self, cx: &Context<Self>) {
        self.download_chat_video_as(true, cx);
    }

    fn download_chat_video_as(&mut self, direct: bool, cx: &Context<Self>) {
        let Some(video) = &mut self.chat_video else {
            return;
        };
        if video.request.is_some() || video.source.is_some() {
            return;
        }
        let (Some(info), Some(height)) = (&video.info, video.height) else {
            return;
        };
        let raw = video.url.read(cx).value().trim().to_owned();
        let canonical = crate::video_browser::site_video_url(&raw)
            .ok()
            .map(|(_, url)| url);
        let authorized = video
            .retry
            .as_ref()
            .and_then(|retry| retry.authorized.as_ref())
            .filter(|authorized| {
                authorized.verified
                    && canonical
                        .as_deref()
                        .is_some_and(|canonical| authorized.url == canonical)
            })
            .map(|authorized| authorized.access.clone());
        if !direct {
            let browser = match (authorized, canonical) {
                (Some(browser), Some(url)) => Some((browser, url)),
                _ => None,
            };
            let step = match browser {
                Some((browser, url)) => Step::Fetch {
                    url,
                    height,
                    browser: Some(browser),
                },
                None => Step::Fetch {
                    url: raw,
                    height,
                    browser: None,
                },
            };
            self.start_chat_video(step);
            return;
        }
        let step = match (authorized, canonical) {
            (Some(browser), Some(url)) => Step::DownloadBrowser {
                url,
                height,
                range: None,
                title: info.title.clone(),
                duration: info.duration,
                browser,
            },
            _ => Step::Download {
                url: raw,
                height,
                range: None,
                title: info.title.clone(),
                duration: info.duration,
            },
        };
        self.start_chat_video(step);
    }

    /// Any analysis from the "Analyse" button starts anonymously again: an
    /// earlier browser consent is never reused implicitly.
    pub(super) fn analyze_chat_video(&mut self, cx: &Context<Self>) {
        self.probe_chat_video(false, cx);
    }

    /// Automatic import: same reset as "Analyse", but the probe is marked to
    /// chain the download itself.
    pub(super) fn auto_import_chat_video(&mut self, cx: &Context<Self>) {
        self.probe_chat_video(true, cx);
    }

    fn probe_chat_video(&mut self, auto: bool, cx: &Context<Self>) {
        if let Some(video) = &self.chat_video {
            // A retry in progress must not lose its consent because of a
            // concurrent keystroke.
            if video.request.is_some() {
                return;
            }
        }
        if let Some(video) = &mut self.chat_video {
            video.retry = None;
            video.probe_browser = false;
            video.pending = None;
            video.info = None;
            video.height = None;
            video.error = None;
            video.auto = auto;
            // An explicit intent replaces the waiting delayed retry.
            video.auto_generation = video.auto_generation.wrapping_add(1);
        }
        let url = self.video_url(cx);
        if url.is_empty() {
            if let Some(video) = &mut self.chat_video {
                video.auto = false;
            }
            return;
        }
        // "Always" profile remembered for this site: the probe starts at once
        // with it, without an anonymous attempt nor a question.
        if let Some((address, access)) = self.always_access(&url) {
            let mut retry = BrowserRetry::new(self, access.site());
            retry.browser = Some(access.browser());
            retry.always = true;
            retry.auto = true;
            retry.authorized = Some(AuthorizedBrowser {
                url: address.clone(),
                access: access.clone(),
                verified: false,
            });
            if let Some(video) = &mut self.chat_video {
                video.retry = Some(retry);
            }
            self.start_chat_video(Step::ProbeBrowser {
                url: address,
                browser: access,
            });
            return;
        }
        self.start_chat_video(Step::Probe { url });
    }

    /// Delayed retry: it only fires when the typing, the field and the state of
    /// the request are still those that scheduled it.
    fn auto_import_debounced(&mut self, generation: u64, value: String, cx: &mut Context<Self>) {
        let Some(video) = &self.chat_video else {
            return;
        };
        if !self.preferences.video_import_auto
            || video.auto_generation != generation
            || video.request.is_some()
            || video.info.is_some()
            || video.url.read(cx).value().trim() != value
        {
            return;
        }
        self.auto_import_chat_video(cx);
    }

    /// Switch in the dialog: in automatic mode with a valid link and no
    /// analysis displayed, the probe starts again at once; in manual mode, the
    /// "Analyse" button comes back at the next render.
    pub(super) fn video_import_auto_changed(&mut self, cx: &mut Context<Self>) {
        if self.preferences.video_import_auto {
            let url = self.video_url(cx);
            let waiting = self
                .chat_video
                .as_ref()
                .is_some_and(|video| video.request.is_none() && video.info.is_none());
            if waiting && crate::chat_video::url(&url).is_ok() {
                self.auto_import_chat_video(cx);
            }
        }
        cx.notify();
    }

    pub(super) fn toggle_chat_video_browser_advanced(&mut self) {
        if let Some(retry) = self.chat_video.as_mut().and_then(|video| video.retry.as_mut()) {
            retry.advanced = !retry.advanced;
        }
    }

    /// Click on a browser: tries again with it at once (typed profile, only
    /// profile or none readable), or shows the list of its profiles.
    pub(super) fn pick_chat_video_browser(&mut self, browser: Browser, cx: &Context<Self>) {
        let Some(video) = &self.chat_video else {
            return;
        };
        if video.request.is_some() {
            return;
        }
        let Some(site) = video.retry.as_ref().map(|retry| retry.site) else {
            return;
        };
        let typed = video.profile.read(cx).value().to_string();
        match self.browser_pick(site, browser, &typed) {
            Ok(BrowserPick::Launch(access)) => self.launch_chat_video_browser(access, cx),
            Ok(BrowserPick::List) => {
                if let Some(retry) = self.chat_video.as_mut().and_then(|video| video.retry.as_mut()) {
                    retry.browser = Some(browser);
                    retry.error = None;
                }
            }
            Err(key) => {
                if let Some(retry) = self.chat_video.as_mut().and_then(|video| video.retry.as_mut()) {
                    retry.browser = Some(browser);
                }
                self.set_retry_error(t(key));
            }
        }
    }

    /// Click on a profile of the list.
    pub(super) fn pick_chat_video_profile(
        &mut self,
        browser: Browser,
        dir: &std::path::Path,
        cx: &Context<Self>,
    ) {
        let Some(video) = &self.chat_video else {
            return;
        };
        if video.request.is_some() {
            return;
        }
        let Some(site) = video.retry.as_ref().map(|retry| retry.site) else {
            return;
        };
        match self.browser_profile_access(site, browser, dir) {
            Some(access) => self.launch_chat_video_browser(access, cx),
            None => self.set_retry_error(t("gpui.videoSites.profileGone")),
        }
    }

    pub(super) fn toggle_chat_video_always(&mut self) {
        let Some(video) = &mut self.chat_video else {
            return;
        };
        let verified = match &mut video.retry {
            Some(retry) => {
                retry.always = !retry.always;
                retry
                    .authorized
                    .as_ref()
                    .filter(|authorized| authorized.verified)
                    .map(|authorized| (authorized.access.clone(), retry.always))
            }
            None => None,
        };
        // Ticked after a successful analysis: the choice holds at once.
        if let Some((access, always)) = verified {
            self.remember_video_site(&access, always);
        }
    }

    /// "Change": the analysis obtained with this profile is forgotten and the
    /// choice of the browser comes back, without starting anything.
    pub(super) fn change_chat_video_browser(&mut self) {
        let Some(video) = &mut self.chat_video else {
            return;
        };
        if video.request.is_some() {
            return;
        }
        if let Some(retry) = &mut video.retry {
            retry.authorized = None;
            retry.error = None;
            retry.auto = false;
        }
        video.info = None;
        video.height = None;
        video.error = None;
        video.auto = false;
    }

    fn set_retry_error(&mut self, message: &str) {
        if let Some(retry) = self
            .chat_video
            .as_mut()
            .and_then(|video| video.retry.as_mut())
        {
            retry.error = Some(message.to_owned());
        }
    }

    /// Explicitly allowed retry: the only one that builds a cookie source, and
    /// only for the URL currently displayed and its site.
    fn launch_chat_video_browser(&mut self, access: BrowserAccess, cx: &Context<Self>) {
        let auto = self.preferences.video_import_auto;
        let Some(video) = &self.chat_video else {
            return;
        };
        if video.request.is_some() {
            return;
        }
        let raw = video.url.read(cx).value().trim().to_owned();
        let address = match crate::video_browser::authorized_url(&raw, &access) {
            Ok(address) => address,
            Err(_) => {
                self.set_retry_error(t("gpui.invalidVideoUrl"));
                return;
            }
        };
        if let Some(video) = self.chat_video.as_mut() {
            if let Some(retry) = &mut video.retry {
                retry.browser = Some(access.browser());
                retry.authorized = Some(AuthorizedBrowser {
                    url: address.clone(),
                    access: access.clone(),
                    verified: false,
                });
                retry.error = None;
                retry.auto = false;
            }
            video.info = None;
            video.height = None;
            video.error = None;
            // An allowed probe that succeeds goes on with the automatic import.
            video.auto = auto;
        }
        self.start_chat_video(Step::ProbeBrowser {
            url: address,
            browser: access,
        });
    }

    /// Local fallback: same file picker as the paperclip of the composer, then
    /// the attachment stays a simple draft.
    pub(super) fn attach_local_chat_video(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cancel_chat_video();
        self.act(UiAction::Close, window, cx);
        self.pick_attachments();
        self.composer
            .update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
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
        if self.chat_video.as_ref().is_none_or(|v| v.request != Some(id)) {
            #[cfg(debug_assertions)]
            if let Some(video) = self.chat_video.as_mut() {
                video.late_results += 1;
            }
        }
        let Some(video) = self.chat_video.as_mut().filter(|v| v.request == Some(id)) else {
            return;
        };
        video.request = None;
        video.phase = "idle";
        video.progress = None;
        let pending = video.pending.take();
        let browser_probe = std::mem::take(&mut video.probe_browser);
        let mut auto_download = None;
        let mut resume_auto = false;
        // Panel opened by this refusal (site), profile that has just worked.
        let mut opened: Option<Site> = None;
        let mut remember: Option<(BrowserAccess, bool)> = None;
        match result {
            Err(error) => {
                // A failure gives the hand back: the next attempt will go
                // through an explicit intent (typing, button).
                video.auto = false;
                // Only a failed probe can open the retry. A download error must
                // never allow a consent for another target than the one really
                // probed.
                let probe_failure = pending.as_ref().is_some_and(|pending| {
                    matches!(pending.kind, RequestKind::Probe | RequestKind::ProbeBrowser)
                });
                let refusal = pending.as_ref().and_then(|pending| {
                    crate::video_browser::site_login_required(&pending.url, &error)
                });
                let authenticated = video
                    .retry
                    .as_ref()
                    .is_some_and(|retry| retry.authorized.is_some());
                if probe_failure {
                    if authenticated || refusal.is_some() {
                        match (&mut video.retry, refusal) {
                            (None, Some(site)) => {
                                // Preselection and box read after this block:
                                // `self` is already borrowed here.
                                opened = Some(site);
                                video.retry = Some(BrowserRetry {
                                    site,
                                    browser: None,
                                    error: None,
                                    authorized: None,
                                    browsers: crate::browser_presence::present(),
                                    advanced: false,
                                    always: false,
                                    auto: false,
                                    hidden: crate::video_browser::maybe_hidden(site, &error),
                                });
                            }
                            (Some(retry), _) => {
                                retry.error = None;
                                // The "Always" profile failed: the choice is
                                // displayed, with the reason.
                                retry.auto = false;
                            }
                            (None, None) => {}
                        }
                    } else {
                        video.retry = None;
                    }
                }
                // The anonymous stderr of the extractor may quote cookie
                // options: the interface only shows a stable message. An
                // authenticated failure already is a fixed localised message
                // and stays so, for the same audience refusal too.
                video.error = Some(match refusal.filter(|_| !authenticated) {
                    Some(site) => login_required_message(site),
                    None => error,
                });
            }
            Ok(Imported::Ready { installed, limit }) => {
                video.ready = Some(installed);
                video.limit = limit;
                // A link pasted during the initial detection was ignored since
                // it could not be probed: resume it now that the detection has
                // answered.
                resume_auto = auto_resume_detect(
                    installed,
                    self.preferences.video_import_auto,
                    video.request.is_none(),
                    video.info.is_some(),
                    video.url.read(cx).value().trim(),
                );
            }
            Ok(Imported::Info(info)) => {
                if browser_probe
                    && let (Some(pending), Some(retry)) = (
                        pending.as_ref().filter(|pending| {
                            pending.kind == RequestKind::ProbeBrowser
                        }),
                        video.retry.as_mut(),
                    ) {
                        let always = retry.always;
                        if let Some(authorized) = retry
                            .authorized
                            .as_mut()
                            .filter(|authorized| authorized.url == pending.url)
                        {
                            authorized.verified = true;
                            remember = Some((authorized.access.clone(), always));
                        }
                    }
                let auto = std::mem::take(&mut video.auto);
                let pick = info.auto_pick(video.limit);
                let current = video.url.read(cx).value().trim().to_owned();
                auto_download = auto_download_height(auto, pending.as_ref(), &current, pick);
                video.height = info.preferred(video.limit);
                video.info = Some(info);
            }
            Ok(Imported::Source(source)) => {
                video.source = Some(source);
                self.open_chat_video_trimmer(window, cx);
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
        if let Some(site) = opened {
            let (browser, always) = (self.remembered_browser(site), self.remembered_always(site));
            if let Some(retry) = self.chat_video.as_mut().and_then(|video| video.retry.as_mut()) {
                retry.browser = browser;
                retry.always = always;
            }
        }
        if let Some((access, always)) = remember {
            self.remember_video_site(&access, always);
        }
        if let Some(height) = auto_download {
            if let Some(video) = &mut self.chat_video {
                video.height = Some(height);
            }
            self.download_chat_video_direct(cx);
        }
        if resume_auto {
            self.auto_import_chat_video(cx);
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
        let base = if primary {
            self.filled_button(id, label, if enabled { action } else { UiAction::Noop }, cx)
        } else {
            self.control(id, if enabled { action } else { UiAction::Noop }, cx)
                .px(px(14.))
                .py(px(8.))
                .min_h(px(36.))
                .rounded(px(10.))
                .text_size(px(13.))
                .bg(p.highest)
                .text_color(p.text)
                .child(label)
        };
        base.relative()
            .opacity(if enabled { 1. } else { 0.5 })
            .child(self.record_bounds(id))
    }

    /// Switch of the dialog: automatic = probe and download as soon as there is
    /// a link, manual = "Analyse" button. Greyed out during a request, and the
    /// switch itself is then refused.
    fn auto_import_switch(&self, busy: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        div()
            .relative()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .min_w_0()
                    .child(div().text_size(px(12.)).child(t("gpui.ui.video_import_auto")))
                    .child(
                        div()
                            .text_size(px(10.))
                            .text_color(p.muted)
                            .child(t("gpui.ui.video_import_auto_hint")),
                    ),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .when(busy, |d| d.opacity(0.5))
                    .child(self.switch_control(
                        "video-import-auto",
                        self.preferences.video_import_auto,
                        cx,
                    )),
            )
            .child(self.record_bounds("video-import-auto"))
            .into_any_element()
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
        let auto = self.preferences.video_import_auto;
        let busy = video.request.is_some();
        let ready = video.ready;
        let info = video.info.clone();
        let height = video.height;
        let limit = video.limit;
        let phase = video.phase;
        let percent = video.progress;
        let error = video.error.clone();
        let retry = video.retry.as_ref().map(|retry| RetryView {
            site: retry.site,
            browser: retry.browser,
            error: retry.error.clone(),
            access: retry
                .authorized
                .as_ref()
                .map(|authorized| (authorized.access.clone(), authorized.verified)),
            browsers: retry.browsers.clone(),
            advanced: retry.advanced,
            always: retry.always,
            auto: retry.auto,
            hidden: retry.hidden,
        });
        // A probe started at once with the "Always" profile only shows the
        // "Signing in … · Change" line; a failure opens the choice again.
        let retry_visible = retry
            .as_ref()
            .is_some_and(|retry| !(retry.auto && error.is_none()))
            && (error.is_some() || info.is_none());
        let source = video
            .source
            .as_ref()
            .map(|source| (source.duration, source.size));
        let trimming = source.is_some();
        let inputs = [video.url.clone(), video.profile.clone()];
        let address_empty = inputs[0].read(cx).value().trim().is_empty();
        let field = |index: usize, id: &'static str, disabled: bool| {
            div()
                .relative()
                .flex_1()
                .min_w_0()
                .px(px(12.))
                .py(px(4.))
                .border_1()
                .border_color(p.border)
                .rounded(px(10.))
                .bg(p.high)
                .child(
                    Input::new(&inputs[index])
                        .appearance(false)
                        .bordered(false)
                        // During the detection of yt-dlp (1 to 2 s at the first
                        // start), the link can already be pasted: it is probed
                        // as soon as the detection answers.
                        .disabled(
                            disabled
                                || trimming
                                || (busy && !matches!(phase, "probe" | "detect")),
                        )
                        .text_size(px(13.)),
                )
                .child(self.record_bounds(id))
        };
        let body_max = (window.viewport_size().height - px(160.)).max(px(100.));
        // The padding lives in the content in the normal flow, never on the
        // scrolling area: GPUI computes the maximum on the union of the direct
        // children then adds the padding of the area, which gave 32 px of ghost
        // travel (and a bar) on a form that fitted.
        let mut content = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .px(px(20.))
            .py(px(16.));
        if let (Some((duration, size)), Some(info)) = (source, &info) {
            // Downloaded video: screen, then the trimmer of the memes.
            // Everything is selected at first: "Attach" sends the whole video.
            content = content
                .child(div().text_size(px(12.)).text_color(p.muted).child(format!(
                    "{} · {}",
                    info.title,
                    format_duration(duration)
                )))
                .child(self.render_trim_screen(
                    relative(1.),
                    px(CHAT_VIDEO_SCREEN_HEIGHT),
                    "video-trim-screen",
                ))
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(p.muted)
                        .child(t("gpui.videoTrimHint")),
                )
                .child(self.render_sound_trimmer(busy, cx));
            if let Some(trim) = &self.import_trim {
                let region = trim.region();
                let estimate = if duration > 0. {
                    (size as f64 * region.length() / duration).round() as u64
                } else {
                    size
                };
                let text = if estimate > limit {
                    t_args(
                        "gpui.videoExcerptCompress",
                        &[
                            ("size", format_size(estimate)),
                            ("limit", format_size(limit)),
                        ],
                    )
                } else {
                    t_args("gpui.videoExcerptAsIs", &[("size", format_size(estimate))])
                };
                content = content.child(
                    div()
                        .relative()
                        .text_size(px(11.))
                        .text_color(p.muted)
                        .child(text)
                        .child(self.record_bounds("video-excerpt-size")),
                );
            }
        } else if ready == Some(false) {
            content = content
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
            // In automatic mode, the field takes the whole width: no "Analyse"
            // button, the probe starts as soon as the link is recognised.
            let mut url_row = div()
                .flex()
                .gap(px(6.))
                .items_center()
                .child(field(0, "video-url", false));
            if !auto {
                url_row = url_row.child(self.video_button(
                    "video-analyze",
                    if phase == "probe" {
                        t("extAudio.analyzing")
                    } else {
                        t("extAudio.analyze")
                    },
                    UiAction::VideoAnalyze,
                    ready == Some(true) && !address_empty && !busy,
                    false,
                    cx,
                ));
            }
            content = content.child(url_row);
            if auto && phase == "probe" {
                content = content.child(
                    div()
                        .text_size(px(11.))
                        .text_color(p.muted)
                        .child(t("extAudio.analyzing")),
                );
            }
            content = content.child(self.auto_import_switch(busy, cx));
            if let (None, Some(retry)) = (&info, retry.as_ref().filter(|retry| retry.auto && busy))
                && let Some((access, _)) = &retry.access {
                    content = content.child(self.render_browser_using(
                        BrowserFlow::Chat,
                        "video-browser-using",
                        access,
                        retry.always,
                        busy,
                        cx,
                    ));
                }
            if let Some(info) = &info {
                content = content.child(div().text_size(px(12.)).text_color(p.muted).child(format!(
                    "{} · {}",
                    info.title,
                    format_duration(info.duration)
                )));
                if let Some(retry) = &retry
                    && let Some((access, true)) = &retry.access {
                        content = content.child(self.render_browser_using(
                            BrowserFlow::Chat,
                            "video-browser-using",
                            access,
                            retry.always,
                            busy,
                            cx,
                        ));
                    }
                if height.is_some() {
                    let full = info
                        .options
                        .iter()
                        .find(|format| Some(format.height) == height)
                        .map(|format| format.size)
                        .unwrap_or(0);
                    content = content.child(
                        div()
                            .relative()
                            .text_size(px(11.))
                            .text_color(p.muted)
                            .child(t_args(
                                "gpui.videoFullThenTrim",
                                &[(
                                    "size",
                                    if full == 0 {
                                        t("extVideo.sizeUnknown").to_owned()
                                    } else {
                                        format_size(full)
                                    },
                                )],
                            ))
                            .child(self.record_bounds("video-full-download")),
                    );
                }
                let mut options = div().flex().flex_col().gap(px(4.));
                for format in &info.options {
                    let selected = Some(format.height) == height;
                    let estimate = format.size;
                    let badge = if estimate == 0 {
                        t("extVideo.recodeIfTooBig").to_owned()
                    } else if estimate > limit {
                        t_args("extVideo.compressToAv1", &[("size", format_size(limit))])
                    } else {
                        t("extVideo.asIs").to_owned()
                    };
                    options = options.child(self.quality_option(
                        format!("video-quality-{}", format.height),
                        if busy {
                            UiAction::Noop
                        } else {
                            UiAction::VideoQuality(format.height)
                        },
                        selected,
                        format.height,
                        format!("{} · {}", format.codec, badge),
                        estimate,
                        cx,
                    ));
                }
                content = content
                    .child(options)
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(p.muted)
                            .child(t_args("extVideo.serverLimit", &[("size", format_size(limit))])),
                    )
                    .child(
                        div()
                            .text_size(px(10.))
                            .text_color(p.muted)
                            .child(t("extVideo.recodeHint")),
                    );
            }
        }
        // With the sign-in panel, the error is shown there: the refusal of
        // Instagram does not show twice (banner then title).
        if let Some(error) = error.clone().filter(|_| !retry_visible) {
            content = content.child(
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
        if let (true, Some(retry)) = (retry_visible, retry) {
            let refusal = login_required_message(retry.site);
            let error = retry
                .error
                .or_else(|| error.clone().filter(|message| *message != refusal));
            let probing = busy && phase == "probe";
            let panel = self.render_browser_choice(
                BrowserPanel {
                    flow: BrowserFlow::Chat,
                    site: retry.site,
                    browsers: retry.browsers,
                    selected: retry.browser,
                    trying: retry.access.filter(|_| probing).map(|(access, _)| access),
                    busy,
                    error,
                    advanced: retry.advanced,
                    field: Some(field(1, "video-browser-profile", busy).into_any_element()),
                    always: retry.always,
                    hidden: retry.hidden,
                },
                cx,
            );
            content = content.child(panel);
        }
        if matches!(phase, "download" | "convert" | "install" | "prepare") {
            let label = match phase {
                "convert" => t("extVideo.phaseConvert"),
                "install" => t("extAudio.install"),
                "prepare" => t("gpui.videoPhasePrepare"),
                _ => t("extVideo.phaseDownload"),
            };
            content = content
                .child(progress_label(label, percent))
                .child(
                    self.progress_bar("video-progress", percent)
                );
        }
        let handle = self.scroll_handle("video-import-body");
        let view = f32::from(handle.bounds().size.height).max(0.);
        let maximum = f32::from(handle.max_offset().y).max(0.);
        let offset = (-f32::from(handle.offset().y)).clamp(0., maximum);
        let total = view + maximum;
        // The probe and the bar are absolute siblings of the scrolling area:
        // inside it, they would move with the content and count in its size.
        let body = div()
            .relative()
            .flex()
            .flex_col()
            .min_h_0()
            .max_h(body_max)
            .child(
                div()
                    .id("video-import-body")
                    .min_h_0()
                    .max_h(body_max)
                    .flex_shrink_1()
                    .overflow_y_scroll()
                    .track_scroll(&handle)
                    .child(content),
            )
            .child(self.record_bounds("video-import-body"))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .w(px(1.))
                            .h(px(view))
                            .child(self.record_bounds("scroll-view-video-import-body")),
                    )
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .w(px(1.))
                            .h(px(total))
                            .child(self.record_bounds("scroll-total-video-import-body")),
                    )
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .w(px(1.))
                            .h(px(maximum))
                            .child(self.record_bounds("scroll-max-video-import-body")),
                    )
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .w(px(1.))
                            .h(px(offset))
                            .child(self.record_bounds("scroll-offset-video-import-body")),
                    )
                    .when_some(super::scroll::pouce(total, view, offset), |probe, rect| {
                        probe.child(
                            div()
                                .absolute()
                                .top(px(rect.top))
                                .right(px(2.))
                                .w(px(6.))
                                .h(px(rect.height))
                                .child(self.record_bounds("scroll-thumb-video-import-body")),
                        )
                    }),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .right_0()
                    .w(px(8.))
                    .child(self.scrollbar_over(
                        "video-import-body",
                        ScrollbarAxis::Vertical,
                        &handle,
                    )),
            );
        // "Import" only appears with something to import: a displayed analysis,
        // an import in progress or, in automatic mode, an ordinary failure to
        // retry. The sign-in panel has its own choices.
        let import_visible = !trimming
            && ready != Some(false)
            && (info.is_some()
                || matches!(phase, "download" | "convert")
                || (auto && error.is_some() && !retry_visible && !address_empty));
        let footer = div()
            .relative()
            .flex_shrink_0()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .px(px(20.))
            .pt(px(12.))
            .pb(px(20.))
            .border_t_1()
            .border_color(p.border)
            .child(if retry_visible {
                self.control(
                    "video-attach-local",
                    if busy { UiAction::Noop } else { UiAction::VideoAttachLocal },
                    cx,
                )
                .relative()
                .text_size(px(12.))
                .text_color(p.accent)
                .opacity(if busy { 0.5 } else { 1. })
                .child(t("extVideo.browserAttachDevice"))
                .child(self.record_bounds("video-attach-local"))
                .into_any_element()
            } else {
                div().into_any_element()
            })
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(self.video_button(
                        "video-cancel",
                        t("common.cancel"),
                        UiAction::Close,
                        true,
                        false,
                        cx,
                    ))
                    .when(trimming, |d| {
                        // The chosen excerpt goes to the draft; nothing is sent
                        // before "Send".
                        d.child(self.video_button(
                            "video-attach",
                            if matches!(phase, "prepare" | "convert") {
                                t("common.preparing")
                            } else {
                                t("gpui.videoAttach")
                            },
                            UiAction::VideoAttach,
                            !busy,
                            true,
                            cx,
                        ))
                    })
                    .when(import_visible, |d| {
                        // Without a displayed analysis, the button starts the
                        // automatic probe again: the same gesture as pasting a
                        // link.
                        let automatic = info.is_none() && auto;
                        d.child(self.video_button(
                            "video-download",
                            if matches!(phase, "download" | "convert") {
                                t("extVideo.downloading")
                            } else {
                                t("extVideo.download")
                            },
                            if automatic {
                                UiAction::VideoAutoImport
                            } else {
                                UiAction::VideoDownload
                            },
                            (info.is_some() && height.is_some() && !busy)
                                || (automatic && ready == Some(true) && !address_empty && !busy),
                            true,
                            cx,
                        ))
                    }),
            )
            .child(self.record_bounds("video-import-footer"));
        self.modal_backdrop(
            "video-import-backdrop",
            rgba(0x00000080),
            Some(|this, window, cx| this.act(UiAction::Close, window, cx)),
            cx,
        )
        .flex()
        .items_center()
        .justify_center()
        .p(px(16.))
        .child(
            div()
                .id("video-import-dialog")
                .relative()
                .w(px(if trimming { CHAT_VIDEO_TRIM_WIDTH } else { 500. }))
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
    pub(super) fn chat_video_status(&self, window: &Window, cx: &App) -> Value {
        self.chat_video.as_ref().map(|v| json!({
            "url": v.url.read(cx).value().to_string(),
            "source": v.source.as_ref().map(|source| json!({
                "path": source.path(),
                "duration": source.duration,
                "size": source.size,
            })),
            "room": v.room,
            "owner": v.owner,
            "request": v.request,
            "ready": v.ready,
            "height": v.height,
            "limit": v.limit,
            "phase": v.phase,
            "progress": v.progress,
            "info": v.info,
            "error": v.error,
            "browser": v.retry.as_ref().and_then(|retry| retry.browser).map(Browser::id),
            "auto": v.auto,
            "auto_import": self.preferences.video_import_auto,
            "browser_retry": v.retry.is_some(),
            "browser_authorized": v.retry.as_ref().and_then(|retry| retry.authorized.as_ref()).is_some_and(|authorized| authorized.verified),
            "browser_error": v.retry.as_ref().and_then(|retry| retry.error.as_deref()),
            "browser_site": v.retry.as_ref().map(|retry| retry.site.id()),
            "browser_always": v.retry.as_ref().is_some_and(|retry| retry.always),
            "browser_auto": v.retry.as_ref().is_some_and(|retry| retry.auto),
            "browser_hidden": v.retry.as_ref().is_some_and(|retry| retry.hidden),
            "video_sites": self.preferences.video_sites.iter().map(|(site, memory)| (site.clone(), json!({
                "browser": memory.browser,
                "profile": memory.profile.is_some(),
                "always": memory.always,
            }))).collect::<serde_json::Map<_, _>>(),
            "profile_set": !v.profile.read(cx).value().trim().is_empty(),
            "focus": {
                "url": v.url.read(cx).focus_handle(cx).is_focused(window),
                "profile": v.profile.read(cx).focus_handle(cx).is_focused(window),
            },
            "changes": v.changes,
            "presses": v.presses,
            "late_results": v.late_results,
        })).unwrap_or(Value::Null)
    }
}

/// Resumption after the initial detection: the displayed link could not be
/// probed yet (the detection request occupied the slot). Only allowed with the
/// automatic import, the installed tool, no displayed analysis and a URL that
/// is still valid.
fn auto_resume_detect(
    installed: bool,
    auto: bool,
    idle: bool,
    has_info: bool,
    url: &str,
) -> bool {
    installed && auto && idle && !has_info && crate::chat_video::url(url).is_ok()
}

/// Pure decision of the automatic import: the probe must be that of the
/// displayed field and offer a format that fits under the limit. A URL changed
/// in the meantime, a manual probe or an unknown format leave the list to be
/// confirmed by the user.
fn auto_download_height(
    auto: bool,
    pending: Option<&PendingRequest>,
    current: &str,
    pick: Option<u32>,
) -> Option<u32> {
    if !auto {
        return None;
    }
    let pending = pending?;
    if !matches!(pending.kind, RequestKind::Probe | RequestKind::ProbeBrowser) {
        return None;
    }
    let same = if pending.kind == RequestKind::ProbeBrowser {
        matches!(
            crate::video_browser::site_video_url(current),
            Ok((_, url)) if url == pending.url
        )
    } else {
        pending.url == current
    };
    if same {
        pick
    } else {
        None
    }
}

/// "Instagram asks for a sign-in for this post."
pub(super) fn login_required_message(site: Site) -> String {
    t_args("gpui.videoSites.loginRequired", &[("site", site.label().to_owned())])
}

pub(super) fn format_duration(value: f64) -> String {
    // yt-dlp does not always know a duration before downloading (Instagram
    // DASH reports `duration: null`). Tauri prints "?" there; printing 0:00
    // advertised a zero-length reel.
    if !(value.is_finite() && value > 0.) {
        return "?".to_owned();
    }
    let sec = value.round() as u64;
    if sec >= 3600 {
        format!("{}:{:02}:{:02}", sec / 3600, sec / 60 % 60, sec % 60)
    } else {
        format!("{}:{:02}", sec / 60, sec % 60)
    }
}
impl SionApp {
    /// One radio row of a quality picker (chat video import and board URL
    /// import): dot, resolution, detail and estimated size. `key` is both the
    /// control id and the bounds recorded for the UI checks.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn quality_option(
        &self,
        key: String,
        action: UiAction,
        selected: bool,
        height: u32,
        detail: String,
        estimate: u64,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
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
        self.control(SharedString::from(key.clone()), action, cx)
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
                    .child(if height == 0 {
                        t("extVideo.original").into()
                    } else {
                        format!("{height}p")
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(11.))
                    .text_color(p.muted)
                    .child(detail),
            )
            .child(div().text_size(px(12.)).text_color(p.muted).child(
                if estimate == 0 {
                    t("extVideo.sizeUnknown").to_owned()
                } else {
                    format!("~{}", format_size(estimate))
                },
            ))
            .child(self.record_bounds(&key))
    }
}

pub(super) fn format_size(bytes: u64) -> String {
    if bytes >= 1_000_000 {
        format!("{:.1} {}", bytes as f64 / 1_048_576., t("gpui.megabytes"))
    } else {
        format!("{} {}", bytes.div_ceil(1024), t("gpui.kilobytes"))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        PendingRequest, RequestKind, auto_download_height, auto_resume_detect, format_duration,
    };

    fn pending(kind: RequestKind, url: &str) -> PendingRequest {
        PendingRequest {
            kind,
            url: url.into(),
        }
    }

    #[test]
    fn auto_resume_after_detect_needs_an_installed_idle_valid_link() {
        assert!(auto_resume_detect(
            true,
            true,
            true,
            false,
            "https://sion.test/a.mp4"
        ));
        // Neither in manual mode, nor without the tool, nor during a request,
        // nor when an analysis is already displayed, nor for a text that is not
        // a link.
        assert!(!auto_resume_detect(
            true,
            false,
            true,
            false,
            "https://sion.test/a.mp4"
        ));
        assert!(!auto_resume_detect(
            false,
            true,
            true,
            false,
            "https://sion.test/a.mp4"
        ));
        assert!(!auto_resume_detect(
            true,
            true,
            false,
            false,
            "https://sion.test/a.mp4"
        ));
        assert!(!auto_resume_detect(
            true,
            true,
            true,
            true,
            "https://sion.test/a.mp4"
        ));
        assert!(!auto_resume_detect(true, true, true, false, "pas un lien"));
    }

    #[test]
    fn auto_download_continues_only_the_probe_of_the_displayed_url() {
        let request = pending(RequestKind::Probe, "https://sion.test/a.mp4");
        assert_eq!(
            auto_download_height(true, Some(&request), "https://sion.test/a.mp4", Some(720)),
            Some(720)
        );
        // The user changed the link during the probe: never download the target
        // of the old request.
        assert_eq!(
            auto_download_height(true, Some(&request), "https://sion.test/b.mp4", Some(720)),
            None
        );
    }

    #[test]
    fn auto_download_requires_the_auto_intent_and_a_fitting_format() {
        let request = pending(RequestKind::Probe, "https://sion.test/a.mp4");
        assert_eq!(
            auto_download_height(false, Some(&request), "https://sion.test/a.mp4", Some(720)),
            None
        );
        assert_eq!(
            auto_download_height(true, Some(&request), "https://sion.test/a.mp4", None),
            None
        );
        // A download probe never starts an automatic import again.
        let download = pending(RequestKind::Download, "https://sion.test/a.mp4");
        assert_eq!(
            auto_download_height(true, Some(&download), "https://sion.test/a.mp4", Some(720)),
            None
        );
    }

    #[test]
    fn auto_download_compares_the_canonical_instagram_url_after_a_browser_probe() {
        let request = pending(
            RequestKind::ProbeBrowser,
            "https://www.instagram.com/reel/Abc/",
        );
        assert_eq!(
            auto_download_height(
                true,
                Some(&request),
                "https://www.instagram.com/reel/Abc/?utm_source=ig_web",
                Some(1080)
            ),
            Some(1080)
        );
    }

    #[test]
    fn unknown_duration_is_not_advertised_as_zero() {
        assert_eq!(format_duration(0.), "?");
        assert_eq!(format_duration(f64::NAN), "?");
        assert_eq!(format_duration(-1.), "?");
        assert_eq!(format_duration(63.066), "1:03");
        assert_eq!(format_duration(3_600.), "1:00:00");
    }
}
