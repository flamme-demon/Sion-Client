use super::*;
use crate::{
    chat_video::{Imported, Info, Step},
    ytdlp::{Browser, BrowserAccess},
};

/// Consentement local à cette boîte de dialogue et à cette URL exacte. Le
/// choix ne survit ni à une modification d'URL, ni à la fermeture, ni à un
/// changement de salon/compte ; il n'est jamais redemandé automatiquement.
struct AuthorizedBrowser {
    url: String,
    access: BrowserAccess,
    verified: bool,
}

struct BrowserRetry {
    browser: Option<Browser>,
    error: Option<String>,
    authorized: Option<AuthorizedBrowser>,
    /// Navigateurs présents sur l'appareil, relevés à l'ouverture du panneau.
    browsers: Vec<crate::browser_presence::PresentBrowser>,
    /// « Avancé » déplié : champ du profil de navigateur.
    advanced: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RequestKind {
    Probe,
    ProbeBrowser,
    Download,
    DownloadBrowser,
    Other,
}

/// Cible de la requête réellement en vol. Le consentement et la vérification
/// se font sur cette cible, jamais sur le champ d'URL qui a pu changer.
struct PendingRequest {
    kind: RequestKind,
    url: String,
}

pub(super) struct VideoImport {
    room: String,
    owner: String,
    url: Entity<InputState>,
    start: Entity<InputState>,
    end: Entity<InputState>,
    profile: Entity<InputState>,
    retry: Option<BrowserRetry>,
    probe_browser: bool,
    pending: Option<PendingRequest>,
    /// Import automatique demandé : la sonde enchaîne elle-même le
    /// téléchargement au lieu d'attendre la confirmation de la liste.
    auto: bool,
    /// Jeton de la frappe en cours : chaque changement d'URL l'incrémente,
    /// ce qui invalide la relance différée déjà programmée.
    auto_generation: u64,
    /// Longueur de l'URL au changement précédent : un lien arrivé d'un bloc
    /// (collage) se sonde sans attendre la fin d'une frappe.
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
        let profile = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t("extVideo.browserProfilePlaceholder"))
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
                            // Seule une requête sur l'ancien lien (sonde,
                            // téléchargement) est périmée. La détection de
                            // yt-dlp continue : elle reprendra le lien saisi
                            // pendant qu'elle tournait (`auto_resume_detect`).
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
                            // Une frappe invalide la relance programmée, même
                            // quand cette URL-ci est inutilisable.
                            video.auto_generation = video.auto_generation.wrapping_add(1);
                            let generation = video.auto_generation;
                            let value = video.url.read(cx).value().trim().to_owned();
                            let length = value.chars().count();
                            let pasted = length >= video.url_len + 8;
                            video.url_len = length;
                            if this.preferences.video_import_auto
                                && crate::chat_video::url(&value).is_ok()
                            {
                                // 700 ms : le temps de finir de taper un lien
                                // sans lancer de sonde. Collé, il est complet.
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
                        // Changer le profil invalide l'analyse qui aurait pu
                        // être obtenue avec l'ancien choix.
                        video.info = None;
                        video.height = None;
                        video.error = None;
                    }
                    cx.notify();
                }
            },
        ));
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
            profile,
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
            Step::Download { .. } | Step::DownloadBrowser { .. } => "download",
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
        let raw = video.url.read(cx).value().trim().to_owned();
        let canonical = crate::video_browser::instagram_video_url(&raw).ok();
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
        let step = match (authorized, canonical) {
            (Some(browser), Some(url)) => Step::DownloadBrowser {
                url,
                height,
                range,
                title: info.title.clone(),
                duration: info.duration,
                browser,
            },
            _ => Step::Download {
                url: raw,
                height,
                range,
                title: info.title.clone(),
                duration: info.duration,
            },
        };
        self.start_chat_video(step);
    }

    /// Toute analyse depuis le bouton « Analyser » repart en anonyme : un
    /// consentement navigateur antérieur n'est jamais réutilisé implicitement.
    pub(super) fn analyze_chat_video(&mut self, cx: &Context<Self>) {
        self.probe_chat_video(false, cx);
    }

    /// Import automatique : même remise à zéro que « Analyser », mais la
    /// sonde est marquée pour enchaîner elle-même le téléchargement.
    pub(super) fn auto_import_chat_video(&mut self, cx: &Context<Self>) {
        self.probe_chat_video(true, cx);
    }

    fn probe_chat_video(&mut self, auto: bool, cx: &Context<Self>) {
        if let Some(video) = &self.chat_video {
            // Une relance en cours ne doit pas être dépouillée de son
            // consentement par une entrée clavier concurrente.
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
            // Une intention explicite remplace la relance différée en attente.
            video.auto_generation = video.auto_generation.wrapping_add(1);
        }
        let url = self.video_url(cx);
        if url.is_empty() {
            if let Some(video) = &mut self.chat_video {
                video.auto = false;
            }
            return;
        }
        self.start_chat_video(Step::Probe { url });
    }

    /// Relance différée : elle ne tire que si la frappe, le champ et l'état de
    /// la requête sont restés ceux qui l'ont programmée.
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

    /// Bascule depuis le dialogue : en automatique avec un lien valide et
    /// aucune analyse affichée, la sonde repart tout de suite ; en manuel, le
    /// bouton « Analyser » réapparaît au rendu suivant.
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

    pub(super) fn select_chat_video_browser(&mut self, browser: Browser) {
        let Some(video) = &mut self.chat_video else {
            return;
        };
        if video.request.is_some() {
            return;
        }
        let Some(retry) = &mut video.retry else {
            return;
        };
        retry.browser = Some(browser);
        retry.error = None;
        retry.authorized = None;
        video.info = None;
        video.height = None;
        video.error = None;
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

    /// Relance explicitement consentie : elle seule construit une source de
    /// cookies, et uniquement pour l'URL actuellement affichée.
    pub(super) fn retry_chat_video_browser(&mut self, cx: &Context<Self>) {
        let auto = self.preferences.video_import_auto;
        let Some(video) = &self.chat_video else {
            return;
        };
        if video.request.is_some() {
            return;
        }
        let Some(retry) = &video.retry else {
            return;
        };
        let browser = retry.browser;
        let raw = video.url.read(cx).value().trim().to_owned();
        let profile = video.profile.read(cx).value().to_owned();
        let Some(browser) = browser else {
            self.set_retry_error(t("extVideo.browserChoose"));
            return;
        };
        let address = match crate::video_browser::instagram_video_url(&raw) {
            Ok(address) => address,
            Err(_) => {
                self.set_retry_error(t("gpui.invalidVideoUrl"));
                return;
            }
        };
        let access = match BrowserAccess::new(browser, Some(profile.as_str())) {
            Ok(access) => access,
            Err(_) => {
                self.set_retry_error(t("extVideo.browserProfileInvalid"));
                return;
            }
        };
        if let Some(video) = self.chat_video.as_mut() {
            if let Some(retry) = &mut video.retry {
                retry.authorized = Some(AuthorizedBrowser {
                    url: address.clone(),
                    access: access.clone(),
                    verified: false,
                });
                retry.error = None;
            }
            video.info = None;
            video.height = None;
            video.error = None;
            // Une sonde consentie qui aboutit continue l'import automatique.
            video.auto = auto;
        }
        self.start_chat_video(Step::ProbeBrowser {
            url: address,
            browser: access,
        });
    }

    /// Repli local : même sélecteur de fichiers que le trombone du compositeur,
    /// puis la pièce jointe reste une simple mise en brouillon.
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
        match result {
            Err(error) => {
                // Un échec rend la main : la prochaine tentative repassera
                // par une intention explicite (frappe, bouton).
                video.auto = false;
                // Seule une sonde échouée peut ouvrir la relance. Une erreur
                // de téléchargement ne doit jamais rendre un consentement
                // possible pour une autre cible que celle réellement sondée.
                let probe_failure = pending.as_ref().is_some_and(|pending| {
                    matches!(pending.kind, RequestKind::Probe | RequestKind::ProbeBrowser)
                });
                let refusal = pending.as_ref().is_some_and(|pending| {
                    crate::video_browser::instagram_video_url(&pending.url).is_ok()
                        && crate::video_browser::instagram_login_required(&error)
                });
                let authenticated = video
                    .retry
                    .as_ref()
                    .is_some_and(|retry| retry.authorized.is_some());
                if probe_failure {
                    if authenticated || refusal {
                        if video.retry.is_none() {
                            video.retry = Some(BrowserRetry {
                                browser: None,
                                error: None,
                                authorized: None,
                                browsers: crate::browser_presence::present(),
                                advanced: false,
                            });
                        } else if let Some(retry) = &mut video.retry {
                            retry.error = None;
                        }
                    } else {
                        video.retry = None;
                    }
                }
                // Le stderr anonyme de l'extracteur peut citer des options de
                // cookies : l'interface ne montre qu'un message stable. Un
                // échec authentifié est déjà un message localisé fixe et le
                // reste, y compris pour le même refus d'audience.
                video.error = Some(if !authenticated && refusal {
                    t("extVideo.instagramLoginRequired").to_owned()
                } else {
                    error
                });
            }
            Ok(Imported::Ready { installed, limit }) => {
                video.ready = Some(installed);
                video.limit = limit;
                // Un lien collé pendant la détection initiale a été ignoré
                // faute de pouvoir sonder : on le reprend maintenant que la
                // détection a répondu.
                resume_auto = auto_resume_detect(
                    installed,
                    self.preferences.video_import_auto,
                    video.request.is_none(),
                    video.info.is_some(),
                    video.url.read(cx).value().trim(),
                );
            }
            Ok(Imported::Info(info)) => {
                if browser_probe {
                    if let (Some(pending), Some(authorized)) = (
                        pending.as_ref().filter(|pending| {
                            pending.kind == RequestKind::ProbeBrowser
                        }),
                        video
                            .retry
                            .as_mut()
                            .and_then(|retry| retry.authorized.as_mut()),
                    ) {
                        if authorized.url == pending.url {
                            authorized.verified = true;
                        }
                    }
                }
                let auto = std::mem::take(&mut video.auto);
                let pick = info.auto_pick(video.limit);
                let current = video.url.read(cx).value().trim().to_owned();
                auto_download = auto_download_height(auto, pending.as_ref(), &current, pick);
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
        if let Some(height) = auto_download {
            if let Some(video) = &mut self.chat_video {
                video.height = Some(height);
            }
            self.download_chat_video(cx);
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

    /// Tuile d'un navigateur présent : son icône système (ou son initiale)
    /// et son nom. Un clic relance l'analyse avec ce navigateur.
    pub(super) fn browser_tile(
        &self,
        prefix: &str,
        present: &crate::browser_presence::PresentBrowser,
        action: UiAction,
        selected: bool,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let browser = present.browser;
        let id = SharedString::from(format!("{prefix}-{}", browser.id()));
        let icon = match &present.icon {
            Some(path) => img(path.clone()).size(px(32.)).into_any_element(),
            None => div()
                .size(px(32.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(p.high)
                .text_size(px(15.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(browser.label().chars().next().unwrap_or('?').to_string())
                .into_any_element(),
        };
        self.control(
            id.clone(),
            if enabled { action } else { UiAction::Noop },
            cx,
        )
        .relative()
        .w(px(84.))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(6.))
        .px(px(6.))
        .py(px(10.))
        .rounded(px(10.))
        .border_1()
        .border_color(if selected { p.accent } else { p.border })
        .bg(if selected { p.accent_container } else { p.high })
        .opacity(if enabled { 1. } else { 0.5 })
        .child(icon)
        .child(
            div()
                .text_size(px(12.))
                .text_color(p.text)
                .child(browser.label()),
        )
        .child(self.record_bounds(&id))
    }

    /// Interrupteur du dialogue : automatique = sonde et téléchargement dès le
    /// lien, manuel = bouton « Analyser » comme avant. Grisé pendant une
    /// requête, et la bascule elle-même est alors refusée.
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
        let retry = video.retry.as_ref().map(|retry| {
            (
                retry.browser,
                retry.error.clone(),
                retry
                    .authorized
                    .as_ref()
                    .is_some_and(|authorized| authorized.verified),
                retry.browsers.clone(),
                retry.advanced,
            )
        });
        let retry_visible = retry.is_some() && (error.is_some() || info.is_none());
        let range = info.as_ref().and_then(|i| {
            i.range(&video.start.read(cx).value(), &video.end.read(cx).value())
                .ok()
                .flatten()
        });
        let inputs = [
            video.url.clone(),
            video.start.clone(),
            video.end.clone(),
            video.profile.clone(),
        ];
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
                        // Pendant la détection de yt-dlp (1 à 2 s au premier
                        // lancement), le lien se colle déjà : il est sondé
                        // dès qu'elle répond.
                        .disabled(disabled || (busy && !matches!(phase, "probe" | "detect")))
                        .text_size(px(13.)),
                )
                .child(self.record_bounds(id))
        };
        let body_max = (window.viewport_size().height - px(160.)).max(px(100.));
        // Le padding vit dans le contenu en flux normal, jamais sur la zone
        // défilante : GPUI calcule le maximum sur l'union des enfants directs
        // puis y rajoute le padding de la zone, ce qui donnait 32 px de course
        // fantôme (et une barre) sur un formulaire qui tenait.
        let mut content = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .px(px(20.))
            .py(px(16.));
        if ready == Some(false) {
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
            // En automatique, le champ occupe toute la largeur : plus de
            // bouton « Analyser », la sonde part dès le lien reconnu.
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
            if let Some(info) = &info {
                content = content.child(div().text_size(px(12.)).text_color(p.muted).child(format!(
                    "{} · {}",
                    info.title,
                    format_duration(info.duration)
                )));
                if let Some((Some(browser), _, true, _, _)) = &retry {
                    content =
                        content.child(div().text_size(px(11.)).text_color(p.muted).child(t_args(
                            "extVideo.browserUsing",
                            &[("browser", browser.label().to_owned())],
                        )));
                }
                if info.duration > 300. {
                    content = content
                        .child(div().text_size(px(11.)).text_color(p.muted).child(t_args(
                            "extAudio.longHint",
                            &[("dur", format_duration(info.duration))],
                        )))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .child(div().text_size(px(12.)).child(t("extAudio.start")))
                                .child(field(1, "video-start", false))
                                .child(div().text_size(px(12.)).child(t("extAudio.end")))
                                .child(field(2, "video-end", false)),
                        );
                }
                if range.is_some() {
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
                                "extVideo.fullDownload",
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
                    let estimate = range
                        .map(|(s, e)| (format.size as f64 * (e - s) / info.duration).round() as u64)
                        .unwrap_or(format.size);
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
        // Avec le panneau de connexion, l'erreur y est affichée : le refus
        // d'Instagram ne s'affiche pas deux fois (bandeau puis titre).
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
        if retry_visible {
            let (selected, retry_error, _verified, browsers, advanced) = retry.unwrap();
            let refusal = t("extVideo.instagramLoginRequired");
            let panel_error =
                retry_error.or_else(|| error.clone().filter(|message| message != refusal));
            let probing = busy && phase == "probe";
            // Un clic sur un navigateur relance l'analyse avec lui : c'est le
            // consentement, donné pour ce lien et ce navigateur seulement.
            let mut choices = div().flex().flex_wrap().gap(px(8.));
            for present in &browsers {
                choices = choices.child(self.browser_tile(
                    "video-browser",
                    present,
                    UiAction::VideoBrowser(present.browser),
                    selected == Some(present.browser),
                    !busy,
                    cx,
                ));
            }
            let mut panel = div()
                .relative()
                .flex()
                .flex_col()
                .gap(px(10.))
                .p(px(12.))
                .rounded(px(10.))
                .border_1()
                .border_color(p.border)
                .bg(p.highest)
                .child(
                    div()
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(t("extVideo.browserRetryTitle")),
                )
                .child(div().text_size(px(12.)).child(t("extVideo.browserPick")))
                .child(choices);
            if let (true, Some(browser)) = (probing, selected) {
                panel = panel.child(div().text_size(px(11.)).text_color(p.muted).child(t_args(
                    "extVideo.browserProbing",
                    &[("browser", browser.label().to_owned())],
                )));
            }
            if let Some(message) = panel_error {
                panel = panel.child(
                    div()
                        .relative()
                        .text_size(px(11.))
                        .text_color(p.error)
                        .child(message)
                        .child(self.record_bounds("video-browser-error")),
                );
            }
            panel = panel
                .child(
                    div()
                        .text_size(px(10.))
                        .text_color(p.muted)
                        .child(t("extVideo.browserPrivacy")),
                )
                .child(
                    self.control("video-browser-advanced", UiAction::VideoBrowserAdvanced, cx)
                        .relative()
                        .flex()
                        .items_center()
                        .justify_start()
                        .gap(px(4.))
                        .text_size(px(11.))
                        .text_color(p.muted)
                        .child(
                            Icon::new(if advanced {
                                IconName::ChevronDown
                            } else {
                                IconName::ChevronRight
                            })
                            .size(px(12.)),
                        )
                        .child(t("extVideo.browserAdvanced"))
                        .child(self.record_bounds("video-browser-advanced")),
                );
            if advanced {
                panel = panel
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .child(t("extVideo.browserProfileLabel")),
                            )
                            .child(field(3, "video-browser-profile", busy)),
                    )
                    .child(
                        div()
                            .text_size(px(10.))
                            .text_color(p.muted)
                            .child(t("extVideo.browserDefaultProfile")),
                    )
                    .child(
                        div()
                            .text_size(px(10.))
                            .text_color(p.muted)
                            .child(t("extVideo.browserProfileHint")),
                    );
            }
            content = content.child(panel.child(self.record_bounds("video-browser-panel")));
        }
        if matches!(phase, "download" | "convert" | "install") {
            let label = match phase {
                "convert" => t("extVideo.phaseConvert"),
                "install" => t("extAudio.install"),
                _ => t("extVideo.phaseDownload"),
            };
            content = content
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
        let handle = self.scroll_handle("video-import-body");
        let view = f32::from(handle.bounds().size.height).max(0.);
        let maximum = f32::from(handle.max_offset().y).max(0.);
        let offset = (-f32::from(handle.offset().y)).clamp(0., maximum);
        let total = view + maximum;
        // La sonde et la barre sont des frères absolus de la zone défilante :
        // dans la zone, elles seraient translatées avec le contenu et
        // compteraient dans la taille du contenu.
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
        // « Importer » n'apparaît qu'avec quelque chose à importer : une
        // analyse affichée, un import en cours ou, en automatique, un échec
        // ordinaire à relancer. Le panneau de connexion a ses propres choix.
        let import_visible = ready != Some(false)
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
                        t("poll.cancel"),
                        UiAction::Close,
                        true,
                        false,
                        cx,
                    ))
                    .when(import_visible, |d| {
                        // Sans analyse affichée, le bouton relance la sonde
                        // automatique : c'est le même geste que coller un lien.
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
    pub(super) fn chat_video_status(&self, window: &Window, cx: &App) -> Value {
        self.chat_video.as_ref().map(|v| json!({
            "url": v.url.read(cx).value().to_string(),
            "start": v.start.read(cx).value().to_string(),
            "end": v.end.read(cx).value().to_string(),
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
            "profile_set": !v.profile.read(cx).value().trim().is_empty(),
            "focus": {
                "url": v.url.read(cx).focus_handle(cx).is_focused(window),
                "start": v.start.read(cx).focus_handle(cx).is_focused(window),
                "end": v.end.read(cx).focus_handle(cx).is_focused(window),
                "profile": v.profile.read(cx).focus_handle(cx).is_focused(window),
            },
            "changes": v.changes,
            "presses": v.presses,
            "late_results": v.late_results,
        })).unwrap_or(Value::Null)
    }
}

/// Reprise après la détection initiale : le lien affiché n'a pas encore pu
/// être sondé (la requête de détection occupait le créneau). Elle n'est
/// permise qu'avec l'import automatique, l'outil installé, aucune analyse
/// affichée et une URL encore valide.
fn auto_resume_detect(
    installed: bool,
    auto: bool,
    idle: bool,
    has_info: bool,
    url: &str,
) -> bool {
    installed && auto && idle && !has_info && crate::chat_video::url(url).is_ok()
}

/// Décision pure de l'import automatique : la sonde doit être celle du champ
/// affiché et proposer un format qui tient sous le plafond. Une URL modifiée
/// entre-temps, une sonde manuelle ou un format inconnu laissent la liste à
/// confirmer par l'utilisateur.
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
            crate::video_browser::instagram_video_url(current),
            Ok(url) if url == pending.url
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
        // Ni en manuel, ni sans outil, ni pendant une requête, ni quand une
        // analyse est déjà affichée, ni pour un texte qui n'est pas un lien.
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
        // L'utilisateur a changé de lien pendant la sonde : on ne télécharge
        // jamais la cible de l'ancienne requête.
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
        // Une sonde de téléchargement ne relance jamais un import automatique.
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
