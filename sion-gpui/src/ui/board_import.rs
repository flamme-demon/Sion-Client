use super::chat_video::{format_duration, format_size};
use super::video_sites::{BrowserFlow, BrowserPanel, BrowserPick};
use super::*;
use crate::imports::{
    BoardUrlOutcome, BoardUrlStep, ImportDraft, ImportIntent, ImportOrigin, ImportPending,
    ImportPhase, SourceMode, TimeRange, UrlDownloadIntent, clip_range,
    import_fields_fingerprint, import_fingerprint, name_limit, published_name, url_download_range,
    url_format_size, url_needs_range, url_sound_size_allowed, MEME_MAX_SECONDS, MEME_MIN_SECONDS,
    SOUND_MAX_SECONDS, SOUND_MIN_SECONDS,
};
use audio_trim::{
    DragEnd, DragMode, Lane, NUDGE_FAST_SECONDS, NUDGE_SECONDS, Peak, PeakEnvelope, PlaySpan,
    Trimmer, View, ZOOM_STEP, decode_bounds, format_time, gain_percent, quantize_gain,
};
use gpui_component::menu::{DropdownMenu, PopupMenuItem};
use std::sync::atomic::{AtomicBool, Ordering};

/// Une adresse de téléchargement doit être HTTP(S) avec un hôte : le clic
/// direct ne lance pas yt-dlp sur un chemin local ou un schéma exotique.
fn is_http_url(url: &str) -> bool {
    reqwest::Url::parse(url).is_ok_and(|parsed| {
        matches!(parsed.scheme(), "http" | "https") && parsed.host_str().is_some()
    })
}

/// Le choix du navigateur reste affiché tant que la connexion n'a rien
/// analysé ou qu'une erreur est à lire. Une fois l'analyse réussie, la liste
/// des qualités le remplace, comme dans l'import vidéo du chat.
fn browser_panel_visible(login_required: bool, analysed: bool, error: bool) -> bool {
    login_required && (!analysed || error)
}

/// Préécoute locale d'une plage du découpeur (jamais un envoi vocal ou Matrix).
pub(super) struct ImportAudition {
    pub span: PlaySpan,
    pub started: Instant,
    /// Armé à Pause, au changement de source et à la fermeture : la boucle de
    /// sortie de `media::play_short_audio` s'arrête en moins de 10 ms.
    pub stop: Arc<AtomicBool>,
    pub seq: u64,
    /// Mème : la vidéo source jouée de la même plage, son compris.
    pub video: Option<Arc<crate::media::Player>>,
    /// Mème hors aperçu : la lecture attend sa vidéo, dont l'horloge (le son)
    /// mène ensuite le curseur.
    pub wants_video: bool,
}


/// Écran vidéo du découpeur de mème (16:9) et largeur de sa fenêtre, qui
/// place nom et catégorie à côté de l'écran.
const MEME_SCREEN_WIDTH: f32 = 384.;
const MEME_DIALOG_WIDTH: f32 = 780.;

impl ImportAudition {
    /// Temps joué depuis le début de la plage. Une vidéo donne sa vraie
    /// position (ouverture et recherche comprises) : le curseur ne court pas
    /// devant l'image, et la plage ne s'arrête pas avant d'avoir été vue.
    pub fn elapsed(&self) -> f64 {
        match &self.video {
            Some(player) => (player.position_ms() as f64 / 1000.0 - self.span.start).max(0.0),
            None if self.wants_video => 0.0,
            None => self.started.elapsed().as_secs_f64(),
        }
    }
}

/// Borne texte du payload : millisecondes, jamais une valeur binaire longue
/// qui ne correspondrait pas au readout.
fn trim_seconds(seconds: f64) -> String {
    format!("{:.3}", (seconds * 1000.0).round() / 1000.0)
}

/// Piste à peindre : fenêtre, pics, sélection et curseur.
/// Clés de tracé des pistes du découpeur (et du harnais).
const TRIM_TRACK: &str = "board-trim-lane";
const TRIM_MINIMAP: &str = "board-trim-overview";
/// Hauteur de la piste principale et de la mini-carte.
const TRIM_TRACK_HEIGHT: f32 = 88.;
const TRIM_MINIMAP_HEIGHT: f32 = 28.;
/// Maintien d'une poignée avant que la loupe s'ouvre.
const TRIM_LOUPE_DELAY_MS: u64 = 380;

/// Peint des pics min/max en barres dans `bounds`.
fn paint_peaks(bounds: Bounds<Pixels>, peaks: &[Peak], color: Hsla, window: &mut Window) {
    let width = f32::from(bounds.size.width);
    let height = f32::from(bounds.size.height);
    if width <= 0.0 || height <= 0.0 || peaks.is_empty() {
        return;
    }
    let middle = height / 2.0;
    let buckets = peaks.len();
    let bar = (width / buckets as f32).max(1.0);
    let mut path = gpui::PathBuilder::fill();
    for (index, peak) in peaks.iter().enumerate() {
        let x = bounds.origin.x + px(index as f32 * width / buckets as f32);
        let top = bounds.origin.y + px(middle - peak.max * middle);
        let bottom = (bounds.origin.y + px(middle - peak.min * middle)).max(top + px(1.0));
        path.move_to(point(x, top));
        path.line_to(point(x + px(bar), top));
        path.line_to(point(x + px(bar), bottom));
        path.line_to(point(x, bottom));
        path.close();
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

/// Graduation de la piste : « m:ss », ou « m:ss.d » sous la seconde.
fn tick_label(seconds: f64, fine: bool) -> String {
    if fine {
        format_time(seconds)
    } else {
        let whole = seconds.round().max(0.0) as u64;
        format!("{}:{:02}", whole / 60, whole % 60)
    }
}

#[derive(Clone, Copy)]
enum TrimTone {
    Primary,
    Danger,
    Neutral,
}

/// WAV PCM 16 bits mono 8 kHz de contrôle (aperçu uniquement) : le découpeur
/// décode une vraie forme d'onde au lieu d'octets factices.
#[cfg(debug_assertions)]
fn preview_wav(seconds: f64) -> Vec<u8> {
    const RATE: u32 = 8_000;
    let frames = (seconds.max(0.5) * f64::from(RATE)) as u32;
    let data = frames * 2;
    let mut bytes = Vec::with_capacity(44 + data as usize);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&RATE.to_le_bytes());
    bytes.extend_from_slice(&(RATE * 2).to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data.to_le_bytes());
    for index in 0..frames {
        let time = index as f32 / RATE as f32;
        let envelope = 0.25 + 0.7 * (std::f32::consts::PI * time / 2.0).sin().abs();
        let sample = (envelope * (std::f32::consts::TAU * 440.0 * time).sin() * 28_000.0) as i16;
        bytes.extend_from_slice(&sample.to_le_bytes());
    }
    bytes
}

impl SionApp {
    /// Bouton neutre de l'import : `control()` fournit le survol `p.high`
    /// lisible sur un libellé `p.text`. Ne jamais lui poser ensuite un fond
    /// accent (le libellé `on_accent` deviendrait illisible au survol) — les
    /// actions pleines passent par `import_filled_button`.
    fn import_button(
        &self,
        id: &'static str,
        label: impl Into<SharedString>,
        action: UiAction,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let label = label.into();
        self.control(id, action, cx)
            .relative()
            .min_h(px(36.))
            .px(px(14.))
            .py(px(8.))
            .rounded(px(10.))
            .text_size(px(13.))
            .font_weight(FontWeight::SEMIBOLD)
            .bg(p.highest)
            .text_color(p.text)
            .child(label)
            .child(self.record_bounds(id))
    }

    /// Bouton neutre inerte : même gabarit qu'`import_button`, sans survol ni
    /// clic. Tauri le peint à 0,5 d'opacité (bouton désactivé).
    fn import_button_disabled(
        &self,
        id: &'static str,
        label: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        self.bare_control(id, UiAction::Noop, cx)
            .relative()
            .min_h(px(36.))
            .px(px(14.))
            .py(px(8.))
            .rounded(px(10.))
            .text_size(px(13.))
            .font_weight(FontWeight::SEMIBOLD)
            .bg(p.highest)
            .text_color(p.text)
            .opacity(0.5)
            .cursor(CursorStyle::Arrow)
            .child(label.into())
            .child(self.record_bounds(id))
    }

    /// Action pleine (accent) de l'import : `filled_control` assombrit sa
    /// propre teinte au survol au lieu de basculer en gris. Désactivée, elle
    /// garde la teinte Tauri mais perd tout survol et tout clic.
    fn import_filled_button(
        &self,
        id: &'static str,
        label: impl Into<SharedString>,
        action: UiAction,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let base = if enabled {
            self.filled_control(id, action, cx)
        } else {
            self.bare_control(id, UiAction::Noop, cx)
                .bg(p.accent)
                .text_color(p.on_accent)
                .opacity(0.5)
                .cursor(CursorStyle::Arrow)
        };
        base.relative()
            .min_h(px(36.))
            .px(px(14.))
            .py(px(8.))
            .rounded(px(10.))
            .text_size(px(13.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(label.into())
            .child(self.record_bounds(id))
    }

    fn import_meme(&self) -> bool {
        self.overlay
            .as_ref()
            .is_some_and(|o| matches!(o.kind, OverlayKind::Form(FormKind::ImportMeme)))
    }

    /// Le découpeur montre une vidéo : mème des boards ou vidéo du chat
    /// importée par lien (même écran, mêmes images, même lecture).
    fn trim_video(&self) -> bool {
        self.import_meme() || self.chat_video_trimming()
    }

    /// Une requête de l'hôte du découpeur est en vol (préparation d'un clip
    /// des boards, découpe d'une vidéo du chat) : les gestes attendent.
    fn trim_busy(&self) -> bool {
        self.overlay.as_ref().is_some_and(|overlay| overlay.request.is_some())
            || self.chat_video.as_ref().is_some_and(|video| video.request.is_some())
    }

    pub(super) fn import_draft(&self) -> ImportDraft {
        self.overlay
            .as_ref()
            .map(|o| ImportDraft::from_value(&o.data["draft"]))
            .unwrap_or_default()
    }

    /// Le brouillon appartient au compte et au salon de boards ouverts : un
    /// changement de compte ou de board invalide l'analyse et les téléchargements.
    pub(super) fn import_scope_valid(&self) -> bool {
        if self.overlay.is_none() {
            return false;
        }
        let draft = self.import_draft();
        let account_ok = draft.account.is_empty() || draft.account == self.user_id();
        // Le board n'est pas toujours connu à l'ouverture (aperçu) : un
        // brouillon sans board reste valide, mais un board mémorisé doit être
        // celui affiché maintenant.
        let board_ok = draft.board.is_empty()
            || self
                .board
                .as_deref()
                .is_none_or(|board| draft.board == board);
        account_ok && board_ok
    }

    fn import_field(&self, key: &str, cx: &App) -> String {
        self.overlay
            .as_ref()
            .and_then(|overlay| overlay.fields.iter().find(|field| field.key == key))
            .map(|field| field.input.value(cx).to_string())
            .unwrap_or_default()
    }

    fn set_import_field(
        &mut self,
        key: &'static str,
        value: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(field) = self
            .overlay
            .as_ref()
            .and_then(|overlay| overlay.fields.iter().find(|field| field.key == key))
        {
            field
                .input.set_value(value, window, cx);
        }
    }

    /// Détection yt-dlp à l'ouverture : elle ne bloque pas le mode fichier et
    /// son résultat n'écrase aucun job en cours.
    pub(super) fn start_import_url_detect(&mut self) {
        if self.overlay.as_ref().is_none_or(|overlay| {
            !matches!(
                overlay.kind,
                OverlayKind::Form(FormKind::ImportSound | FormKind::ImportMeme)
            )
        }) {
            return;
        }
        // Nouvelle session d'ajout : aucune préécoute ni enveloppe de la
        // précédente ne survit à la réouverture de la modale.
        self.stop_import_audition("open");
        self.clear_import_trim();
        let id = self.next_request();
        self.backend.dispatch(Action::BoardUrl {
            id,
            owner: self.user_id().into(),
            step: BoardUrlStep::Detect,
        });
    }

    fn dispatch_board_url(
        &mut self,
        step: BoardUrlStep,
        phase: ImportPhase,
    ) -> Option<u64> {
        let id = self.begin_board_url(phase)?;
        self.backend.dispatch(Action::BoardUrl {
            id,
            owner: self.user_id().into(),
            step,
        });
        Some(id)
    }

    /// Réserve l'identifiant et l'état « occupé » d'une étape URL. Utilisé par
    /// l'aperçu pour l'installation simulée, sans requête réseau.
    fn begin_board_url(&mut self, phase: ImportPhase) -> Option<u64> {
        let overlay = self.overlay.as_ref()?;
        if overlay.request.is_some() || !self.import_scope_valid() {
            return None;
        }
        let id = self.next_request();
        let mut draft = self.import_draft();
        draft.job = Some(id);
        draft.cancel = Some(id);
        draft.phase = phase;
        draft.progress = matches!(phase, ImportPhase::Downloading | ImportPhase::Installing)
            .then_some(0);
        self.store_import_draft(&draft);
        if let Some(overlay) = &mut self.overlay {
            overlay.request = Some(id);
            overlay.error = None;
        }
        Some(id)
    }

    /// Nouvelle sonde : l'adresse devient la source affichée et toute
    /// métadonnée de l'ancienne disparaît, y compris une intention de
    /// téléchargement direct restée en attente.
    fn prepare_url_probe(&mut self, url: &str) {
        let mut draft = self.import_draft();
        draft.url = Some(url.to_owned());
        draft.clear_origin();
        draft.info = None;
        draft.title = None;
        draft.duration = None;
        draft.height = None;
        draft.download_range = None;
        draft.download_intent = None;
        draft.clear_link_recovery();
        self.store_import_draft(&draft);
        if let Some(overlay) = &mut self.overlay {
            overlay.data["import_preview"] = Value::Null;
            overlay.error = None;
        }
        self.clear_import_bounds();
    }

    /// Son ou mème depuis un lien : l'analyse puis le téléchargement partent
    /// seuls dès qu'un lien est collé, ou 700 ms après la dernière frappe (un
    /// mème dans la meilleure qualité sous la limite, comme le clic direct).
    /// Le bouton « Télécharger » reste pour relancer à la main.
    fn schedule_board_auto_download(
        &mut self,
        url: String,
        pasted: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !is_http_url(&url) {
            return;
        }
        let delay = if pasted { 0 } else { 700 };
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(delay))
                .await;
            let _ = this.update_in(cx, |this, _, cx| this.board_auto_download(&url, cx));
        })
        .detach();
    }

    /// Ne part que si rien n'a bougé : même lien affiché, yt-dlp détecté,
    /// aucune analyse, aucun job, aucune erreur ni refus à lire d'abord.
    fn board_auto_download(&mut self, url: &str, cx: &mut Context<Self>) {
        // Parcours d'essai historiques : ils cliquent « Télécharger » eux-mêmes.
        #[cfg(debug_assertions)]
        if std::env::var_os("SION_GPUI_TEST_BOARD_MANUAL").is_some() {
            return;
        }
        let draft = self.import_draft();
        if draft.mode != SourceMode::Url
            || draft.installed != Some(true)
            || draft.info.is_some()
            || draft.login_required
            || self
                .overlay
                .as_ref()
                .is_none_or(|overlay| overlay.request.is_some() || overlay.error.is_some())
            || self.import_field("url", cx).trim() != url
        {
            return;
        }
        self.import_url_download(cx);
    }

    /// Clic sur un navigateur quand le site demande une connexion : relance
    /// aussitôt avec lui (profil saisi, seul profil ou aucun de lisible), ou
    /// affiche la liste de ses profils. Pour l'URL affichée seulement (même
    /// règle que l'import vidéo du chat).
    pub(super) fn import_url_browser(
        &mut self,
        browser: crate::ytdlp::Browser,
        cx: &mut Context<Self>,
    ) {
        if !self.import_scope_valid()
            || self.overlay.as_ref().is_none_or(|overlay| overlay.request.is_some())
        {
            return;
        }
        let url = self.import_field("url", cx).trim().to_owned();
        let Ok((site, _)) = crate::video_browser::site_video_url(&url) else {
            self.import_browser_error("gpui.invalidVideoUrl");
            return cx.notify();
        };
        let typed = self.import_field("browser_profile", cx);
        match self.browser_pick(site, browser, &typed) {
            Ok(BrowserPick::Launch(access)) => self.import_url_browser_launch(access, cx),
            Ok(BrowserPick::List) => {
                let mut draft = self.import_draft();
                draft.browser = Some(browser.id().to_owned());
                draft.browser_verified = false;
                self.store_import_draft(&draft);
                if let Some(overlay) = &mut self.overlay {
                    overlay.error = None;
                }
            }
            Err(key) => self.import_browser_error(key),
        }
        cx.notify();
    }

    fn import_browser_error(&mut self, key: &str) {
        if let Some(overlay) = &mut self.overlay {
            overlay.error = Some(t(key).to_owned());
        }
    }

    /// Clic sur un profil de la liste.
    pub(super) fn import_url_browser_profile(
        &mut self,
        browser: crate::ytdlp::Browser,
        dir: &std::path::Path,
        cx: &mut Context<Self>,
    ) {
        if self.overlay.as_ref().is_none_or(|overlay| overlay.request.is_some()) {
            return;
        }
        let url = self.import_field("url", cx).trim().to_owned();
        let Ok((site, _)) = crate::video_browser::site_video_url(&url) else {
            self.import_browser_error("gpui.invalidVideoUrl");
            return cx.notify();
        };
        match self.browser_profile_access(site, browser, dir) {
            Some(access) => self.import_url_browser_launch(access, cx),
            None => self.import_browser_error("gpui.videoSites.profileGone"),
        }
        cx.notify();
    }

    pub(super) fn import_url_browser_always(&mut self, cx: &mut Context<Self>) {
        let mut draft = self.import_draft();
        draft.browser_always = !draft.browser_always;
        self.store_import_draft(&draft);
        // Cochée après une analyse réussie : le choix vaut tout de suite.
        if draft.browser_verified {
            if let Some(access) = self.import_consented_access(&draft, cx) {
                self.remember_video_site(&access, draft.browser_always);
            }
        }
        cx.notify();
    }

    /// « Changer » : l'analyse obtenue avec ce profil est oubliée et le choix
    /// du navigateur revient, sans rien relancer.
    pub(super) fn import_url_browser_change(&mut self, cx: &mut Context<Self>) {
        if self.overlay.as_ref().is_none_or(|overlay| overlay.request.is_some()) {
            return;
        }
        let mut draft = self.import_draft();
        draft.login_required = true;
        draft.browser_verified = false;
        draft.browser_auto = false;
        draft.info = None;
        draft.title = None;
        draft.duration = None;
        draft.height = None;
        draft.download_intent = None;
        self.store_import_draft(&draft);
        if let Some(overlay) = &mut self.overlay {
            overlay.error = None;
        }
        cx.notify();
    }

    /// Relance consentie avec cette source, pour l'URL affichée et son site.
    fn import_url_browser_launch(
        &mut self,
        access: crate::ytdlp::BrowserAccess,
        cx: &mut Context<Self>,
    ) {
        if !self.import_scope_valid()
            || self.overlay.as_ref().is_none_or(|overlay| overlay.request.is_some())
        {
            return;
        }
        let url = self.import_field("url", cx).trim().to_owned();
        let Ok(address) = crate::video_browser::authorized_url(&url, &access) else {
            self.import_browser_error("gpui.invalidVideoUrl");
            return;
        };
        let mut draft = self.import_draft();
        draft.info = None;
        draft.title = None;
        draft.duration = None;
        draft.height = None;
        draft.download_intent = None;
        draft.browser = Some(access.browser().id().to_owned());
        draft.browser_url = Some(address.clone());
        draft.browser_profile = access
            .profile()
            .map(|profile| crate::config::Private(profile.to_owned()));
        draft.browser_verified = false;
        draft.browser_auto = false;
        self.store_import_draft(&draft);
        if let Some(id) = self.dispatch_board_url(
            BoardUrlStep::ProbeBrowser {
                url: address,
                browser: access,
            },
            ImportPhase::Analyzing,
        ) {
            let mut draft = self.import_draft();
            draft.browser_probe = Some(id);
            self.store_import_draft(&draft);
        }
    }

    pub(super) fn import_url_browser_advanced(&mut self) {
        let mut draft = self.import_draft();
        draft.browser_advanced = !draft.browser_advanced;
        self.store_import_draft(&draft);
    }

    /// Met yt-dlp à jour dans le profil puis relance la sonde du lien.
    pub(super) fn import_url_update_ytdlp(&mut self, cx: &mut Context<Self>) {
        let url = self.import_field("url", cx).trim().to_owned();
        if url.is_empty() {
            return;
        }
        if self
            .dispatch_board_url(BoardUrlStep::Install, ImportPhase::Installing)
            .is_some()
        {
            let mut draft = self.import_draft();
            draft.ytdlp_update = None;
            draft.retry_after_install = Some(url);
            self.store_import_draft(&draft);
        }
        cx.notify();
    }

    /// Accès navigateur consenti et vérifié pour l'URL affichée, sinon `None`.
    fn import_browser_access(&self, cx: &App) -> Option<crate::ytdlp::BrowserAccess> {
        let draft = self.import_draft();
        if !draft.browser_verified {
            return None;
        }
        self.import_consented_access(&draft, cx)
    }

    /// Source consentie pour l'URL affichée (vérifiée ou non) : exactement le
    /// navigateur et le profil de la sonde, jamais le champ retapé depuis.
    fn import_consented_access(
        &self,
        draft: &ImportDraft,
        cx: &App,
    ) -> Option<crate::ytdlp::BrowserAccess> {
        let (site, address) =
            crate::video_browser::site_video_url(self.import_field("url", cx).trim()).ok()?;
        if draft.browser_url.as_deref() != Some(address.as_str()) {
            return None;
        }
        let browser = crate::ytdlp::Browser::from_id(draft.browser.as_deref()?)?;
        crate::ytdlp::BrowserAccess::new(
            site,
            browser,
            draft.browser_profile.as_ref().map(|profile| profile.0.as_str()),
        )
        .ok()
    }

    pub(super) fn import_url_install(&mut self, cx: &mut Context<Self>) {
        self.dispatch_board_url(BoardUrlStep::Install, ImportPhase::Installing);
        cx.notify();
    }

    /// Réserve l'identifiant de la sonde et écrit l'intention **avant**
    /// l'envoi : la réponse ne peut pas la précéder, et elle porte l'adresse
    /// exacte demandée par le clic.
    fn dispatch_url_download_probe(&mut self, url: String) -> Option<u64> {
        let id = self.begin_board_url(ImportPhase::Analyzing)?;
        let mut draft = self.import_draft();
        draft.download_intent = Some(UrlDownloadIntent {
            job: id,
            url: url.clone(),
        });
        self.store_import_draft(&draft);
        self.backend.dispatch(Action::BoardUrl {
            id,
            owner: self.user_id().into(),
            step: BoardUrlStep::Probe { url },
        });
        Some(id)
    }

    /// Profil « Toujours » retenu pour ce site : la sonde part d'office avec
    /// lui, sans essai anonyme, et le téléchargement suit comme après une
    /// sonde anonyme (même intention, même adresse affichée).
    fn dispatch_always_probe(
        &mut self,
        url: String,
        address: String,
        access: crate::ytdlp::BrowserAccess,
    ) -> Option<u64> {
        let id = self.begin_board_url(ImportPhase::Analyzing)?;
        let mut draft = self.import_draft();
        draft.download_intent = Some(UrlDownloadIntent { job: id, url });
        draft.browser = Some(access.browser().id().to_owned());
        draft.browser_url = Some(address.clone());
        draft.browser_profile = access
            .profile()
            .map(|profile| crate::config::Private(profile.to_owned()));
        draft.browser_verified = false;
        draft.browser_probe = Some(id);
        draft.browser_always = true;
        draft.browser_auto = true;
        self.store_import_draft(&draft);
        self.backend.dispatch(Action::BoardUrl {
            id,
            owner: self.user_id().into(),
            step: BoardUrlStep::ProbeBrowser {
                url: address,
                browser: access,
            },
        });
        Some(id)
    }

    /// Téléchargement en **un clic** : sans analyse, le clic lance la sonde et
    /// sa réponse enchaîne le téléchargement par défaut `Info::preferred`
    /// (mêmes gardes 40 Mo/plage que la voie analysée) ; avec une analyse déjà
    /// présente, il télécharge la sélection courante.
    pub(super) fn import_url_download(&mut self, cx: &mut Context<Self>) {
        if !self.import_scope_valid()
            || self.overlay.as_ref().is_none_or(|overlay| overlay.request.is_some())
        {
            return;
        }
        let url = self.import_field("url", cx).trim().to_owned();
        if url.is_empty() {
            return;
        }
        let Some(info) = self.import_draft().info else {
            if !is_http_url(&url) {
                if let Some(overlay) = &mut self.overlay {
                    overlay.error =
                        Some(t("gpui.ui.an_http_or_https_address_is_required").to_owned());
                }
                cx.notify();
                return;
            }
            if self.import_draft().installed != Some(true) {
                return;
            }
            self.prepare_url_probe(&url);
            match self.always_access(&url) {
                Some((address, access)) => {
                    self.dispatch_always_probe(url, address, access);
                }
                None => {
                    self.dispatch_url_download_probe(url);
                }
            }
            cx.notify();
            return;
        };
        self.start_url_download(&info, true, cx);
        cx.notify();
    }

    /// Vérifie les gardes puis lance le téléchargement de la sélection
    /// courante. Seul chemin de départ, partagé par le clic direct (`surface`
    /// vrai : un refus écrit son message) et par la reprise automatique après
    /// sonde (`surface` faux : la carte montre déjà la plage obligatoire ou la
    /// garde 40 Mo). Un refus ne laisse aucune intention derrière lui.
    fn start_url_download(
        &mut self,
        info: &crate::chat_video::Info,
        surface: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.import_scope_valid()
            || self.overlay.as_ref().is_none_or(|overlay| overlay.request.is_some())
        {
            return false;
        }
        let refuse = |this: &mut Self, message: Option<String>, cx: &mut Context<Self>| {
            if surface {
                if let Some(overlay) = &mut this.overlay {
                    overlay.error = message;
                }
                cx.notify();
            }
        };
        if !self.import_meme() && info.audio_size > 0 && !url_sound_size_allowed(info.audio_size) {
            refuse(self, Some(t("gpui.urlSoundTooLarge").to_owned()), cx);
            return false;
        }
        let start = self.import_field("download_start", cx);
        let end = self.import_field("download_end", cx);
        let range = match url_download_range(
            info.duration,
            &start,
            &end,
            url_needs_range(info.duration),
        ) {
            Ok(range) => range,
            Err(error) => {
                refuse(self, Some(error.to_string()), cx);
                return false;
            }
        };
        let meme = self.import_meme();
        let mut draft = self.import_draft();
        draft.download_range = range;
        self.store_import_draft(&draft);
        let browser = self.import_browser_access(cx);
        let url = match (&browser, &draft.browser_url) {
            (Some(_), Some(address)) => address.clone(),
            _ => self.import_field("url", cx).trim().to_owned(),
        };
        let step = if meme {
            let Some(height) = draft.height else {
                return false;
            };
            BoardUrlStep::DownloadVideo {
                url,
                height,
                range,
                title: info.title.clone(),
                duration: info.duration,
                browser,
            }
        } else {
            BoardUrlStep::DownloadAudio {
                url,
                title: info.title.clone(),
                range,
                browser,
            }
        };
        self.dispatch_board_url(step, ImportPhase::Downloading).is_some()
    }

    /// Retour au mode fichier : annule le job lien, oublie l'analyse et les
    /// deux bornes de téléchargement ; rien de périmé ne reste pour Préparer.
    pub(super) fn import_url_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.overlay.as_ref().and_then(|overlay| overlay.request) {
            self.backend.dispatch(Action::CancelOperation(id));
        }
        self.stop_import_audition("mode");
        self.clear_import_trim();
        let mut draft = self.import_draft();
        draft.clear_prepared();
        draft.mode = SourceMode::File;
        draft.clear_origin();
        draft.url = None;
        draft.title = None;
        draft.duration = None;
        draft.info = None;
        draft.height = None;
        draft.download_range = None;
        draft.clear_link_recovery();
        self.store_import_draft(&draft);
        if let Some(overlay) = &mut self.overlay {
            overlay.request = None;
            overlay.error = None;
            overlay.data["import_preview"] = Value::Null;
        }
        for key in ["url", "download_start", "download_end"] {
            self.set_import_field(key, "", window, cx);
        }
        self.clear_import_bounds();
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// Une URL modifiée annule la sonde/téléchargement et efface titre, durée,
    /// formats et plage : aucune métadonnée de l'ancienne adresse ne survit.
    /// La frappe simple ne repeint pas tout le brouillon (sinon les caractères
    /// se perdent sous le rendu), elle met seulement l'adresse à jour.
    pub(super) fn import_url_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut draft = self.import_draft();
        if draft.mode != SourceMode::Url {
            return;
        }
        let url = self.import_field("url", cx).trim().to_owned();
        // Un lien arrivé d'un bloc (collage) part sans attendre la frappe.
        let previous = draft.url.as_deref().map_or(0, |url| url.chars().count());
        let pasted = url.chars().count() >= previous + 8;
        self.schedule_board_auto_download(url.clone(), pasted, window, cx);
        draft.url = (!url.is_empty()).then_some(url);
        let stale = draft.info.is_some()
            || draft.title.is_some()
            || draft.duration.is_some()
            || draft.login_required
            || draft.ytdlp_update.is_some()
            || draft.browser.is_some()
            || self.overlay.as_ref().is_some_and(|overlay| {
                overlay.request.is_some() || overlay.error.is_some()
            });
        if !stale {
            self.store_import_draft(&draft);
            cx.notify();
            return;
        }
        if let Some(id) = self.overlay.as_ref().and_then(|overlay| overlay.request) {
            self.backend.dispatch(Action::CancelOperation(id));
        }
        self.stop_import_audition("url");
        self.clear_import_trim();
        draft.clear_prepared();
        draft.clear_origin();
        draft.info = None;
        draft.title = None;
        draft.duration = None;
        draft.height = None;
        draft.download_range = None;
        draft.clear_link_recovery();
        self.store_import_draft(&draft);
        if let Some(overlay) = &mut self.overlay {
            overlay.request = None;
            overlay.error = None;
            overlay.data["import_preview"] = Value::Null;
        }
        for key in ["download_start", "download_end"] {
            if !self.import_field(key, cx).is_empty() {
                self.set_import_field(key, "", window, cx);
            }
        }
        self.clear_import_bounds();
        cx.notify();
    }

    pub(super) fn board_url_progress(&mut self, id: u64, phase: &'static str, percent: u64) {
        if self.overlay.as_ref().and_then(|overlay| overlay.request) != Some(id) {
            return;
        }
        let mut draft = self.import_draft();
        if draft.job != Some(id) {
            return;
        }
        draft.phase = match phase {
            "install" => ImportPhase::Installing,
            "download" => ImportPhase::Downloading,
            "cut" => ImportPhase::Cutting,
            "convert" | "prepare" => ImportPhase::Preparing,
            _ => draft.phase,
        };
        draft.progress = Some(percent.min(100) as u8);
        self.store_import_draft(&draft);
    }

    pub(super) fn board_url_result(
        &mut self,
        id: u64,
        result: Result<BoardUrlOutcome, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let import_open = self.overlay.as_ref().is_some_and(|overlay| {
            matches!(
                overlay.kind,
                OverlayKind::Form(FormKind::ImportSound | FormKind::ImportMeme)
            )
        });
        if !import_open || !self.import_scope_valid() {
            // `BoardSource` non adoptée : son Drop supprime la source stagée.
            return;
        }
        let mut draft = self.import_draft();
        let current = self.overlay.as_ref().and_then(|overlay| overlay.request) == Some(id);
        match result {
            Err(message) => {
                if draft.freshness_job == Some(id) {
                    return;
                }
                if current || draft.job == Some(id) {
                    let probing = draft.phase == ImportPhase::Analyzing;
                    let browser_probe = draft.browser_probe == Some(id);
                    let refused_site = draft
                        .url
                        .as_deref()
                        .filter(|_| probing && !browser_probe)
                        .and_then(|url| crate::video_browser::site_login_required(url, &message));
                    let refusal = refused_site.is_some();
                    // Une relance navigateur rend déjà un message localisé et
                    // sans détail ; le refus anonyme ouvre le choix du
                    // navigateur, présélectionné sur le profil retenu pour ce
                    // site ; le reste perd le jargon de yt-dlp.
                    let shown = if browser_probe || draft.phase == ImportPhase::Installing {
                        if browser_probe && draft.browser_auto {
                            // Le profil « Toujours » a échoué : le choix
                            // s'affiche, avec la raison.
                            draft.login_required = true;
                            draft.browser_auto = false;
                        }
                        Some(message.clone())
                    } else if let Some(site) = refused_site {
                        draft.login_required = true;
                        draft.login_hidden = crate::video_browser::maybe_hidden(site, &message);
                        draft.browser = self.remembered_browser(site).map(|browser| browser.id().to_owned());
                        draft.browser_always = self.remembered_always(site);
                        None
                    } else {
                        Some(crate::ytdlp::readable_error(&message))
                    };
                    if let Some(overlay) = &mut self.overlay {
                        overlay.request = None;
                        overlay.error = shown;
                    }
                    if probing && !refusal && !browser_probe {
                        let freshness = self.next_request();
                        draft.freshness_job = Some(freshness);
                        self.backend.dispatch(Action::BoardUrl {
                            id: freshness,
                            owner: self.user_id().into(),
                            step: BoardUrlStep::Freshness,
                        });
                    }
                    draft.retry_after_install = None;
                    draft.phase = ImportPhase::Idle;
                    draft.progress = None;
                    draft.job = None;
                    draft.cancel = None;
                    // Une sonde en échec ne prolonge aucun téléchargement : le
                    // clic suivant repart d'une adresse propre.
                    draft.download_intent = None;
                    self.store_import_draft(&draft);
                    cx.notify();
                }
            }
            Ok(BoardUrlOutcome::Freshness(update)) => {
                if draft.freshness_job == Some(id) {
                    draft.freshness_job = None;
                    draft.ytdlp_update = update.map(|update| (update.installed, update.latest));
                    self.store_import_draft(&draft);
                    cx.notify();
                }
            }
            Ok(BoardUrlOutcome::Ready { installed }) => {
                draft.installed = Some(installed);
                let retry = if current {
                    if let Some(overlay) = &mut self.overlay {
                        overlay.request = None;
                    }
                    draft.phase = ImportPhase::Idle;
                    draft.progress = None;
                    draft.job = None;
                    draft.cancel = None;
                    draft.retry_after_install.take().filter(|_| installed)
                } else {
                    None
                };
                self.store_import_draft(&draft);
                self.clear_import_bounds();
                // yt-dlp à jour : le téléchargement qui avait échoué repart de
                // lui-même. Sinon, un lien saisi pendant la détection part
                // maintenant qu'elle a répondu.
                if retry.is_some() {
                    self.import_url_download(cx);
                } else if let (true, Some(url)) = (installed, draft.url.clone()) {
                    self.board_auto_download(&url, cx);
                }
                cx.notify();
            }
            Ok(BoardUrlOutcome::Info(info)) => {
                if !current || draft.job != Some(id) {
                    return;
                }
                if let Some(overlay) = &mut self.overlay {
                    overlay.request = None;
                    overlay.error = None;
                }
                let mut remember = None;
                if draft.browser_probe == Some(id) {
                    draft.browser_verified = true;
                    remember = self
                        .import_consented_access(&draft, cx)
                        .map(|access| (access, draft.browser_always));
                }
                if let Some((access, always)) = remember {
                    self.remember_video_site(&access, always);
                }
                draft.info = Some(info.clone());
                draft.title = Some(info.title.clone());
                draft.duration = Some(info.duration);
                draft.installed = Some(true);
                draft.height = if self.import_meme() {
                    Some(info.preferred(u64::MAX).unwrap_or(0))
                } else {
                    None
                };
                // Un clic « Télécharger » en attente de cette sonde enchaîne
                // maintenant ; une analyse manuelle n'a rien écrit, donc rien
                // ne part. L'intention est consommée même si les gardes
                // refusent : elle ne resservira jamais.
                let current_url = draft.url.clone();
                let automatic = draft
                    .take_download_intent(id, current_url.as_deref())
                    .is_some();
                draft.phase = ImportPhase::Idle;
                draft.progress = None;
                draft.job = None;
                draft.cancel = None;
                self.store_import_draft(&draft);
                self.clear_import_bounds();
                if automatic {
                    // 40 Mo ou plage obligatoire : refus silencieux, la carte
                    // affiche déjà l'info, les champs et la raison.
                    self.start_url_download(&info, false, cx);
                }
                cx.notify();
            }
            Ok(BoardUrlOutcome::Source(source)) => {
                if !current || draft.job != Some(id) {
                    return;
                }
                if let Some(overlay) = &mut self.overlay {
                    overlay.request = None;
                    overlay.error = None;
                }
                let source = source.adopt();
                let metadata = json!({
                    "source_staged": source.staged,
                    "source_name": source.name,
                    "source_size": source.size,
                    "source_mime": source.mime,
                    "duration": source.duration,
                    // Origine d'affichage, pas une seconde source : le mode
                    // technique reste `File` (source stagée, URL vide).
                    "origin": "link",
                    "origin_url": source.url,
                    "origin_title": source.title,
                });
                self.apply_import_metadata(&metadata, window, cx);
                // La source stagée est déjà la fenêtre téléchargée : la plage
                // grossière ne doit pas être revalidée contre elle.
                let mut draft = self.import_draft();
                draft.download_range = None;
                draft.info = None;
                draft.height = None;
                draft.phase = ImportPhase::Idle;
                draft.progress = None;
                draft.job = None;
                draft.cancel = None;
                self.store_import_draft(&draft);
                for key in ["download_start", "download_end"] {
                    self.set_import_field(key, "", window, cx);
                }
                self.clear_import_bounds();
                self.focus.focus(window, cx);
                cx.notify();
            }
        }
    }

    /// Les sondes de l'ajout ne sont pas volatiles pendant que la modale est
    /// ouverte (le harnais lit leurs rectangles entre deux frames) ; elles
    /// sont purgées à l'ouverture, au changement de mode et à la fermeture,
    /// sinon un contrôle démonté garderait son ancien rectangle.
    pub(super) fn clear_import_bounds(&self) {
        self.module_bounds.borrow_mut().retain(|key, _| {
            !key.starts_with("board-import-")
                && !key.starts_with("board-url-")
                && !key.starts_with("board-browser-")
                && !key.starts_with("board-trim-")
                && key != "board-sound-trimmer"
                && !key.starts_with("import-mode-")
                && !key.starts_with("pick-import-")
                && !key.starts_with("inspect-import-")
                && key != "prepare-import"
                && key != "publish-import"
                && key != "listen-import"
                && key != "change-import-range"
                && key != "cancel-board-import"
        });
    }

    pub(super) fn store_import_draft(&mut self, draft: &ImportDraft) {
        if let Some(overlay) = &mut self.overlay {
            overlay.data["draft"] = draft.value();
        }
        #[cfg(debug_assertions)]
        if self.preview_mode {
            let _ = std::fs::write(
                self.backend.directory.join("preview-import-draft.json"),
                draft.value().to_string(),
            );
        }
    }

    /// Fichiers temporaires de l'ajout courant : source stagée, clip préparé,
    /// vignette. L'original choisi par l'utilisateur n'y figure jamais. Le
    /// brouillon peut vivre dans `previous_overlay` pendant l'écoute d'un
    /// mème (`listen_import`), donc les deux surfaces sont lues.
    pub(super) fn import_temp_paths(&self) -> Vec<String> {
        let mut paths = Vec::new();
        for overlay in self.overlay.iter().chain(self.previous_overlay.iter()) {
            let draft = ImportDraft::from_value(&overlay.data["draft"]);
            paths.extend(
                [draft.source_staged, draft.prepared_key]
                    .into_iter()
                    .flatten(),
            );
            if let Some(thumbnail) = overlay.data["import_preview"]["thumbnail"].as_str() {
                paths.push(thumbnail.to_owned());
            }
        }
        paths.sort();
        paths.dedup();
        paths
    }


    fn clip_end(&self, duration: f64) -> String {
        let (_, maximum) = crate::imports::clip_limits(self.import_meme());
        duration.max(0.).min(maximum).to_string()
    }

    fn set_import_bounds(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        start: &str,
        end: &str,
    ) {
        for (key, value) in [("start", start.to_owned()), ("end", end.to_owned())] {
            if let Some(field) = self
                .overlay
                .as_ref()
                .and_then(|o| o.fields.iter().find(|f| f.key == key))
            {
                field
                    .input.set_value(value, window, cx);
            }
        }
    }

    pub(super) fn set_import_mode(
        &mut self,
        mode: SourceMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(overlay) = &self.overlay else { return };
        if overlay.request.is_some() {
            return;
        }
        let mut draft = ImportDraft::from_value(&overlay.data["draft"]);
        if draft.mode == mode {
            return;
        }
        self.stop_import_audition("mode");
        self.clear_import_trim();
        let old_staged = draft.source_staged.clone();
        let old_prepared = draft.prepared_key.clone();
        draft.set_mode(mode);
        self.store_import_draft(&draft);
        self.clear_import_bounds();
        if let Some(overlay) = &mut self.overlay {
            overlay.data["import_preview"] = Value::Null;
            overlay.error = None;
        }
        for path in old_staged.into_iter().chain(old_prepared) {
            self.backend.dispatch(Action::DiscardImport(path.into()));
        }
        if let Some(field) = self
            .overlay
            .as_ref()
            .and_then(|o| o.fields.iter().find(|f| f.key == "url"))
        {
            // Le mode lien s'ouvre prêt à coller l'adresse ; revenir au
            // fichier vide le champ.
            match mode {
                SourceMode::Url => field.input.focus(window, cx),
                SourceMode::File => field.input.set_value("", window, cx),
            }
        }
        cx.notify();
    }

    pub(super) fn apply_import_metadata(
        &mut self,
        metadata: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let meme = self.import_meme();
        // Une source qui change arrête la préécoute et jette l'enveloppe de
        // l'ancienne : aucune lecture ni forme d'onde périmée ne reste.
        self.stop_import_audition("source");
        self.clear_import_trim();
        let mut draft = self.import_draft();
        let old_staged = draft.source_staged.clone();
        let old_prepared = draft.prepared_key.clone();
        let old_thumbnail = self
            .overlay
            .as_ref()
            .and_then(|o| o.data["import_preview"]["thumbnail"].as_str())
            .map(str::to_owned);
        let url_source = metadata.get("url").is_some();
        if url_source {
            draft.mode = SourceMode::Url;
            draft.url = metadata["url"].as_str().map(str::to_owned);
            draft.title = metadata["title"].as_str().map(str::to_owned);
            draft.duration = metadata["duration"].as_f64();
            draft.source_staged = None;
            draft.source_name = None;
            draft.source_size = 0;
            draft.source_mime.clear();
            draft.origin = ImportOrigin::Link;
            draft.origin_url = draft.url.clone();
            draft.origin_title = draft.title.clone();
        } else {
            draft.mode = SourceMode::File;
            draft.source_staged = metadata["source_staged"].as_str().map(str::to_owned);
            draft.source_name = metadata["source_name"].as_str().map(str::to_owned);
            draft.source_size = metadata["source_size"].as_u64().unwrap_or_default();
            draft.source_mime = metadata["source_mime"].as_str().unwrap_or_default().to_owned();
            draft.duration = metadata["duration"].as_f64();
            draft.url = None;
            draft.title = None;
            // Une source téléchargée garde son origine lien (titre + adresse
            // pour l'affichage) sans devenir une seconde source : le payload
            // ne porte que la copie stagée.
            draft.origin = match metadata["origin"].as_str() {
                Some("link") => ImportOrigin::Link,
                _ => ImportOrigin::File,
            };
            draft.origin_url = metadata["origin_url"].as_str().map(str::to_owned);
            draft.origin_title = metadata["origin_title"].as_str().map(str::to_owned);
        }
        draft.clear_prepared();
        self.store_import_draft(&draft);
        let keep_staged = draft.source_staged.clone();
        let discard_staged = old_staged.filter(|old| Some(old) != keep_staged.as_ref());
        for path in discard_staged
            .into_iter()
            .chain(old_prepared)
            .chain(old_thumbnail)
        {
            self.backend.dispatch(Action::DiscardImport(path.into()));
        }
        if let Some(overlay) = &mut self.overlay {
            overlay.data["import"] = metadata.clone();
            overlay.data["import_preview"] = Value::Null;
            overlay.error = None;
        }
        // Nom : un fichier local le préremplit (vide seulement, tronqué à la
        // limite de la board : 60 son / 40 mème). Le titre d'une vidéo en
        // ligne, souvent long et criard, n'est jamais repris : le champ reste
        // vide et prend le focus, le nom est à choisir.
        let field = self
            .overlay
            .as_ref()
            .and_then(|o| o.fields.iter().find(|f| f.key == "name"))
            .map(|field| field.input.line_state().clone());
        // Le nom n'est jamais déduit du fichier ni du titre du lien : il est
        // obligatoire et laissé vide pour que l'utilisateur le choisisse.
        if let Some(field) = field {
            if field.read(cx).value().trim().is_empty() {
                field.update(cx, |input, cx| input.focus(window, cx));
            }
        }
        // Son comme mème : le découpeur visuel. Sans durée connue, il n'y en
        // a pas et les bornes texte du mème restent le recours.
        self.open_import_trimmer(window, cx);
        if meme && self.import_trim.is_none() {
            if let Some(duration) = draft.duration {
                let end = self.clip_end(duration);
                self.set_import_bounds(window, cx, "0", &end);
            }
        }
        cx.notify();
    }

    /// Crée le découpeur de la source stagée courante, synchronise les bornes
    /// texte (miroir du payload) et lance le calcul de l'enveloppe hors thread
    /// UI. Un fichier sans durée ou sans copie stagée n'a pas de découpeur.
    fn open_import_trimmer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let draft = self.import_draft();
        let (Some(path), Some(duration)) = (draft.source_staged.clone(), draft.duration) else {
            return;
        };
        if !duration.is_finite() || duration <= 0.0 {
            return;
        }
        let meme = self.import_meme();
        self.import_trim = Some(if meme {
            Trimmer::new(duration, MEME_MIN_SECONDS, MEME_MAX_SECONDS)
        } else {
            Trimmer::new(duration, SOUND_MIN_SECONDS, SOUND_MAX_SECONDS)
        });
        self.ensure_trim_inputs(window, cx);
        self.sync_import_trim_fields(window, cx);
        self.start_import_trim_peaks(PathBuf::from(&path), duration, window, cx);
        if meme {
            self.start_import_trim_frames(PathBuf::from(path), duration, window, cx);
            self.refresh_meme_still(window, cx);
        }
    }

    /// Image suivante de la vidéo du mème, peinte à son rythme (événement
    /// du lecteur) en réutilisant la même texture, comme le lecteur du chat.
    pub(super) fn import_video_tick(&mut self, id: u64, window: &mut Window) {
        let Some(player) = self
            .import_audition
            .as_ref()
            .and_then(|audition| audition.video.as_ref())
            .filter(|player| player.id == id)
        else {
            return;
        };
        let Some(mut next) = player.take_frame() else {
            return;
        };
        if let Some(old) = &self.import_video_image {
            if !Arc::get_mut(&mut next).is_some_and(|next| window.reuse_image(old, next)) {
                let _ = window.drop_image(old.clone());
            }
        }
        self.import_video_image = Some(next);
    }

    /// Mème au repos : l'image au curseur, sinon au début de la sélection,
    /// extraite 150 ms après le dernier geste (un glisser n'en demande
    /// qu'une). Rien pendant une lecture, qui peint ses propres images.
    pub(super) fn refresh_meme_still(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.trim_video() || self.import_audition.is_some() {
            return;
        }
        let (Some(trim), Some(source)) = (&self.import_trim, self.import_trim_source.clone())
        else {
            return;
        };
        let at = trim.cursor();
        let at_ms = (at.max(0.0) * 1000.0) as u64;
        self.import_still_seq += 1;
        let seq = self.import_still_seq;
        let view = cx.entity().downgrade();
        let runtime = self.backend.runtime.clone();
        cx.spawn_in(window, async move |_, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(150))
                .await;
            let wanted = view
                .update(cx, |this, _| this.import_still_seq == seq)
                .unwrap_or(false);
            if !wanted {
                return;
            }
            let (sender, receiver) = async_channel::bounded(1);
            let path = PathBuf::from(&source);
            runtime.spawn_blocking(move || {
                let stop = AtomicBool::new(false);
                let _ = sender.send_blocking(crate::media::preview_frame(&path, at_ms, &stop));
            });
            let Ok(Ok(image)) = receiver.recv().await else {
                return;
            };
            let _ = view.update_in(cx, |this, window, cx| {
                if this.import_still_seq != seq
                    || this.import_audition.is_some()
                    || this.import_trim_source.as_deref() != Some(source.as_str())
                {
                    let _ = window.drop_image(image);
                    return;
                }
                if let Some(old) = this.import_video_image.replace(image) {
                    let _ = window.drop_image(old);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Huit images réparties sur la vidéo, décodées hors du fil de l'interface
    /// avec le même arrêt que l'enveloppe : changer de source les abandonne.
    pub(super) fn start_import_trim_frames(
        &mut self,
        path: PathBuf,
        duration: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        const FRAMES: usize = 8;
        let Some(stop) = self.import_trim_stop.clone() else {
            return;
        };
        let key = path.to_string_lossy().into_owned();
        if let Some((_, old)) = self.import_trim_frames.take() {
            for image in old {
                let _ = window.drop_image(image);
            }
        }
        let (sender, receiver) = async_channel::bounded(1);
        let decoder_stop = stop.clone();
        self.backend.runtime.spawn_blocking(move || {
            let frames: Vec<_> = (0..FRAMES)
                .map_while(|index| {
                    let at = duration * (index as f64 + 0.5) / FRAMES as f64;
                    crate::media::preview_frame(&path, (at * 1000.0) as u64, &decoder_stop).ok()
                })
                .collect();
            let _ = sender.send_blocking(frames);
        });
        let view = cx.entity().downgrade();
        cx.spawn_in(window, async move |_, cx| {
            let Ok(frames) = receiver.recv().await else {
                return;
            };
            let _ = view.update_in(cx, |this, window, cx| {
                if stop.load(Ordering::Acquire)
                    || this.import_trim_source.as_deref() != Some(key.as_str())
                    || frames.is_empty()
                {
                    for image in frames {
                        let _ = window.drop_image(image);
                    }
                    return;
                }
                this.import_trim_frames = Some((key, frames));
                cx.notify();
            });
        })
        .detach();
    }

    /// Jette un résultat de préparation refusé (jamais adopté, jamais publié).
    fn discard_import_preview(&self, data: &Value) {
        for path in [
            data["import_preview"]["file"].as_str(),
            data["import_preview"]["thumbnail"].as_str(),
        ]
        .into_iter()
        .flatten()
        {
            self.backend.dispatch(Action::DiscardImport(path.into()));
        }
    }

    pub(super) fn apply_import_preview(
        &mut self,
        job: u64,
        data: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let meme = self.import_meme();
        // Le résultat doit être celui de la préparation demandée…
        if self.import_draft().job != Some(job) {
            self.discard_import_preview(data);
            return;
        }
        // …et décrire exactement la source et la plage visibles. Un écho
        // d'une autre sélection (glisser pendant l'encodage) est jeté.
        let Some(echoed) = import_fields_fingerprint(meme, &data["import_fields"]) else {
            self.discard_import_preview(data);
            return;
        };
        if self.current_import_fingerprint(cx).as_deref() != Some(echoed.as_str()) {
            self.discard_import_preview(data);
            let mut draft = self.import_draft();
            draft.clear_prepared();
            self.store_import_draft(&draft);
            cx.notify();
            return;
        }
        let (start, end) = data["import_fields"]["start"]
            .as_str()
            .zip(data["import_fields"]["end"].as_str())
            .and_then(|(start, end)| clip_range(start, end, meme).ok())
            .unwrap_or((0., 0.));
        let mut draft = self.import_draft();
        // L'intention de ce job est consommée une seule fois ; une empreinte
        // différente ne reprend pas ce résultat.
        let pending = match draft.take_pending(job) {
            Some(pending) if pending.fingerprint == echoed => Some(pending),
            Some(_) => {
                self.discard_import_preview(data);
                self.store_import_draft(&draft);
                cx.notify();
                return;
            }
            None => None,
        };
        draft.prepared_key = data["import_preview"]["file"].as_str().map(str::to_owned);
        draft.clip_range = Some(TimeRange { start, end });
        draft.phase = ImportPhase::Ready;
        draft.progress = None;
        draft.job = None;
        draft.cancel = None;
        self.store_import_draft(&draft);
        if let Some(overlay) = &mut self.overlay {
            overlay.data["import_preview"] = data["import_preview"].clone();
            overlay.data["import_fields"] = data["import_fields"].clone();
        }
        // Reprise de l'intention, une seule fois : Envoyer publie ce clip,
        // Tester l'écoute en local. Aucun second clic, aucune annonce.
        match pending.map(|pending| pending.intent) {
            Some(ImportIntent::Send) => self.publish_board_import(window, cx),
            Some(ImportIntent::Test) => self.play_import_preview(window, cx),
            _ => cx.notify(),
        }
    }

    pub(super) fn import_failed(&mut self, cx: &mut Context<Self>) {
        let mut draft = self.import_draft();
        draft.phase = ImportPhase::Idle;
        draft.progress = None;
        draft.job = None;
        // Une préparation qui échoue ne doit jamais publier plus tard.
        draft.pending = None;
        self.store_import_draft(&draft);
        cx.notify();
    }

    /// Ferme la modale seulement après un succès réel et supprime les
    /// temporaires. Un échec laisse la source stagée et le clip pour réessayer.
    pub(super) fn finish_import_success(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let meme = self.import_meme();
        self.stop_import_audition("publish");
        self.clear_import_trim();
        let paths = self.import_temp_paths();
        #[cfg(debug_assertions)]
        if self.preview_mode {
            let _ = std::fs::write(
                self.backend.directory.join("preview-import-discard.json"),
                json!({"paths": &paths, "meme": meme}).to_string(),
            );
        }
        for path in paths {
            self.backend.dispatch(Action::DiscardImport(path.into()));
        }
        self.overlay = self.previous_overlay.take();
        self.clear_import_bounds();
        self.notice = Some((
            t(if meme {
                "gpui.importPublishedMeme"
            } else {
                "gpui.importPublishedSound"
            })
            .into(),
            Instant::now(),
        ));
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// Nettoyage à la fermeture ou à la déconnexion : annule le job, supprime
    /// source stagée, clip et vignette, sans jamais toucher à l'original.
    pub(super) fn cleanup_import_temps(&mut self) {
        self.stop_import_audition("close");
        self.clear_import_trim();
        if let Some(id) = self
            .overlay
            .as_ref()
            .filter(|o| {
                matches!(
                    o.kind,
                    OverlayKind::Form(FormKind::ImportSound | FormKind::ImportMeme)
                )
            })
            .and_then(|o| o.request)
        {
            self.backend.dispatch(Action::CancelOperation(id));
        }
        for path in self.import_temp_paths() {
            self.backend.dispatch(Action::DiscardImport(path.into()));
        }
        if let Some(overlay) = &mut self.overlay {
            if matches!(
                overlay.kind,
                OverlayKind::Form(FormKind::ImportSound | FormKind::ImportMeme)
            ) {
                overlay.data["draft"] = Value::Null;
            }
        }
    }

    // ── Découpeur audio (lot 3B) ──────────────────────────────────────────
    //
    // La région du `Trimmer` est la source de vérité : les champs texte
    // `start`/`end` du formulaire n'en sont qu'un miroir, resynchronisé à
    // chaque geste et juste avant la construction du payload. La préécoute
    // passe par `media::play_short_audio`, dont `output()` route vers le
    // registre de rendu local quand un appel tourne (référence AEC) et vers
    // CPAL sinon : jamais le micro ni Matrix. `play_clip` est exclu (il
    // supprime son fichier d'entrée et ne prend pas de plage).

    /// Repart d'une source neuve : enveloppe, erreur et découpeur oubliés.
    pub(super) fn clear_import_trim(&mut self) {
        if let Some(stop) = self.import_trim_stop.take() {
            stop.store(true, Ordering::Release);
        }
        self.import_trim = None;
        self.import_trim_peaks = None;
        self.import_trim_source = None;
        self.import_trim_error = None;
        self.import_trim_frames = None;
        self.import_video_image = None;
        self.import_trim_inputs = None;
        self.import_trim_input_subscriptions.clear();
        self.import_trim_press += 1;
    }

    /// Coupe la préécoute : le drapeau d'arrêt est armé et le curseur reste là
    /// où la lecture s'est arrêtée (c'est lui que « Fixer le début/la fin »
    /// utilisera).
    pub(super) fn stop_import_audition(&mut self, reason: &str) {
        let Some(audition) = self.import_audition.take() else {
            return;
        };
        audition.stop.store(true, Ordering::Release);
        if let Some(player) = &audition.video {
            player.stop();
        }
        let at = audition.span.cursor_after(audition.elapsed());
        if let Some(trim) = &mut self.import_trim {
            trim.set_cursor(at);
        }
        #[cfg(debug_assertions)]
        if self.preview_mode {
            let _ = std::fs::write(
                self.backend.directory.join("preview-sound-audition-stop.json"),
                json!({
                    "at": at,
                    "reason": reason,
                    "span": [audition.span.start, audition.span.end],
                })
                .to_string(),
            );
        }
        #[cfg(not(debug_assertions))]
        let _ = (reason, at);
    }

    /// Recopie la région du découpeur dans les champs `start`/`end` du
    /// formulaire, seuls lus par la requête de préparation et par
    /// `apply_import_preview`. Arrondi au milliseconde : une valeur visible
    /// n'est jamais remplacée par un arrondi différent.
    pub(super) fn sync_import_trim_fields(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sync_trim_inputs(window, cx);
        let Some(trim) = &self.import_trim else {
            return;
        };
        let region = trim.region();
        let values = [
            ("start", trim_seconds(region.start)),
            ("end", trim_seconds(region.end)),
        ];
        let Some(overlay) = &self.overlay else { return };
        for (key, value) in values {
            if let Some(field) = overlay.fields.iter().find(|field| field.key == key) {
                field
                    .input.set_value(value.clone(), window, cx);
            }
        }
    }

    /// Décodage de l'enveloppe de pics, hors thread UI et annulable. Le
    /// résultat n'est adopté que si la source est toujours celle du découpeur.
    pub(super) fn start_import_trim_peaks(
        &mut self,
        path: PathBuf,
        duration: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(previous) = self.import_trim_stop.replace(Arc::new(AtomicBool::new(false))) {
            previous.store(true, Ordering::Release);
        }
        let Some(stop) = self.import_trim_stop.clone() else {
            return;
        };
        let key = path.to_string_lossy().into_owned();
        self.import_trim_source = Some(key.clone());
        self.import_trim_peaks = None;
        self.import_trim_error = None;
        let (sender, receiver) = async_channel::bounded(1);
        let decoder_stop = stop.clone();
        self.backend.runtime.spawn_blocking(move || {
            let result = (|| -> Result<PeakEnvelope, String> {
                let module = crate::video_loader::available()
                    .ok_or_else(|| t("gpui.ui.native_video_module_required").to_owned())?;
                let max_ms = (duration.max(0.0) * 1000.0)
                    .ceil()
                    .min(f64::from(u32::MAX)) as u32;
                let mut envelope = PeakEnvelope::new(8_000);
                module
                    .decode_audio(&path, 0, max_ms, 2, 8_000, &decoder_stop, |pcm, _| {
                        // Le décodeur coupe ses tranches sur des trames
                        // entières : `push` accumule la cellule en cours.
                        envelope.push(pcm, 2);
                        true
                    })
                    .map_err(|error| error.to_string())?;
                Ok(envelope)
            })();
            let _ = sender.send_blocking(result);
        });
        let view = cx.entity().downgrade();
        let wanted = key.clone();
        let cancelled = stop.clone();
        cx.spawn_in(window, async move |_, cx| {
            let Ok(result) = receiver.recv().await else {
                return;
            };
            let _ = view.update_in(cx, |this, _, cx| {
                if cancelled.load(Ordering::Acquire)
                    || this.import_trim_source.as_deref() != Some(wanted.as_str())
                    || this.import_trim.is_none()
                {
                    return;
                }
                match result {
                    Ok(envelope) if envelope.duration() > 0.0 => {
                        if let Some(trim) = &mut this.import_trim {
                            trim.set_silences(envelope.silences());
                        }
                        this.import_trim_peaks = Some((wanted.clone(), Arc::new(envelope)));
                        this.import_trim_error = None;
                    }
                    Ok(_) => {
                        this.import_trim_error = Some(t("gpui.trimDecodeFailed").to_owned());
                    }
                    Err(error) => {
                        log::warn!("Forme d'onde du découpage : {error}");
                        this.import_trim_error = Some(t("gpui.trimDecodeFailed").to_owned());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Pics de la piste demandée ; silencieux tant que l'enveloppe n'est pas là
    /// ou qu'elle appartient à une autre source.
    fn import_peaks(&self, start: f64, end: f64, zoomed: bool) -> Vec<Peak> {
        let Some((key, envelope)) = &self.import_trim_peaks else {
            return vec![Peak::SILENT; audio_trim::PEAK_BUCKETS];
        };
        if Some(key.as_str()) != self.import_trim_source.as_deref() {
            return vec![Peak::SILENT; audio_trim::PEAK_BUCKETS];
        }
        if zoomed {
            envelope.peaks_range(start, end, audio_trim::PEAK_BUCKETS)
        } else {
            envelope.peaks(audio_trim::PEAK_BUCKETS)
        }
    }

    /// Champs « Début » et « Fin » du relevé : un temps tapé (secondes ou
    /// m:ss) s'applique à Entrée ou en quittant le champ.
    pub(super) fn ensure_trim_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.import_trim_inputs.is_some() {
            return;
        }
        let start = cx.new(|cx| InputState::new(window, cx));
        let end = cx.new(|cx| InputState::new(window, cx));
        self.import_trim_input_subscriptions = [(start.clone(), false), (end.clone(), true)]
            .into_iter()
            .map(|(input, is_end)| {
                cx.subscribe_in(&input, window, move |this, _, event, window, cx| {
                    let enter = matches!(event, InputEvent::PressEnter { .. });
                    if enter || matches!(event, InputEvent::Blur) {
                        this.apply_trim_input(is_end, enter, window, cx);
                    }
                })
            })
            .collect();
        self.import_trim_inputs = Some((start, end));
        self.sync_trim_inputs(window, cx);
    }

    /// Recopie la sélection dans les champs du relevé, sauf dans celui qu'on
    /// est en train de taper.
    fn sync_trim_inputs(&self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(trim), Some((start, end))) = (&self.import_trim, &self.import_trim_inputs) else {
            return;
        };
        let region = trim.region();
        for (input, value) in [(start, region.start), (end, region.end)] {
            if !input.focus_handle(cx).is_focused(window) {
                let text = format_time(value);
                input.update(cx, |input, cx| input.set_value(text, window, cx));
            }
        }
    }

    fn apply_trim_input(
        &mut self,
        is_end: bool,
        enter: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((start, end)) = self.import_trim_inputs.clone() else {
            return;
        };
        let input = if is_end { end } else { start };
        let text = input.read(cx).value().to_string();
        if enter {
            // Entrée rend le clavier du découpeur (Espace, I, O).
            self.focus.focus(window, cx);
        }
        let parsed = crate::imports::parse_seconds(&text).filter(|_| !self.trim_busy());
        let changed = match (parsed, &mut self.import_trim) {
            (Some(seconds), Some(trim)) => {
                let before = trim.region();
                let region = if is_end {
                    trim.set_end(seconds)
                } else {
                    trim.set_start(seconds)
                };
                trim.show(if is_end { region.end } else { region.start });
                region != before
            }
            _ => false,
        };
        if changed {
            self.stop_import_audition("typed");
            self.import_trim_changed(window, cx);
        } else {
            // Valeur illisible ou inchangée : le champ reprend la sélection.
            let focused = input.focus_handle(cx).is_focused(window);
            if let Some(trim) = &self.import_trim {
                if !focused || enter {
                    let region = trim.region();
                    let text = format_time(if is_end { region.end } else { region.start });
                    input.update(cx, |input, cx| input.set_value(text, window, cx));
                }
            }
            cx.notify();
        }
    }

    /// Rectangle peint d'une piste du découpeur : origine x et largeur.
    fn trim_bounds(&self, key: &str) -> Option<(f32, f32)> {
        self.module_bounds
            .borrow()
            .get(key)
            .map(|bounds| (f32::from(bounds.origin.x), f32::from(bounds.size.width)))
            .filter(|(_, width)| *width > 1.0)
    }

    /// Piste principale (la vue courante) projetée sur sa largeur peinte, et
    /// l'abscisse locale du pointeur. Hors de la piste, `x` déborde : le temps
    /// est borné à la vue.
    fn trim_track_point(&self, position: Point<Pixels>) -> Option<(f32, Lane)> {
        let trim = self.import_trim.as_ref()?;
        let (origin, width) = self
            .trim_bounds(TRIM_TRACK)
            .unwrap_or((0.0, audio_trim::CANVAS_WIDTH));
        Some((f32::from(position.x) - origin, trim.view().lane(width)))
    }

    fn trim_minimap_time(&self, position: Point<Pixels>) -> Option<f64> {
        let trim = self.import_trim.as_ref()?;
        let (origin, width) = self
            .trim_bounds(TRIM_MINIMAP)
            .unwrap_or((0.0, audio_trim::CANVAS_WIDTH));
        Some(Lane::new(0.0, trim.duration(), width).time_at(f32::from(position.x) - origin))
    }

    /// Appui dans la piste : poignée, sélection ou nouvelle sélection ; un
    /// appui sans déplacement pose le curseur au relâché. Maintenir une
    /// poignée ouvre la loupe.
    fn import_trim_down(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.trim_busy() {
            return;
        }
        let Some((x, lane)) = self.trim_track_point(position) else {
            return;
        };
        self.stop_import_audition("seek");
        // Le clavier du découpeur (Espace, I, O, flèches) vise la fenêtre.
        self.focus.focus(window, cx);
        let Some(trim) = &mut self.import_trim else {
            return;
        };
        let mode = trim.hit(x, lane);
        trim.begin_drag(mode, x, lane);
        self.import_trim_press += 1;
        if matches!(mode, DragMode::Left | DragMode::Right) {
            let press = self.import_trim_press;
            let width = lane.width;
            let view = cx.entity().downgrade();
            cx.spawn_in(window, async move |_, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(TRIM_LOUPE_DELAY_MS))
                    .await;
                let _ = view.update(cx, |this, cx| {
                    if this.import_trim_press == press
                        && this
                            .import_trim
                            .as_mut()
                            .is_some_and(|trim| trim.open_loupe(x, width))
                    {
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        cx.notify();
    }

    fn import_trim_minimap_down(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.trim_busy() {
            return;
        }
        let Some(time) = self.trim_minimap_time(position) else {
            return;
        };
        self.focus.focus(window, cx);
        if let Some(trim) = &mut self.import_trim {
            trim.begin_navigate(time);
            cx.notify();
        }
    }

    /// Mouvement dans la zone du découpeur : le geste en cours (piste) ou la
    /// navigation (mini-carte) suit le pointeur, même hors de sa piste.
    fn import_trim_move(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(trim) = &self.import_trim else {
            return;
        };
        if trim.navigating() {
            let time = self.trim_minimap_time(position);
            if let (Some(time), Some(trim)) = (time, &mut self.import_trim) {
                trim.navigate_to(time);
                cx.notify();
            }
            return;
        }
        if !trim.is_dragging() {
            return;
        }
        let Some((x, lane)) = self.trim_track_point(position) else {
            return;
        };
        let Some(trim) = &mut self.import_trim else {
            return;
        };
        if trim.drag_to(x, lane).is_none() {
            return;
        }
        self.import_trim_changed(window, cx);
    }

    fn import_trim_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Un relâché annule la loupe en attente.
        self.import_trim_press += 1;
        let Some(trim) = &mut self.import_trim else {
            return;
        };
        if trim.navigating() {
            trim.end_navigate();
            cx.notify();
            return;
        }
        match trim.end_drag() {
            DragEnd::None => return,
            DragEnd::Click(_) => self.refresh_meme_still(window, cx),
            DragEnd::Moved | DragEnd::Loupe => {}
        }
        cx.notify();
    }

    /// Molette : zoom autour du pointeur (vers le haut : plus près), Maj ou
    /// défilement horizontal : déplacement de la vue.
    fn import_trim_wheel(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        let Some((x, lane)) = self.trim_track_point(event.position) else {
            return;
        };
        let delta = event.delta.pixel_delta(px(20.));
        let (dx, dy) = (f32::from(delta.x), f32::from(delta.y));
        let Some(trim) = &mut self.import_trim else {
            return;
        };
        if event.modifiers.shift || dx.abs() > dy.abs() {
            let shift = if dx.abs() > dy.abs() { dx } else { dy };
            trim.pan(-f64::from(shift) * lane.seconds_per_pixel());
        } else {
            trim.zoom_at(lane.time_at(x), (-f64::from(dy) * 0.004).exp());
        }
        cx.stop_propagation();
        cx.notify();
    }

    /// Boutons et touches de zoom : `Some(facteur)` autour du curseur, `None`
    /// pour toute la source.
    pub(super) fn import_trim_zoom(&mut self, step: i8, cx: &mut Context<Self>) {
        let Some(trim) = &mut self.import_trim else {
            return;
        };
        match step {
            0 => {
                trim.toggle_all();
            }
            1.. => {
                trim.zoom_in();
            }
            _ => {
                trim.zoom_at(trim.cursor(), 1.0 / ZOOM_STEP);
            }
        }
        cx.notify();
    }

    /// Flèches : le curseur avance ou recule (en dixièmes de seconde) ; une
    /// lecture en cours repart du nouveau curseur.
    pub(super) fn import_trim_nudge(
        &mut self,
        tenths: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let playing = self.import_audition.is_some();
        self.stop_import_audition("nudge");
        let Some(trim) = &mut self.import_trim else {
            return;
        };
        let step = if tenths.abs() >= 10 {
            NUDGE_FAST_SECONDS
        } else {
            NUDGE_SECONDS
        };
        trim.nudge_cursor(step * f64::from(tenths.signum()));
        if playing {
            let span = trim.play();
            self.start_import_audition(span, window, cx);
        } else {
            self.refresh_meme_still(window, cx);
        }
        cx.notify();
    }

    pub(super) fn import_trim_toggle_snap(&mut self, cx: &mut Context<Self>) {
        if let Some(trim) = &mut self.import_trim {
            trim.toggle_snap();
            cx.notify();
        }
    }

    pub(super) fn import_trim_toggle_lock(&mut self, cx: &mut Context<Self>) {
        if let Some(trim) = &mut self.import_trim {
            trim.toggle_lock();
            cx.notify();
        }
    }

    /// Après un geste : bornes texte resynchronisées, clip préparé invalidé et
    /// plage du brouillon alignée sur la sélection visible.
    fn import_trim_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_import_trim_fields(window, cx);
        self.invalidate_import_prepared(window, cx);
        self.refresh_meme_still(window, cx);
        if let Some(trim) = self.import_trim.as_ref().filter(|_| !self.chat_video_trimming()) {
            let region = trim.region();
            let mut draft = self.import_draft();
            draft.clip_range = Some(TimeRange {
                start: region.start,
                end: region.end,
            });
            self.store_import_draft(&draft);
        }
        #[cfg(debug_assertions)]
        if self.preview_mode {
            let _ = std::fs::write(
                self.backend.directory.join("preview-import-trim.json"),
                json!({
                    "start": self.import_trim.as_ref().map(|trim| trim.region().start),
                    "end": self.import_trim.as_ref().map(|trim| trim.region().end),
                    "readout": self.import_trim.as_ref().map(Trimmer::readout),
                })
                .to_string(),
            );
        }
        cx.notify();
    }

    /// Bornes texte d'un mème modifiées : l'extrait déjà préparé ne
    /// correspond plus, il est jeté et refait au prochain « Tester » ou
    /// « Envoyer ». (Le son a son découpeur, qui invalide lui-même.)
    pub(super) fn import_range_edited(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.import_meme() {
            self.invalidate_import_prepared(window, cx);
            cx.notify();
        }
    }

    /// Un clip déjà préparé ne correspond plus à la fenêtre visible : il est
    /// supprimé (jamais publié sous une autre sélection) et la requête en
    /// cours est annulée.
    fn invalidate_import_prepared(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
        let Some(overlay) = &self.overlay else { return };
        let draft = ImportDraft::from_value(&overlay.data["draft"]);
        if draft.prepared_key.is_none() && overlay.request.is_none() {
            return;
        }
        if let Some(id) = overlay.request {
            self.backend.dispatch(Action::CancelOperation(id));
        }
        let prepared = draft.prepared_key.clone();
        let thumbnail = overlay.data["import_preview"]["thumbnail"]
            .as_str()
            .map(str::to_owned);
        if let Some(overlay) = &mut self.overlay {
            overlay.request = None;
            overlay.data["import_preview"] = Value::Null;
            overlay.error = None;
        }
        for path in prepared.into_iter().chain(thumbnail) {
            self.backend.dispatch(Action::DiscardImport(path.into()));
        }
        let mut draft = self.import_draft();
        draft.clear_prepared();
        if let Some(trim) = &self.import_trim {
            let region = trim.region();
            draft.clip_range = Some(TimeRange {
                start: region.start,
                end: region.end,
            });
        }
        self.store_import_draft(&draft);
        // Les contrôles du pied qui disparaissent (Envoyer, Tester) ne doivent
        // pas laisser leur ancien rectangle dans la trace du harnais.
        self.clear_import_bounds();
    }

    fn import_gain_value(&self, cx: &App) -> f32 {
        self.overlay
            .as_ref()
            .and_then(|overlay| overlay.fields.iter().find(|field| field.key == "gain"))
            .and_then(|field| field.input.value(cx).parse::<f32>().ok())
            .map(quantize_gain)
            .unwrap_or(audio_trim::GAIN_DEFAULT)
    }

    pub(super) fn import_trim_toggle_play(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.import_audition.is_some() {
            self.stop_import_audition("pause");
            cx.notify();
            return;
        }
        let Some(span) = self.import_trim.as_ref().map(Trimmer::play) else {
            return;
        };
        self.start_import_audition(span, window, cx);
    }

    pub(super) fn import_trim_play_selection(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(span) = self.import_trim.as_ref().map(Trimmer::play_selection) else {
            return;
        };
        self.start_import_audition(span, window, cx);
    }

    /// « Tester » : auditionne la sélection avec le volume courant, avant tout
    /// encodage ; un second clic arrête la préécoute.
    pub(super) fn import_trim_test(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.import_audition.is_some() {
            self.stop_import_audition("pause");
            cx.notify();
            return;
        }
        self.import_trim_play_selection(window, cx);
    }

    pub(super) fn import_trim_fix_start(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.trim_busy() {
            return;
        }
        self.stop_import_audition("fix");
        let Some(trim) = &mut self.import_trim else {
            return;
        };
        trim.fix_start();
        self.import_trim_changed(window, cx);
    }

    pub(super) fn import_trim_fix_end(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.trim_busy() {
            return;
        }
        self.stop_import_audition("fix");
        let Some(trim) = &mut self.import_trim else {
            return;
        };
        trim.fix_end();
        self.import_trim_changed(window, cx);
    }

    /// Décode la plage demandée puis la joue en local. Le décodage est borné
    /// (`decode_bounds`) et bloquant : il vit sur le pool bloquant du runtime,
    /// jamais sur le thread UI.
    fn start_import_audition(
        &mut self,
        span: PlaySpan,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !span.is_playable() {
            return;
        }
        // La source que le découpeur montre (brouillon des boards ou vidéo
        // du chat), posée par `start_import_trim_peaks`.
        let Some(path) = self.import_trim_source.clone() else {
            return;
        };
        let gain = self.import_gain_value(cx);
        self.stop_import_audition("restart");
        if let Some(trim) = &mut self.import_trim {
            trim.set_cursor(span.start);
        }
        self.import_audition_seq += 1;
        let seq = self.import_audition_seq;
        let stop = Arc::new(AtomicBool::new(false));
        self.import_audition = Some(ImportAudition {
            span,
            started: Instant::now(),
            stop: stop.clone(),
            seq,
            video: None,
            wants_video: self.trim_video() && !self.preview_mode,
        });
        // Mème : la vidéo elle-même (image et son) depuis le début de la
        // plage, ouverte hors du fil de l'interface. L'horloge du curseur en
        // tire les images et l'arrête à la fin de la plage.
        if self.trim_video() && !self.preview_mode {
            let source = PathBuf::from(&path);
            let offset = (span.start.max(0.0) * 1000.0) as u64;
            let volume = self.preferences.video_volume;
            let events = self.backend.events.clone();
            let (sender, receiver) = async_channel::bounded(1);
            self.backend.runtime.spawn_blocking(move || {
                let _ = sender.send_blocking(crate::media::Player::open_with_state(
                    source, offset, volume, false, events,
                ));
            });
            let view = cx.entity().downgrade();
            cx.spawn_in(window, async move |_, cx| {
                let Ok(opened) = receiver.recv().await else {
                    return;
                };
                let _ = view.update_in(cx, |this, _, cx| {
                    let current = this
                        .import_audition
                        .as_ref()
                        .is_some_and(|audition| audition.seq == seq);
                    match opened {
                        Ok(player) if current => {
                            if let Some(audition) = &mut this.import_audition {
                                audition.video = Some(player);
                            }
                        }
                        Ok(player) => player.stop(),
                        Err(error) if current => {
                            this.stop_import_audition("error");
                            this.set_error(format!("{error:#}"));
                        }
                        Err(_) => {}
                    }
                    cx.notify();
                });
            })
            .detach();
            self.spawn_import_audition_tick(seq, window, cx);
            cx.notify();
            return;
        }
        #[cfg(debug_assertions)]
        if self.preview_mode {
            // Aucun périphérique sous Xvfb : la preuve est l'intention locale
            // exacte (plage, gain, source), pas un son capturé.
            let _ = std::fs::write(
                self.backend.directory.join("preview-sound-audition.json"),
                json!({
                    "start": span.start,
                    "end": span.end,
                    "gain": gain,
                    "source": path,
                    "local": true,
                    "seq": seq,
                })
                .to_string(),
            );
        }
        #[cfg(feature = "native-voice")]
        if !self.preview_mode {
            let bounds = decode_bounds(span);
            let audio_path = PathBuf::from(&path);
            let keep = stop.clone();
            self.backend.runtime.spawn_blocking(move || {
                let Some(module) = crate::video_loader::available() else {
                    log::warn!("Préécoute du découpage : module vidéo natif absent");
                    return;
                };
                let cancelled = AtomicBool::new(false);
                let mut mono = Vec::new();
                let decoded = module.decode_audio(
                    &audio_path,
                    bounds.offset_ms,
                    bounds.duration_ms,
                    2,
                    48_000,
                    &cancelled,
                    |pcm, _| {
                        mono.reserve(pcm.len() / 2);
                        for frame in pcm.chunks_exact(2) {
                            mono.push(
                                ((i32::from(frame[0]) + i32::from(frame[1])) / 2) as i16,
                            );
                        }
                        true
                    },
                );
                if let Err(error) = decoded {
                    log::warn!("Préécoute du découpage : {error:#}");
                    return;
                }
                // `play_short_audio` applique le gain une seule fois, dans la
                // couche de lecture (`Stream::new(gain)`), et sa sortie reste
                // locale : registre de rendu de l'appel quand il tourne, CPAL
                // sinon.
                if keep.load(Ordering::Acquire) {
                    return;
                }
                let alive = keep.clone();
                if let Err(error) = crate::media::play_short_audio(mono, gain, move || {
                    !alive.load(Ordering::Acquire)
                }) {
                    log::warn!("Préécoute du découpage : {error:#}");
                }
            });
        }
        #[cfg(not(feature = "native-voice"))]
        {
            let _ = (&path, stop);
            log::warn!("Préécoute du découpage indisponible sans native-voice");
        }
        self.spawn_import_audition_tick(seq, window, cx);
        cx.notify();
    }

    /// Horloge du curseur (50 ms), indépendante de la sortie audio : Pause et
    /// fermeture arrêtent la boucle par le drapeau de l'audition.
    fn spawn_import_audition_tick(
        &mut self,
        seq: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = cx.entity().downgrade();
        cx.spawn_in(window, async move |_, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
                let Some(keep) = view
                    .update_in(cx, |this, window, cx| {
                        let Some(audition) =
                            this.import_audition.as_ref().filter(|entry| entry.seq == seq)
                        else {
                            return false;
                        };
                        let elapsed = audition.elapsed();
                        let span = audition.span;
                        // Une vidéo repeint déjà l'écran à chacune de ses
                        // images : le curseur suit sans repeint de plus.
                        let painted = audition.wants_video;
                        let ended = audition.video.as_ref().is_some_and(|player| player.ended());
                        if ended || span.exhausted(elapsed) {
                            this.stop_import_audition("end");
                            // Le curseur revient au départ de la lecture :
                            // Espace la rejoue.
                            if let Some(trim) = &mut this.import_trim {
                                trim.set_cursor(span.start);
                                trim.show(span.start);
                            }
                            this.refresh_meme_still(window, cx);
                            cx.notify();
                            return false;
                        }
                        let cursor = span.cursor_after(elapsed);
                        if let Some(trim) = &mut this.import_trim {
                            trim.set_cursor(cursor);
                            trim.show(cursor);
                        }
                        if !painted {
                            cx.notify();
                        }
                        true
                    })
                    .ok()
                else {
                    return;
                };
                if !keep {
                    return;
                }
            }
        })
        .detach();
    }

    /// État du découpeur pour `preview-interactions.json` : bornes, curseur,
    /// readout, enveloppe et lecture, lus par le harnais.
    #[cfg(debug_assertions)]
    pub(super) fn import_trim_status(&self, cx: &App) -> Value {
        let Some(trim) = &self.import_trim else {
            return Value::Null;
        };
        let region = trim.region();
        let (peaks, wave) = match &self.import_trim_peaks {
            Some((key, envelope)) if Some(key.as_str()) == self.import_trim_source.as_deref() => {
                let buckets = envelope.peaks(audio_trim::PEAK_BUCKETS);
                let loud = buckets
                    .iter()
                    .filter(|peak| peak.max.abs() > 0.02 || peak.min.abs() > 0.02)
                    .count();
                let level = buckets
                    .iter()
                    .fold(0.0f32, |level, peak| level.max(peak.max.abs()).max(peak.min.abs()));
                (
                    "ready",
                    json!({"buckets": buckets.len(), "loud": loud, "level": level}),
                )
            }
            _ if self.import_trim_source.is_some() => ("decoding", Value::Null),
            _ => ("none", Value::Null),
        };
        json!({
            "start": region.start,
            "end": region.end,
            "duration": trim.duration(),
            "min": trim.min_seconds(),
            "max": trim.max_seconds(),
            "cursor": trim.cursor(),
            "readout": trim.readout(),
            "over": trim.over_limit(),
            "view": [trim.view().start, trim.view().end],
            "zoomed": trim.zoomed(),
            "loupe": trim.loupe_open(),
            "snap": trim.snap(),
            "lock": trim.lock(),
            "silences": trim.silences().len(),
            "inputs": self.import_trim_inputs.as_ref().map(|(start, end)| json!([
                start.read(cx).value().to_string(),
                end.read(cx).value().to_string(),
            ])),
            "playing": self.import_audition.is_some(),
            "span": self.import_audition.as_ref().map(|audition| json!([audition.span.start, audition.span.end])),
            "gain": self.import_gain_value(cx),
            "peaks": peaks,
            "wave": wave,
            "error": self.import_trim_error,
            "source": self.import_trim_source,
            "video_still": self.import_video_image.is_some(),
            "frames": self.import_trim_frames.as_ref().map_or(0, |(_, frames)| frames.len()),
        })
    }

    /// Bouton d'origine (fichier / lien) de la première page. Tauri en fait
    /// deux actions neutres ; quand une source est réellement choisie, le port
    /// marque son origine en accent. Actif ou non, un bouton plein utilise la
    /// teinte de survol de `filled_control` — jamais `control()` + `bg(accent)`
    /// (libellé `on_accent` sur fond gris).
    fn import_mode_button(
        &self,
        id: &'static str,
        label: &'static str,
        action: UiAction,
        active: bool,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let base = if !enabled {
            self.bare_control(id, UiAction::Noop, cx)
                .bg(if active { p.accent } else { p.highest })
                .text_color(if active { p.on_accent } else { p.text })
                .opacity(0.5)
                .cursor(CursorStyle::Arrow)
        } else if active {
            self.filled_control(id, action, cx)
        } else {
            self.control(id, action, cx)
                .bg(p.highest)
                .text_color(p.text)
        };
        base.relative()
            .min_h(px(32.))
            .px(px(12.))
            .py(px(6.))
            .rounded(px(9.))
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(label)
            .child(self.record_bounds(id))
    }

    /// Un site demande une connexion : même panneau que l'import vidéo du
    /// chat ; un clic sur un navigateur (ou sur l'un de ses profils) relance
    /// l'analyse avec lui.
    fn render_board_browser_panel(
        &self,
        draft: &ImportDraft,
        error: Option<String>,
        busy: bool,
        profile: Option<Entity<InputState>>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let url = draft.url.as_deref().unwrap_or_default();
        let Ok((site, _)) = crate::video_browser::site_video_url(url) else {
            return div().into_any_element();
        };
        let selected = draft.browser.as_deref().and_then(crate::ytdlp::Browser::from_id);
        let probing = busy && draft.phase == ImportPhase::Analyzing && draft.browser_probe.is_some();
        let trying = draft
            .browser_url
            .as_deref()
            .filter(|_| probing)
            .and_then(|address| {
                crate::ytdlp::BrowserAccess::new(
                    site,
                    selected?,
                    draft.browser_profile.as_ref().map(|profile| profile.0.as_str()),
                )
                .ok()
                .filter(|_| !address.is_empty())
            });
        let field = profile.map(|profile| {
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
                    Input::new(&profile)
                        .appearance(false)
                        .bordered(false)
                        .disabled(busy)
                        .text_size(px(13.)),
                )
                .child(self.record_bounds("board-browser-profile"))
                .into_any_element()
        });
        self.render_browser_choice(
            BrowserPanel {
                flow: BrowserFlow::Board,
                site,
                browsers: crate::browser_presence::present(),
                selected,
                trying,
                busy,
                error,
                advanced: draft.browser_advanced,
                field,
                always: draft.browser_always,
                hidden: draft.login_hidden,
            },
            cx,
        )
        .into_any_element()
    }

    /// Carte « Depuis un lien » (500 px, comme les deux modales URL de Tauri) :
    /// installation, analyse, formats/qualités, plage source, progression.
    /// Elle remplace la carte fichier ; Annuler revient au mode fichier.
    pub(super) fn render_board_url_card(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(overlay) = &self.overlay else {
            return div().into_any_element();
        };
        let p = self.palette;
        let meme = matches!(overlay.kind, OverlayKind::Form(FormKind::ImportMeme));
        let busy = overlay.request.is_some();
        let draft = ImportDraft::from_value(&overlay.data["draft"]);
        let phase = draft.phase;
        let percent = draft.progress;
        let installed = draft.installed;
        let info = draft.info.clone();
        let error = overlay.error.clone();
        let fields: HashMap<_, _> = overlay
            .fields
            .iter()
            .map(|f| (f.key, f.input.line_state().clone()))
            .collect();
        let value = |key: &str| {
            fields
                .get(key)
                .map(|f| f.read(cx).value().to_string())
                .unwrap_or_default()
        };
        let url = value("url");
        let download_start = value("download_start");
        let download_end = value("download_end");
        let required = info.as_ref().is_some_and(|info| url_needs_range(info.duration));
        let range_result = info
            .as_ref()
            .map(|info| url_download_range(info.duration, &download_start, &download_end, required));
        let range = range_result
            .as_ref()
            .and_then(|result| result.as_ref().ok().copied().flatten());
        let range_ok = range_result
            .as_ref()
            .is_none_or(|result| result.is_ok());
        let audio_allowed = meme
            || info
                .as_ref()
                .is_none_or(|info| info.audio_size == 0 || url_sound_size_allowed(info.audio_size));
        // Sans analyse, le bouton est actif : un seul clic lance la sonde puis
        // le téléchargement par défaut. Une fois l'info là, les gardes 40 Mo et
        // plage obligatoire reprennent la main exactement comme avant.
        let analysed_ready = info.as_ref().is_none_or(|_| {
            range_ok && audio_allowed && (!meme || draft.height.is_some())
        });
        let can_download = installed == Some(true)
            && !busy
            && !url.trim().is_empty()
            && analysed_ready;
        let field = |key: &'static str, id: &'static str, locked: bool| {
            div()
                .relative()
                .flex_1()
                .min_w_0()
                .px(px(10.))
                .py(px(4.))
                .rounded(px(10.))
                .border_1()
                .border_color(p.border)
                .bg(p.card)
                .child(
                    Input::new(&fields[key])
                        .appearance(false)
                        .bordered(false)
                        .disabled(busy || locked)
                        .text_size(px(13.)),
                )
                .child(self.record_bounds(id))
        };
        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .font_family("Sion Heading")
                    .text_size(px(16.))
                    .font_weight(FontWeight::BOLD)
                    .child(t(if meme {
                        "extVideo.title"
                    } else {
                        "soundboard.importLinkTitle"
                    })),
            );
        if installed == Some(false) {
            body = body.child(self.caption(t("extAudio.notInstalled")));
            if phase == ImportPhase::Installing {
                body = body.child(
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
                        .child(self.record_bounds("board-url-progress")),
                );
            }
            body = body.child(self.import_button(
                "board-url-install",
                if phase == ImportPhase::Installing {
                    t_args(
                        "extAudio.installing",
                        &[("pct", percent.unwrap_or(0).to_string())],
                    )
                } else {
                    t("extAudio.install").to_owned()
                },
                if busy {
                    UiAction::Noop
                } else {
                    UiAction::ImportUrlInstall
                },
                cx,
            ));
        } else {
            // Le lien collé est sondé puis téléchargé de lui-même dans la
            // qualité par défaut : aucun geste de choix avant la sonde. Les
            // qualités ne s'affichent que si l'analyse s'arrête avant le
            // téléchargement (plage obligatoire, connexion par navigateur).
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .child(field("url", "board-url-input", false)),
            );
            if installed.is_none() {
                body = body.child(self.caption("…"));
            }
            // Sonde partie d'office avec le profil « Toujours » du site.
            if let (None, true, true) = (&info, draft.browser_auto, busy) {
                if let Some(access) = self.import_consented_access(&draft, cx) {
                    body = body.child(self.render_browser_using(
                        BrowserFlow::Board,
                        "board-url-browser-using",
                        &access,
                        true,
                        busy,
                        cx,
                    ));
                }
            }
            if let Some(info) = &info {
                body = body.child(self.caption(format!(
                    "{} · {}",
                    info.title,
                    format_duration(info.duration)
                )));
                if let Some(access) = self.import_browser_access(cx) {
                    body = body.child(self.render_browser_using(
                        BrowserFlow::Board,
                        "board-url-browser-using",
                        &access,
                        draft.browser_always,
                        busy,
                        cx,
                    ));
                }
                if required {
                    body = body
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(p.muted)
                                .child(t_args(
                                    "gpui.importSourceRangeHint",
                                    &[("dur", format_duration(info.duration))],
                                )),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(8.))
                                .child(div().text_size(px(12.)).child(t("extAudio.start")))
                                .child(field("download_start", "board-url-start", false))
                                .child(div().text_size(px(12.)).child(t("extAudio.end")))
                                .child(field("download_end", "board-url-end", false)),
                        );
                    if download_start.trim().is_empty() && download_end.trim().is_empty() {
                        body = body.child(
                            div()
                                .text_size(px(11.))
                                .text_color(p.error)
                                .child(t("gpui.importSourceRangeRequired")),
                        );
                    }
                }
                if meme {
                    let mut options = div()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .p(px(10.))
                        .rounded(px(10.))
                        .border_1()
                        .border_color(p.border);
                    for format in &info.options {
                        let selected = draft.height == Some(format.height);
                        let estimate = url_format_size(format.size, info.duration, range);
                        options = options.child(self.quality_option(
                            format!("board-url-quality-{}", format.height),
                            if busy {
                                UiAction::Noop
                            } else {
                                UiAction::ImportUrlQuality(format.height)
                            },
                            selected,
                            format.height,
                            format.codec.clone(),
                            estimate,
                            cx,
                        ));
                    }
                    body = body.child(options);
                    if let Some(format) = info
                        .options
                        .iter()
                        .find(|format| Some(format.height) == draft.height)
                    {
                        let estimate = url_format_size(format.size, info.duration, range);
                        body = body.child(
                            div()
                                .relative()
                                .text_size(px(11.))
                                .text_color(p.muted)
                                .child(t_args(
                                    "extVideo.fullDownload",
                                    &[(
                                        "size",
                                        if estimate == 0 {
                                            t("extVideo.sizeUnknown").to_owned()
                                        } else {
                                            format_size(estimate)
                                        },
                                    )],
                                ))
                                .child(self.record_bounds("board-url-full-download")),
                        );
                    }
                } else if info.audio_size > 0 {
                    body = body.child(
                        div()
                            .relative()
                            .text_size(px(11.))
                            .text_color(if url_sound_size_allowed(info.audio_size) {
                                p.muted
                            } else {
                                p.error
                            })
                            .child(t_args(
                                "gpui.urlSoundEstimate",
                                &[("size", format_size(info.audio_size))],
                            ))
                            .child(self.record_bounds("board-url-sound-estimate")),
                    );
                } else {
                    body = body.child(self.caption(t(
                        "gpui.ui.url_import_downloads_the_whole_media",
                    )));
                }
                if !meme && info.audio_size > 0 && !url_sound_size_allowed(info.audio_size) {
                    body = body.child(
                        div()
                            .relative()
                            .text_size(px(12.))
                            .text_color(p.error)
                            .child(t("gpui.urlSoundTooLarge"))
                            .child(self.record_bounds("board-url-too-large")),
                    );
                }
            }
        }
        if busy
            && matches!(
                phase,
                ImportPhase::Installing
                    | ImportPhase::Downloading
                    | ImportPhase::Cutting
                    | ImportPhase::Preparing
            )
            && installed != Some(false)
        {
            let label = match phase {
                ImportPhase::Installing => t_args(
                    "extAudio.installing",
                    &[("pct", percent.unwrap_or(0).to_string())],
                ),
                ImportPhase::Downloading => t("extAudio.downloading").to_owned(),
                ImportPhase::Cutting => t("gpui.importCutting").to_owned(),
                _ => t("gpui.importPreparing").to_owned(),
            };
            let ratio = percent.unwrap_or(0) as f32 / 100.;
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
                                .w(relative(ratio.clamp(0., 1.)))
                                .rounded_full()
                                .bg(p.accent),
                        )
                        .child(self.record_bounds("board-url-progress")),
                );
        }
        if browser_panel_visible(draft.login_required, info.is_some(), error.is_some()) {
            body = body.child(self.render_board_browser_panel(
                &draft,
                error.clone(),
                busy,
                fields.get("browser_profile").cloned(),
                cx,
            ));
        } else if let Some(error) = error {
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
                    .child(self.record_bounds("board-url-error")),
            );
            if let (Some((installed, latest)), false) = (&draft.ytdlp_update, busy) {
                body = body.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(p.muted)
                                .child(t_args(
                                    "gpui.ytdlpOutdated",
                                    &[("installed", installed.clone()), ("latest", latest.clone())],
                                )),
                        )
                        .child(self.import_button(
                            "board-url-update-ytdlp",
                            t("gpui.ytdlpUpdateRetry"),
                            UiAction::ImportUrlUpdateYtdlp,
                            cx,
                        )),
                );
            }
        }
        let footer = div()
            .relative()
            .flex_shrink_0()
            .flex()
            .flex_wrap()
            .justify_end()
            .gap(px(8.))
            .child(self.import_button(
                "board-url-cancel",
                t("poll.cancel"),
                UiAction::ImportUrlBack,
                cx,
            ))
            // Connexion demandée : le choix du navigateur relance l'analyse,
            // un « Télécharger » anonyme ne ferait que reprendre le refus.
            .when(installed != Some(false) && !(draft.login_required && info.is_none()), |d| {
                d.child(self.import_filled_button(
                    "board-url-download",
                    if busy {
                        // Étape exacte : la sonde s'annonce comme telle, sans
                        // pourcentage fictif ; le téléchargement suit.
                        match phase {
                            ImportPhase::Analyzing => t("extAudio.analyzing"),
                            ImportPhase::Cutting => t("gpui.importCutting"),
                            _ if meme => t("extVideo.downloading"),
                            _ => t("extAudio.downloading"),
                        }
                    } else if meme {
                        t("extVideo.download")
                    } else {
                        t("extAudio.download")
                    },
                    UiAction::ImportUrlDownload,
                    can_download,
                    cx,
                ))
            })
            .child(self.record_bounds("board-url-footer"));
        self.modal_backdrop("board-import-backdrop", rgba(0x00000080), None, cx)
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .id("board-import-url-dialog")
                    .relative()
                    .flex()
                    .flex_col()
                    .w(px(500.))
                    .max_w(window.viewport_size().width - px(32.))
                    .max_h(window.viewport_size().height - px(32.))
                    .p(px(20.))
                    .rounded(px(16.))
                    .bg(p.high)
                    .shadow_lg()
                    .border_1()
                    .border_color(p.border)
                    // Le corps seul défile : il prend la place restante sous le
                    // plafond de la carte (`min_h_0` pour que le défilement
                    // puisse rétrécir au petit viewport) et le pied reste peint.
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .child(self.with_scrollbar(
                                "board-url-content",
                                ScrollbarAxis::Vertical,
                                div()
                                    .id("board-url-content")
                                    .w_full()
                                    .h_full()
                                    .min_h_0()
                                    .overflow_y_scroll()
                                    .child(body),
                            ))
                            .child(self.record_bounds("board-url-body")),
                    )
                    // Séparation corps/pied : 14 px réservés dans la hauteur de
                    // la carte, jamais une marge qui rogne la fin du corps.
                    .child(div().flex_shrink_0().h(px(14.)))
                    .child(footer)
                    .child(self.record_bounds("board-import-url-dialog")),
            )
            .into_any_element()
    }

    /// Une piste du découpeur : forme d'onde peinte au canvas, parties hors
    /// sélection assombries, bordure et poignées, curseur ambre. La piste du
    /// zoom place le curseur au clic ; celle d'ensemble déplace la zone.
    /// Piste principale : la vue courante (toute la source ou un zoom), les
    /// silences quand l'aimant est actif, la sélection, ses poignées et le
    /// curseur. Un seul gestionnaire d'appui : `Trimmer::hit` choisit le geste.
    fn trim_track(&self, trim: &Trimmer, busy: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let view = trim.view();
        let region = trim.region();
        let span = view.span().max(0.001);
        let fraction = move |seconds: f64| ((seconds - view.start) / span) as f32;
        let left = fraction(region.start).clamp(0.0, 1.0);
        let right = fraction(region.end).clamp(0.0, 1.0);
        let wave = Hsla { a: 0.35, ..p.text };
        let quiet = Hsla { a: 0.07, ..p.text };
        let selection_fill = Hsla { a: 0.14, ..p.accent };
        let amber = Hsla::from(rgb(0xfbbf24));
        let peaks = self.import_peaks(view.start, view.end, true);
        let silences: Vec<Peak> = if trim.snap() {
            trim.silences()
                .iter()
                .filter(|(start, end)| *end > view.start && *start < view.end)
                .map(|&(start, end)| Peak {
                    min: fraction(start).max(0.0),
                    max: fraction(end).min(1.0),
                })
                .collect()
        } else {
            Vec::new()
        };
        let paint = move |bounds: Bounds<Pixels>, _, window: &mut Window, _: &mut App| {
            let width = f32::from(bounds.size.width);
            if !silences.is_empty() && width > 0.0 {
                let mut path = gpui::PathBuilder::fill();
                for zone in &silences {
                    let x0 = bounds.origin.x + px(zone.min * width);
                    let x1 = bounds.origin.x + px(zone.max * width);
                    let bottom = bounds.origin.y + bounds.size.height;
                    path.move_to(point(x0, bounds.origin.y));
                    path.line_to(point(x1, bounds.origin.y));
                    path.line_to(point(x1, bottom));
                    path.line_to(point(x0, bottom));
                    path.close();
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, quiet);
                }
            }
            paint_peaks(bounds, &peaks, wave, window);
        };
        let mut lane = div()
            .id("trim-track")
            .relative()
            .w_full()
            .min_w_0()
            .h(px(TRIM_TRACK_HEIGHT))
            .rounded(px(8.))
            .overflow_hidden()
            .bg(p.highest)
            .cursor(CursorStyle::IBeam)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    this.import_trim_down(event.position, window, cx);
                }),
            )
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                this.import_trim_wheel(event, cx);
            }))
            .child(canvas(|_, _, _| {}, paint).absolute().inset_0());
        // Hors de la sélection, la piste s'assombrit.
        if left > 0.0 {
            lane = lane.child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left_0()
                    .w(relative(left))
                    .bg(rgba(0x00000073)),
            );
        }
        if right < 1.0 {
            lane = lane.child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(relative(right))
                    .w(relative(1.0 - right))
                    .bg(rgba(0x00000073)),
            );
        }
        if right > left {
            lane = lane.child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(relative(left))
                    .w(relative(right - left))
                    .border_t_2()
                    .border_b_2()
                    .border_color(p.accent)
                    .bg(selection_fill)
                    .cursor(CursorStyle::OpenHand)
                    .child(self.record_bounds("board-trim-selection")),
            );
        }
        let cursor = fraction(trim.cursor());
        if (0.0..=1.0).contains(&cursor) {
            lane = lane.child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(relative(cursor))
                    .ml(px(-1.))
                    .w(px(2.))
                    .bg(amber),
            );
        }
        for (key, at) in [
            ("board-trim-left", fraction(region.start)),
            ("board-trim-right", fraction(region.end)),
        ] {
            if !(-0.001..=1.001).contains(&at) {
                continue;
            }
            let at = at.clamp(0.0, 1.0);
            // Aux bords, la poignée se cale entièrement dans la piste.
            let margin = if at <= 0.005 {
                0.0
            } else if at >= 0.995 {
                -12.0
            } else {
                -6.0
            };
            lane = lane.child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(relative(at))
                    .ml(px(margin))
                    .w(px(12.))
                    .rounded(px(4.))
                    .bg(p.accent)
                    .opacity(if busy { 0.4 } else { 0.9 })
                    .cursor(CursorStyle::ResizeLeftRight)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(div().w(px(2.)).h(px(22.)).rounded(px(1.)).bg(p.on_accent))
                    .child(self.record_bounds(key)),
            );
        }
        lane.child(self.record_bounds(TRIM_TRACK)).into_any_element()
    }

    /// Mini-carte : toute la source, la sélection, le curseur et le cadre de
    /// la vue quand la piste est zoomée. Cliquer ou glisser y amène la piste.
    fn trim_minimap(&self, trim: &Trimmer, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let duration = trim.duration().max(0.001);
        let at = move |seconds: f64| ((seconds / duration) as f32).clamp(0.0, 1.0);
        let region = trim.region();
        let view = trim.view();
        let peaks = self.import_peaks(0.0, trim.duration(), false);
        let wave = Hsla { a: 0.3, ..p.text };
        let amber = Hsla::from(rgb(0xfbbf24));
        let paint = move |bounds: Bounds<Pixels>, _, window: &mut Window, _: &mut App| {
            paint_peaks(bounds, &peaks, wave, window);
        };
        let (left, right) = (at(region.start), at(region.end));
        let mut map = div()
            .id("trim-minimap")
            .relative()
            .w_full()
            .min_w_0()
            .h(px(TRIM_MINIMAP_HEIGHT))
            .rounded(px(6.))
            .overflow_hidden()
            .bg(p.highest)
            .cursor(CursorStyle::PointingHand)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    this.import_trim_minimap_down(event.position, window, cx);
                }),
            )
            .child(canvas(|_, _, _| {}, paint).absolute().inset_0())
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(relative(left))
                    .w(relative((right - left).max(0.004)))
                    .bg(Hsla { a: 0.3, ..p.accent }),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(relative(at(trim.cursor())))
                    .w(px(1.))
                    .bg(amber),
            );
        if trim.zoomed() {
            let (start, end) = (at(view.start), at(view.end));
            map = map.child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(relative(start))
                    .w(relative((end - start).max(0.01)))
                    .rounded(px(4.))
                    .border_1()
                    .border_color(p.text)
                    .child(self.record_bounds("board-trim-viewport")),
            );
        }
        map.child(self.record_bounds(TRIM_MINIMAP)).into_any_element()
    }

    /// Graduation sous la piste : un repère tous les ~84 px, en secondes
    /// rondes (dixièmes quand on zoome fort).
    fn trim_ticks(&self, view: View) -> Div {
        const STEPS: [f64; 15] = [
            0.1, 0.2, 0.5, 1., 2., 5., 10., 15., 30., 60., 120., 300., 600., 1800., 3600.,
        ];
        let p = self.palette;
        let width = f64::from(
            self.trim_bounds(TRIM_TRACK)
                .map_or(audio_trim::CANVAS_WIDTH, |(_, width)| width),
        );
        let span = view.span().max(0.001);
        let step = STEPS
            .iter()
            .copied()
            .find(|step| step / span * width >= 84.0)
            .unwrap_or(7200.);
        let mut row = div()
            .relative()
            .w_full()
            .h(px(14.))
            .overflow_hidden()
            .text_size(px(11.))
            .text_color(p.muted);
        let mut tick = (view.start / step - 1e-9).ceil() * step;
        let mut count = 0;
        while tick <= view.end + 1e-9 && count < 40 {
            let fraction = (tick - view.start) / span;
            if fraction * width < width - 36.0 {
                row = row.child(
                    div()
                        .absolute()
                        .top_0()
                        .left(relative(fraction as f32))
                        .pl(px(3.))
                        .border_l_1()
                        .border_color(p.border)
                        .child(tick_label(tick, step < 1.0)),
                );
            }
            tick += step;
            count += 1;
        }
        row
    }

    /// Bouton compact (zoom, aimant, longueur fixe) : largeur à son texte,
    /// accentué quand l'option est active.
    /// Petite touche dans un bouton du découpeur, dans la couleur de son texte
    /// (lisible sur le bouton principal comme sur les autres).
    fn trim_keycap(key: &str, color: Hsla) -> Div {
        div()
            .flex_shrink_0()
            .px(px(5.))
            .rounded(px(4.))
            .border_1()
            .border_b_2()
            .border_color(color.opacity(0.35))
            .text_size(px(10.))
            .line_height(px(14.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(color.opacity(0.8))
            .whitespace_nowrap()
            .child(crate::shortcuts::display(key))
    }

    /// Segment du groupe de vue (−, +, Tout voir) : un fond commun, le
    /// segment actif en couleur, les bords extérieurs arrondis.
    #[allow(clippy::too_many_arguments)]
    fn trim_segment(
        &self,
        id: &'static str,
        label: impl Into<SharedString>,
        key: Option<&'static str>,
        action: UiAction,
        enabled: bool,
        active: bool,
        (first, last): (bool, bool),
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let text = if active { p.on_accent_container } else { p.text };
        let hover = self.hover_fill(if active { p.accent_container } else { p.highest });
        self.bare_control(id, if enabled { action } else { UiAction::Noop }, cx)
            .relative()
            .flex_shrink_0()
            .h_full()
            .min_w(px(36.))
            .px(px(12.))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(7.))
            .when(first, |segment| segment.rounded_l(px(15.)))
            .when(last, |segment| segment.rounded_r(px(15.)))
            .text_size(px(12.))
            .text_color(text)
            .when(active, |segment| segment.bg(p.accent_container))
            .when(enabled, move |segment| {
                segment.hover(move |style| style.bg(hover))
            })
            .opacity(if enabled { 1.0 } else { 0.4 })
            .child(label.into())
            .when_some(key, |segment, key| segment.child(Self::trim_keycap(key, text)))
            .child(self.record_bounds(id))
    }

    /// Option du découpeur en case à cocher : se distingue des boutons d'action.
    fn trim_toggle(
        &self,
        id: &'static str,
        label: impl Into<SharedString>,
        action: UiAction,
        enabled: bool,
        on: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let hover = p.highest;
        let tick = div()
            .size(px(16.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(4.))
            .map(|tick| {
                if on {
                    tick.bg(p.accent).child(
                        Icon::new(IconName::Check)
                            .size(px(12.))
                            .text_color(p.on_accent),
                    )
                } else {
                    tick.border_1().border_color(p.outline)
                }
            });
        self.bare_control(id, if enabled { action } else { UiAction::Noop }, cx)
            .relative()
            .flex_shrink_0()
            .h(px(30.))
            .pl(px(8.))
            .pr(px(10.))
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded(px(8.))
            .text_size(px(12.))
            .text_color(p.text)
            .when(enabled, move |toggle| toggle.hover(move |style| style.bg(hover)))
            .opacity(if enabled { 1.0 } else { 0.45 })
            .child(tick)
            .child(label.into())
            .child(self.record_bounds(id))
    }

    #[allow(clippy::too_many_arguments)]
    fn trim_button(
        &self,
        id: &'static str,
        label: impl Into<SharedString>,
        key: Option<&'static str>,
        action: UiAction,
        enabled: bool,
        tone: TrimTone,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let (background, text, hover) = match tone {
            TrimTone::Primary => (p.accent, p.on_accent, self.hover_fill(p.accent)),
            TrimTone::Danger => (p.error_container, p.error, self.hover_fill(p.error_container)),
            TrimTone::Neutral => (p.highest, p.text, p.high),
        };
        self.bare_control(id, if enabled { action } else { UiAction::Noop }, cx)
            .relative()
            .flex_1()
            .min_w_0()
            .h(px(30.))
            .px(px(8.))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(8.))
            .whitespace_nowrap()
            .rounded(px(15.))
            .text_size(px(12.))
            .bg(background)
            .text_color(text)
            .when(enabled, move |element| {
                element.hover(move |style| style.bg(hover))
            })
            .opacity(if enabled { 1.0 } else { 0.45 })
            .child(label.into())
            .when_some(key, |button, key| button.child(Self::trim_keycap(key, text)))
            .child(self.record_bounds(id))
    }

    /// Écran du mème, à gauche du nom et de la catégorie : la vidéo lue par
    /// « Lire » / « Sélection », figée au curseur le reste du temps.
    fn render_meme_screen(&self) -> Div {
        self.render_trim_screen(px(MEME_SCREEN_WIDTH), px(MEME_SCREEN_WIDTH * 9. / 16.), "board-meme-video")
    }

    /// Écran du découpeur vidéo : l'image au curseur, ou la lecture en cours.
    pub(super) fn render_trim_screen(
        &self,
        width: impl Into<Length> + Clone,
        height: Pixels,
        key: &str,
    ) -> Div {
        let mut screen = div()
            .relative()
            .flex_shrink_0()
            .w(width)
            .h(height)
            .rounded(px(8.))
            .overflow_hidden()
            .bg(gpui::black())
            .flex()
            .items_center()
            .justify_center();
        if let Some(image) = self.import_video_image.clone() {
            screen = screen.child(img(image).size_full().object_fit(ObjectFit::Contain));
        }
        screen.child(self.record_bounds(key))
    }

    /// Découpeur partagé (sons, mèmes, vidéo du chat) : une piste zoomable
    /// sous une mini-carte, le relevé où l'on tape Début et Fin, le transport
    /// et ses touches, puis le volume et « Tester » pour un son.
    pub(super) fn render_sound_trimmer(&self, busy: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let Some(trim) = &self.import_trim else {
            return div().into_any_element();
        };
        let region = trim.region();
        let playing = self.import_audition.is_some();
        let gain = self.import_gain_value(cx);
        let amber = Hsla::from(rgb(0xfbbf24));
        // Le geste suit le pointeur dans toute la zone : relâcher sous la
        // piste termine le glisser.
        let mut zone = div()
            .id("board-sound-trimmer")
            .relative()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(8.))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                this.import_trim_move(event.position, window, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.import_trim_up(window, cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.import_trim_up(window, cx)),
            );
        if self.import_trim_source.is_some() && self.import_trim_peaks.is_none() {
            match &self.import_trim_error {
                Some(error) => {
                    zone = zone.child(
                        div()
                            .relative()
                            .text_size(px(12.))
                            .text_color(p.error)
                            .child(error.clone())
                            .child(self.record_bounds("board-trim-error")),
                    );
                }
                None => zone = zone.child(self.caption(t("chat.audioDecoding"))),
            }
        }
        // Mème : une frise d'images au-dessus de la mini-carte, pour voir
        // quelle partie de la vidéo la sélection couvre.
        if let Some((key, frames)) = &self.import_trim_frames {
            if self.import_trim_source.as_deref() == Some(key.as_str()) {
                let mut strip = div()
                    .relative()
                    .w_full()
                    .h(px(40.))
                    .flex()
                    .overflow_hidden()
                    .rounded(px(6.));
                for frame in frames {
                    strip = strip.child(
                        img(frame.clone())
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .object_fit(ObjectFit::Cover),
                    );
                }
                zone = zone.child(strip.child(self.record_bounds("board-trim-frames")));
            }
        }
        zone = zone
            .child(self.trim_minimap(trim, cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(self.trim_track(trim, busy, cx))
                    .child(self.trim_ticks(trim.view())),
            );

        // Relevé : Début et Fin se tapent, la longueur, puis le curseur.
        let mut readout = div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(10.))
            .text_size(px(12.));
        if let Some((start_input, end_input)) = &self.import_trim_inputs {
            for (label, input, key) in [
                (t("gpui.trimStartLabel"), start_input, "board-trim-start-input"),
                (t("gpui.trimEndLabel"), end_input, "board-trim-end-input"),
            ] {
                readout = readout.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .text_color(p.muted)
                        .child(label)
                        .child(
                            div()
                                .relative()
                                .w(px(76.))
                                .px(px(8.))
                                .py(px(2.))
                                .rounded(px(8.))
                                .border_1()
                                .border_color(p.border)
                                .bg(p.card)
                                .text_color(p.text)
                                .child(
                                    Input::new(input)
                                        .appearance(false)
                                        .bordered(false)
                                        .disabled(busy)
                                        .text_size(px(12.)),
                                )
                                .child(self.record_bounds(key)),
                        ),
                );
            }
        }
        // Une vidéo du chat n'a pas de maximum : seule sa durée.
        let length = if self.chat_video_trimming() {
            format_time(region.length())
        } else {
            format!("{:.1} s / {} s max", region.length(), trim.max_seconds())
        };
        readout = readout
            .child(
                div()
                    .relative()
                    .text_color(if trim.limit_hit() || trim.over_limit() {
                        p.error
                    } else {
                        p.muted
                    })
                    .child(length)
                    .child(self.record_bounds("board-trim-length")),
            )
            .child(
                div()
                    .text_color(amber)
                    .child(format!("● {}", format_time(trim.cursor()))),
            );
        zone = zone.child(readout);

        let tip = |text: &'static str| {
            move |window: &mut Window, cx: &mut App| {
                gpui_component::tooltip::Tooltip::new(t(text)).build(window, cx)
            }
        };
        // Lecture et bornes sur leur propre ligne, chaque bouton avec sa touche.
        let transport = div()
            .w_full()
            .flex()
            .gap(px(8.))
            .child(
                self.trim_button(
                    "board-trim-play",
                    if playing {
                        t("gpui.trimPause")
                    } else {
                        t("gpui.trimPlay")
                    },
                    Some("space"),
                    UiAction::ImportTrimPlay,
                    !busy,
                    if playing {
                        TrimTone::Danger
                    } else {
                        TrimTone::Primary
                    },
                    cx,
                )
                .tooltip(tip("gpui.trimPlayHint")),
            )
            .child(
                self.trim_button(
                    "board-trim-fix-start",
                    t("gpui.trimSetStart"),
                    Some("i"),
                    UiAction::ImportTrimFixStart,
                    !busy,
                    TrimTone::Neutral,
                    cx,
                )
                .tooltip(tip("gpui.trimSetStartHint")),
            )
            .child(
                self.trim_button(
                    "board-trim-fix-end",
                    t("gpui.trimSetEnd"),
                    Some("o"),
                    UiAction::ImportTrimFixEnd,
                    !busy,
                    TrimTone::Neutral,
                    cx,
                )
                .tooltip(tip("gpui.trimSetEndHint")),
            );
        // Vue : un seul groupe −, +, Tout voir (case active = toute la source).
        let zoom_group = div()
            .flex_shrink_0()
            .h(px(30.))
            .flex()
            .items_center()
            .rounded(px(15.))
            .bg(p.highest)
            .child(
                self.trim_segment(
                    "board-trim-zoom-out",
                    "−",
                    None,
                    UiAction::ImportTrimZoom(-1),
                    trim.zoomed(),
                    false,
                    (true, false),
                    cx,
                )
                .tooltip(tip("gpui.trimZoomOutHint")),
            )
            .child(div().w(px(1.)).h(px(16.)).bg(p.outline_variant))
            .child(
                self.trim_segment(
                    "board-trim-zoom-in",
                    "+",
                    None,
                    UiAction::ImportTrimZoom(1),
                    true,
                    false,
                    (false, false),
                    cx,
                )
                .tooltip(tip("gpui.trimZoomInHint")),
            )
            .child(div().w(px(1.)).h(px(16.)).bg(p.outline_variant))
            .child(
                self.trim_segment(
                    "board-trim-zoom-all",
                    t("gpui.trimZoomAll"),
                    Some("0"),
                    UiAction::ImportTrimZoom(0),
                    true,
                    !trim.zoomed(),
                    (false, true),
                    cx,
                )
                .tooltip(tip("gpui.trimZoomAllHint")),
            );
        let options = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(4.))
            .child(
                self.trim_toggle(
                    "board-trim-snap",
                    t("gpui.trimSnap"),
                    UiAction::ImportTrimSnap,
                    !busy,
                    trim.snap(),
                    cx,
                )
                .tooltip(tip("gpui.trimSnapHint")),
            )
            .child(
                self.trim_toggle(
                    "board-trim-lock",
                    t("gpui.trimLock"),
                    UiAction::ImportTrimLock,
                    !busy,
                    trim.lock(),
                    cx,
                )
                .tooltip(tip("gpui.trimLockHint")),
            );
        zone = zone
            .child(transport)
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(zoom_group)
                    .child(options),
            )
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(p.muted)
                    .child(t("gpui.trimKeysHint")),
            );
        // Le volume et son essai sont propres aux sons : un mème garde
        // « Tester chez moi » au pied, qui joue l'extrait vidéo préparé.
        if !self.trim_video() {
            zone = zone
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .text_size(px(12.))
                        .child(t("soundboard.gain.label"))
                        .child(format!("{}%", gain_percent(gain))),
                )
                .child(
                    div()
                        .relative()
                        .h(px(28.))
                        .child(Slider::new(&self.edit_gain).disabled(busy))
                        .child(self.record_bounds("board-import-gain")),
                )
                .child(self.trim_button(
                    "board-trim-test",
                    t("soundboard.gain.test"),
                    None,
                    UiAction::ImportTrimTest,
                    !busy,
                    TrimTone::Neutral,
                    cx,
                ));
        }
        zone = zone.child(self.record_bounds("board-sound-trimmer"));
        zone.into_any_element()
    }

    pub(super) fn render_board_import(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(overlay) = &self.overlay else {
            return div().into_any_element();
        };
        let p = self.palette;
        let meme = matches!(overlay.kind, OverlayKind::Form(FormKind::ImportMeme));
        let busy = overlay.request.is_some();
        let draft = ImportDraft::from_value(&overlay.data["draft"]);
        if draft.mode == SourceMode::Url {
            return self.render_board_url_card(window, cx);
        }
        let prepared = draft.prepared_key.is_some();
        let error = overlay.error.clone();
        let info = overlay.data["import_preview"].clone();
        let fields: HashMap<_, _> = overlay
            .fields
            .iter()
            .map(|f| (f.key, f.input.line_state().clone()))
            .collect();
        let value = |key: &str| {
            fields
                .get(key)
                .map(|f| f.read(cx).value().to_string())
                .unwrap_or_default()
        };
        let name = value("name");
        let emoji = value("emoji");
        let start = value("start");
        let end = value("end");
        let gain = value("gain").parse::<f32>().unwrap_or(1.);
        let limit = name_limit(meme);
        let valid_range = clip_range(&start, &end, meme).is_ok();
        let inside_source = draft
            .duration
            .is_none_or(|total| clip_range(&start, &end, meme).is_ok_and(|(_, end)| end <= total + 0.1));
        // Une vraie source choisie (fichier local ou lien téléchargé) : seule
        // une origine affichée avec sa copie stagée ouvre les champs. Le mode
        // technique ne suffit plus (`File` par défaut à la réouverture).
        let source_ready = draft.origin != ImportOrigin::None && draft.source_staged.is_some();
        #[cfg(debug_assertions)]
        let can_prepare = !busy && valid_range && inside_source && source_ready;
        let can_send = !busy
            && source_ready
            && valid_range
            && inside_source
            && published_name(meme, &name).is_ok()
            && name.chars().count() <= limit
            && gain.is_finite()
            && (0. ..=3.).contains(&gain);
        let image = self.color_emoji(
            if emoji.is_empty() {
                if meme { "🎬" } else { "🔊" }
            } else {
                &emoji
            },
            20.,
            window,
        );
        let field = |key: &'static str, locked: bool| {
            div()
                .relative()
                .min_w_0()
                .px(px(10.))
                .py(px(4.))
                .rounded(px(10.))
                .border_1()
                .border_color(p.border)
                .bg(p.card)
                .child(
                    Input::new(&fields[key])
                        .appearance(false)
                        .bordered(false)
                        .disabled(busy || locked)
                        .text_size(px(13.)),
                )
                .child(self.record_bounds(&format!("board-import-{key}")))
        };
        let categories: std::collections::BTreeSet<String> = if meme {
            self.memes
                .iter()
                .map(|entry| entry.category.clone())
                .filter(|s| !s.trim().is_empty())
                .collect()
        } else {
            self.sounds
                .iter()
                .filter(|entry| entry.kind != "voice")
                .map(|entry| entry.category.clone())
                .filter(|s| !s.trim().is_empty())
                .collect()
        };
        let mut category = field("category", false);
        if !categories.is_empty() {
            let view = cx.entity().downgrade();
            category = category.pr(px(30.)).child(
                div().absolute().right(px(3.)).top(px(5.)).child(
                    Button::new("board-import-category-options")
                        .label("⌄")
                        .ghost()
                        .xsmall()
                        .size(px(24.))
                        .rounded(px(6.))
                        .disabled(busy)
                        .dropdown_menu(move |mut menu, _, _| {
                            for category in &categories {
                                let view = view.clone();
                                let category = category.clone();
                                menu = menu.item(PopupMenuItem::new(category.clone()).on_click(
                                    move |_, window, cx| {
                                        let _ = view.update(cx, |this, cx| {
                                            this.act(
                                                UiAction::BoardCategoryValue(category.clone()),
                                                window,
                                                cx,
                                            )
                                        });
                                    },
                                ));
                            }
                            menu
                        }),
                ),
            );
        }
        let origin = draft.origin;
        let has_source = source_ready;
        let source_label = match origin {
            ImportOrigin::Link => draft
                .origin_title
                .clone()
                .filter(|title| !title.trim().is_empty())
                .unwrap_or_default(),
            ImportOrigin::File => draft.source_name.clone().unwrap_or_default(),
            ImportOrigin::None => String::new(),
        };
        let source_tooltip = match origin {
            ImportOrigin::Link => {
                let url = draft.origin_url.clone().unwrap_or_default();
                if url.is_empty() {
                    source_label.clone()
                } else {
                    format!("{source_label}\n{url}")
                }
            }
            ImportOrigin::File => draft.source_name.clone().unwrap_or_default(),
            ImportOrigin::None => String::new(),
        };
        let mut modes = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(self.import_mode_button(
                "import-mode-file",
                t(if meme {
                    "memeboard.fromFile"
                } else {
                    "soundboard.modeFile"
                }),
                if busy {
                    UiAction::Noop
                } else {
                    UiAction::ImportStage("choose")
                },
                origin == ImportOrigin::File,
                !busy,
                cx,
            ))
            .child(self.import_mode_button(
                "import-mode-url",
                t(if meme {
                    "memeboard.fromLink"
                } else {
                    "soundboard.modeUrl"
                }),
                if busy {
                    UiAction::Noop
                } else {
                    UiAction::ImportMode(SourceMode::Url)
                },
                origin == ImportOrigin::Link,
                !busy,
                cx,
            ));
        if has_source && !source_label.is_empty() {
            // Titre du lien (ou nom du fichier) sur la même ligne que les deux
            // actions, comme Tauri. L'infobulle porte le titre entier et
            // l'adresse du lien — jamais le chemin de la copie cache.
            let tooltip_text = source_tooltip.clone();
            #[cfg(debug_assertions)]
            let trace = self.preview_mode.then(|| {
                (
                    self.backend.directory.clone(),
                    source_label.clone(),
                    source_tooltip.clone(),
                )
            });
            let mut label = div()
                .id("board-import-origin")
                .relative()
                .flex_1()
                .min_w_0()
                .text_size(px(12.))
                .text_color(p.muted)
                .text_ellipsis()
                .child(source_label)
                .child(self.record_bounds("board-import-origin"));
            if !tooltip_text.is_empty() {
                label = label.tooltip(move |window, cx| {
                    #[cfg(debug_assertions)]
                    if let Some((directory, title, text)) = &trace {
                        let _ = std::fs::write(
                            directory.join("preview-import-origin.json"),
                            json!({"title": title, "text": text}).to_string(),
                        );
                    }
                    gpui_component::tooltip::Tooltip::new(tooltip_text.clone()).build(window, cx)
                });
            }
            modes = modes.child(label);
        }
        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .font_family("Sion Heading")
                    .text_size(px(16.))
                    .font_weight(FontWeight::BOLD)
                    .child(t(if meme {
                        "memeboard.importTitle"
                    } else {
                        "soundboard.uploadTitle"
                    })),
            )
            .child(self.caption(t(if meme {
                "memeboard.limits"
            } else {
                "soundboard.limits"
            })))
            .child(modes);
        if has_source {
            let identity = div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(
                    div()
                        .flex()
                        .gap(px(12.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                // Le compteur suit le champ qu'il compte (il
                                // était sur la ligne « Catégorie »).
                                .child(
                                    div()
                                        .flex()
                                        .justify_between()
                                        .child(self.caption(t("gpui.ui.name_in_the_library")))
                                        .child(self.caption(format!(
                                            "{}/{}",
                                            name.chars().count(),
                                            limit
                                        ))),
                                )
                                .child(field("name", false))
                                // Le nom n'est jamais prérempli : il est
                                // obligatoire, et l'indication dit pourquoi
                                // Envoyer reste grisé.
                                .when(name.trim().is_empty(), |d| {
                                    d.child(
                                        div()
                                            .relative()
                                            .pt(px(4.))
                                            .text_size(px(11.))
                                            .text_color(p.muted)
                                            .child(t("gpui.importNameRequired"))
                                            .child(self.record_bounds("board-import-name-required")),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .flex()
                                .flex_col()
                                .gap(px(4.))
                                .child(self.caption(t(if meme {
                                    "memeboard.emoji"
                                } else {
                                    "soundboard.emoji"
                                })))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(4.))
                                        .child(
                                            self.control(
                                                "board-import-emoji",
                                                if busy {
                                                    UiAction::Noop
                                                } else {
                                                    UiAction::BoardEmoji
                                                },
                                                cx,
                                            )
                                            .relative()
                                            .w(px(38.))
                                            .h(px(36.))
                                            .rounded(px(10.))
                                            .bg(p.card)
                                            .border_1()
                                            .border_color(p.border)
                                            .child(image)
                                            .child(self.record_bounds("board-import-emoji")),
                                        )
                                        .when(!emoji.is_empty(), |d| {
                                            d.child(
                                                self.icon_control(
                                                    "board-import-emoji-clear",
                                                    IconName::X,
                                                    if busy {
                                                        UiAction::Noop
                                                    } else {
                                                        UiAction::ClearBoardEmoji
                                                    },
                                                    cx,
                                                )
                                                .relative()
                                                .size(px(22.))
                                                .p(px(2.))
                                                .tooltip(move |window, cx| {
                                                    gpui_component::tooltip::Tooltip::new(t(if meme {
                                                        "memeboard.emojiClear"
                                                    } else {
                                                        "soundboard.emojiClear"
                                                    }))
                                                    .build(window, cx)
                                                })
                                                .child(self.record_bounds("board-import-emoji-clear")),
                                            )
                                        }),
                                ),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(
                            div().child(self.caption(t("soundboard.category"))),
                        )
                        .child(category),
                );
            // Mème : l'écran vidéo à gauche, nom et catégorie à droite.
            body = body.child(if meme && self.import_trim.is_some() {
                div()
                    .flex()
                    .items_start()
                    .gap(px(16.))
                    .child(self.render_meme_screen())
                    .child(identity)
                    .into_any_element()
            } else {
                identity.into_any_element()
            });
        }
        if has_source {
            if meme && self.import_trim.is_none() {
                body = body.child(
                    div()
                        .flex()
                        .gap(px(12.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(self.caption(t("gpui.ui.start_seconds_or_mm_ss")))
                                .child(field("start", false)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(self.caption(t("gpui.ui.end_seconds_or_mm_ss")))
                                .child(field("end", false)),
                        ),
                );
            } else {
                // Le son n'a plus de champs numériques ni d'étape « Modifier
                // l'extrait » : deux pistes Tauri et le gain vivent ici.
                body = body.child(self.render_sound_trimmer(busy, cx));
            }
        }
        // L'écran du découpeur montre déjà la vidéo : la vignette du clip
        // préparé ne reste que pour le mème sans découpeur (durée inconnue).
        if has_source && prepared && meme && self.import_trim.is_none() {
            let mut preview = self.settings_card().bg(self.palette.card).gap(px(8.));
            if let Some(thumbnail) = info["thumbnail"].as_str() {
                preview = preview.child(self.watch_image(thumbnail, 512));
                if let Some(image) = self.images.get(thumbnail) {
                    let size = image.size(0);
                    let ratio = u32::from(size.width) as f32 / u32::from(size.height) as f32;
                    let available =
                        (f32::from(window.viewport_size().width) - 104.).clamp(1., 488.);
                    let width = (130. * ratio).min(available);
                    preview = preview.child(
                        div()
                            .relative()
                            .flex()
                            .items_center()
                            .justify_center()
                            .flex_shrink_0()
                            .overflow_hidden()
                            .h(px(130.))
                            .w_full()
                            .child(
                                img(image.clone())
                                    .flex_shrink_0()
                                    .w(px(width))
                                    .h(px(width / ratio))
                                    .object_fit(ObjectFit::Contain),
                            )
                            .child(self.record_bounds("board-import-thumbnail")),
                    );
                }
            }
            // Plus d'annonce « extrait prêt » : l'envoi ne s'arrête plus sur
            // une étape intermédiaire. La vignette ne sert qu'au mème, pour
            // l'aperçu local.
            body = body.child(preview);
        }
        if let Some(error) = error {
            body = body.child(div().text_size(px(12.)).text_color(p.error).child(error));
        }
        let mut footer =
            div()
                .flex()
                .flex_wrap()
                .justify_end()
                .gap(px(8.))
                .child(self.import_button(
                    "cancel-board-import",
                    t("camera.cancel"),
                    // Une publication partie ne s'annule pas : le bouton ne
                    // promet pas un geste que le réseau a déjà engagé.
                    if draft.phase == ImportPhase::Publishing {
                        UiAction::Noop
                    } else {
                        UiAction::Close
                    },
                    cx,
                ));
        if !has_source {
            // Première page Tauri : aucune action de préparation tant qu'il
            // n'y a pas de source ; le pied montre Envoyer désactivé (et
            // Tester pour un mème).
            if meme {
                footer = footer.child(self.import_button_disabled(
                    "listen-import-empty",
                    t("memeboard.test"),
                    cx,
                ));
            }
            footer = footer.child(self.import_filled_button(
                "publish-import-empty",
                t(if meme {
                    "memeboard.send"
                } else {
                    "soundboard.uploadBtn"
                }),
                UiAction::Noop,
                false,
                cx,
            ));
        } else {
            // Un seul geste : « Envoyer » prépare (si nécessaire) puis publie
            // dans le même clic, comme `handleSubmit`/`envoyer` de Tauri.
            if meme {
                // Plus de « Modifier l'extrait » : les bornes restent
                // modifiables, et les changer jette l'extrait préparé.
                // « Tester chez moi » reste au pied : prépare ou réutilise le
                // clip puis l'écoute en local, sans rien publier.
                footer = footer.child(self.import_button(
                    "listen-import",
                    t("memeboard.test"),
                    if busy {
                        UiAction::Noop
                    } else {
                        UiAction::ImportListen
                    },
                    cx,
                ));
            }
            let sending = draft.phase == ImportPhase::Publishing;
            footer = footer.child(self.import_filled_button(
                "publish-import",
                if busy {
                    if sending {
                        t("gpui.importPublishing")
                    } else {
                        t("gpui.importPreparing")
                    }
                } else {
                    t(if meme {
                        "memeboard.send"
                    } else {
                        "soundboard.uploadBtn"
                    })
                },
                UiAction::ImportPublish,
                can_send,
                cx,
            ));
            // Voie technique d'aperçu seulement : préparer sans envoyer pour
            // exercer le découpeur et l'invalidation. Jamais en production.
            #[cfg(debug_assertions)]
            if self.preview_mode {
                footer = footer.child(self.import_button(
                    "prepare-import",
                    t("gpui.importPrepare"),
                    if can_prepare {
                        UiAction::ImportStage("prepare")
                    } else {
                        UiAction::Noop
                    },
                    cx,
                ));
            }
        }
        body = body.child(footer);
        self.modal_backdrop("board-import-backdrop", rgba(0x00000080), None, cx)
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .id("board-import-dialog")
                    .relative()
                    .w(px(if meme && self.import_trim.is_some() {
                        MEME_DIALOG_WIDTH
                    } else {
                        560.
                    }))
                    .max_w(window.viewport_size().width - px(32.))
                    .max_h(window.viewport_size().height - px(32.))
                    .p(px(20.))
                    .rounded(px(16.))
                    .bg(p.high)
                    .shadow_lg()
                    .border_1()
                    .border_color(p.border)
                    .child(
                        self.with_scrollbar(
                            "board-import-content",
                            ScrollbarAxis::Vertical,
                            div()
                                .id("board-import-content")
                                .max_h(window.viewport_size().height - px(76.))
                                .overflow_y_scroll()
                                // Gouttière de la barre de défilement : elle
                                // ne recouvre plus l'emoji ni la catégorie.
                                .pr(px(12.))
                                .child(body),
                        ),
                    )
                    .child(self.record_bounds("board-import-dialog")),
            )
            .into_any_element()
    }

    /// Empreinte de la sélection visible : découpeur pour le son (source de
    /// vérité), champs texte pour le mème. `None` si la plage est invalide.
    fn current_import_fingerprint(&self, cx: &App) -> Option<String> {
        let meme = self.import_meme();
        let draft = self.import_draft();
        let (start, end) = if meme {
            clip_range(
                &self.import_field("start", cx),
                &self.import_field("end", cx),
                true,
            )
            .ok()?
        } else {
            let trim = self.import_trim.as_ref()?;
            let region = trim.region();
            clip_range(
                &trim_seconds(region.start),
                &trim_seconds(region.end),
                false,
            )
            .ok()?
        };
        Some(import_fingerprint(
            meme,
            draft.source_staged.as_deref(),
            draft.url.as_deref(),
            TimeRange { start, end },
        ))
    }

    /// Un clip préparé ne vaut que pour la source et la plage visibles : un
    /// résultat obtenu sur une autre sélection n'est jamais réutilisé.
    fn prepared_clip_matches(&self, cx: &App) -> bool {
        let draft = self.import_draft();
        let (Some(_), Some(clip)) = (draft.prepared_key.as_ref(), draft.clip_range) else {
            return false;
        };
        let prepared = import_fingerprint(
            self.import_meme(),
            draft.source_staged.as_deref(),
            draft.url.as_deref(),
            clip,
        );
        self.current_import_fingerprint(cx).as_deref() == Some(prepared.as_str())
    }

    /// Nom, gain et plage valides : les mêmes règles que Tauri avant d'envoyer.
    /// Formulaire prêt pour une préparation. Le nom n'est exigé que pour
    /// publier (`require_name`) : « Tester chez moi » écoute un mème encore
    /// sans nom.
    fn import_form_valid(&self, require_name: bool, cx: &App) -> bool {
        let meme = self.import_meme();
        let name = self.import_field("name", cx);
        if require_name
            && (published_name(meme, &name).is_err() || name.chars().count() > name_limit(meme))
        {
            return false;
        }
        let gain = self.import_field("gain", cx);
        let gain = if gain.trim().is_empty() {
            1.
        } else {
            match gain.parse::<f32>() {
                Ok(value) => value,
                Err(_) => return false,
            }
        };
        gain.is_finite()
            && (0. ..=3.).contains(&gain)
            && self.current_import_fingerprint(cx).is_some()
    }

    /// Construit et envoie une étape d'import (`choose`, `inspect-url`,
    /// `prepare`). Retourne le job retenu pour que l'appelant y corrèle son
    /// intention ; jamais deux jobs à la fois.
    pub(super) fn dispatch_import_stage(
        &mut self,
        stage: &'static str,
        intent: Option<(ImportIntent, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<u64> {
        let overlay = self.overlay.as_ref()?;
        if overlay.request.is_some() {
            return None;
        }
        let meme = matches!(overlay.kind, OverlayKind::Form(FormKind::ImportMeme));
        // Le découpeur est la source de vérité : les bornes texte sont
        // resynchronisées juste avant de construire la requête.
        if !meme {
            self.sync_import_trim_fields(window, cx);
        }
        let overlay = self.overlay.as_ref()?;
        let mut draft = ImportDraft::from_value(&overlay.data["draft"]);
        let mut fields = serde_json::Map::new();
        for field in &overlay.fields {
            fields.insert(
                field.key.into(),
                json!(field.input.value(cx).to_string()),
            );
        }
        // Une seule source part avec la requête : le mode décide, et
        // l'autre champ est explicitement vide.
        let url = fields
            .get("url")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_owned();
        match draft.mode {
            SourceMode::File => {
                fields.insert("source_staged".into(), json!(draft.source_staged));
                fields.insert("url".into(), json!(""));
            }
            SourceMode::Url => {
                fields.insert("source_staged".into(), json!(""));
                fields.insert("url".into(), json!(url.clone()));
                draft.url = (!url.is_empty()).then_some(url);
            }
        }
        fields.insert("mode".into(), json!(draft.mode.as_str()));
        fields.insert("meme".into(), json!(meme));
        fields.insert("source_duration".into(), json!(draft.duration));
        fields.insert(
            "download_start".into(),
            json!(draft
                .download_range
                .map(|range| range.start.to_string())
                .unwrap_or_default()),
        );
        fields.insert(
            "download_end".into(),
            json!(draft
                .download_range
                .map(|range| range.end.to_string())
                .unwrap_or_default()),
        );
        let board = (!overlay.room.is_empty()).then(|| overlay.room.clone());
        let id = self.next_request();
        match stage {
            "choose" => draft.phase = ImportPhase::Choosing,
            "inspect-url" => draft.phase = ImportPhase::Analyzing,
            _ => draft.phase = ImportPhase::Preparing,
        }
        draft.job = Some(id);
        draft.cancel = Some(id);
        // L'intention est écrite avant l'envoi : la réponse peut arriver dans
        // le même tour (aperçu synchrone) et doit déjà savoir quoi reprendre.
        if let Some((intent, fingerprint)) = intent {
            draft.pending = Some(ImportPending {
                intent,
                job: id,
                fingerprint,
            });
        }
        self.store_import_draft(&draft);
        if let Some(overlay) = &mut self.overlay {
            overlay.request = Some(id);
            overlay.error = None;
        }
        #[cfg(debug_assertions)]
        if self.preview_mode {
            self.preview_import(id, stage, Value::Object(fields), board, window, cx);
            cx.notify();
            return Some(id);
        }
        self.backend.dispatch(Action::MediaImport {
            id,
            stage: stage.into(),
            fields: Value::Object(fields),
            board,
        });
        Some(id)
    }

    /// Un seul clic « Envoyer » (Tauri) : réutilise le clip qui correspond à
    /// la sélection, sinon lance exactement une préparation dont la fin
    /// publie dans la même action — sans second geste ni annonce « prêt ».
    pub(super) fn send_board_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.begin_import_intent(ImportIntent::Send, window, cx);
    }

    fn begin_import_intent(
        &mut self,
        intent: ImportIntent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(overlay) = &self.overlay else { return };
        if overlay.request.is_some() || !self.import_scope_valid() {
            return;
        }
        let meme = self.import_meme();
        let draft = self.import_draft();
        if draft.origin == ImportOrigin::None || draft.source_staged.is_none() {
            return;
        }
        if !meme {
            self.sync_import_trim_fields(window, cx);
        }
        if !self.import_form_valid(intent == ImportIntent::Send, cx) {
            return;
        }
        if self.prepared_clip_matches(cx) {
            if intent == ImportIntent::Send {
                self.publish_board_import(window, cx);
            } else {
                self.play_import_preview(window, cx);
            }
            return;
        }
        let Some(fingerprint) = self.current_import_fingerprint(cx) else {
            return;
        };
        // L'intention part avec la requête : une seule préparation, dont la
        // fin reprend l'action demandée.
        let _ = self.dispatch_import_stage(
            "prepare",
            Some((intent, fingerprint)),
            window,
            cx,
        );
    }

    pub(super) fn listen_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.import_meme() {
            // Le son s'auditionne depuis la source, avant tout encodage.
            self.import_trim_play_selection(window, cx);
            return;
        }
        if !self.prepared_clip_matches(cx) {
            // Tauri « Tester chez moi » : prépare (ou réutilise) le clip puis
            // l'écoute en local. Aucune requête Matrix, aucune publication.
            self.begin_import_intent(ImportIntent::Test, window, cx);
            return;
        }
        self.play_import_preview(window, cx);
    }

    /// « Tester chez moi » : le clip préparé passe par l'overlay natif des
    /// mèmes, exactement comme le salon le verra, sans rien envoyer. La
    /// fenêtre d'ajout reste ouverte (plus de lecteur plein écran à la place).
    pub(super) fn play_import_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(overlay) = &self.overlay else { return };
        let draft = ImportDraft::from_value(&overlay.data["draft"]);
        let file = draft.prepared_key.clone().or_else(|| {
            overlay.data["import_preview"]["file"]
                .as_str()
                .map(str::to_owned)
        });
        let Some(file) = file.map(PathBuf::from) else {
            return;
        };
        let gain = overlay
            .fields
            .iter()
            .find(|f| f.key == "gain")
            .and_then(|f| f.input.value(cx).parse::<f32>().ok())
            .unwrap_or(1.);
        if !gain.is_finite() || !(0. ..=3.).contains(&gain) {
            return;
        }
        if self.preview_mode {
            self.preview_settings_action("import-listen", &file.to_string_lossy());
            return;
        }
        let _ = window;
        self.stop_import_audition("test");
        #[cfg(feature = "native-voice")]
        {
            let Some(request) = crate::meme_overlay::Requete::prendre() else {
                // Un mème occupe déjà l'écran : même consigne qu'au salon.
                self.set_error(t("gpui.ui.wait_a_few_seconds_before_playing_another_meme").into());
                cx.notify();
                return;
            };
            let volume = (gain * self.preferences.meme_volume.clamp(0., 1.)).clamp(0., 3.);
            let events = self.backend.events.clone();
            self.backend.runtime.spawn_blocking(move || {
                // `memes::play` efface le fichier qu'il a joué : il reçoit une
                // copie, le clip préparé reste là pour « Envoyer ».
                let extension = file
                    .extension()
                    .map(|extension| extension.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "mp4".into());
                let copy = file.with_file_name(format!(
                    "test-{}.{extension}",
                    uuid::Uuid::new_v4().simple()
                ));
                let played = std::fs::copy(&file, &copy)
                    .map_err(anyhow::Error::from)
                    .and_then(|_| {
                        crate::memes::play(request, copy.clone(), None, volume, || false, events.clone())
                    });
                if let Err(error) = played {
                    let _ = std::fs::remove_file(&copy);
                    let _ = events.try_send(crate::backend::Event::Failed {
                        id: None,
                        message: format!("{}: {error:#}", t("memeboard.test")),
                    });
                }
            });
        }
        #[cfg(not(feature = "native-voice"))]
        self.set_error(t("gpui.ui.this_build_does_not_include_the_voice_engine").into());
        cx.notify();
    }

    pub(super) fn publish_board_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(overlay) = &self.overlay else { return };
        if overlay.request.is_some() || !self.import_scope_valid() {
            return;
        }
        let meme = matches!(overlay.kind, OverlayKind::Form(FormKind::ImportMeme));
        if !meme {
            // Les bornes publiées sont celles du découpeur visible.
            self.sync_import_trim_fields(window, cx);
        }
        // Le clip publié doit être celui de la sélection courante : un
        // résultat périmé n'est jamais envoyé sous une autre plage.
        if !self.prepared_clip_matches(cx) {
            return;
        }
        let Some(overlay) = &self.overlay else { return };
        let mut draft = ImportDraft::from_value(&overlay.data["draft"]);
        let Some(prepared) = draft.prepared_key.clone() else {
            return;
        };
        let mut fields = serde_json::Map::new();
        for field in &overlay.fields {
            fields.insert(
                field.key.into(),
                json!(field.input.value(cx).to_string()),
            );
        }
        if !meme {
            if let Some(trim) = &self.import_trim {
                let region = trim.region();
                fields.insert("start".into(), json!(trim_seconds(region.start)));
                fields.insert("end".into(), json!(trim_seconds(region.end)));
            }
        }
        let name = fields["name"].as_str().unwrap_or_default().to_owned();
        if published_name(meme, &name).is_err() {
            return;
        }
        fields.insert("meme".into(), json!(meme));
        fields.insert("mode".into(), json!(draft.mode.as_str()));
        fields.insert("source_staged".into(), json!(draft.source_staged));
        fields.insert("url".into(), json!(draft.url));
        fields.insert("source_name".into(), json!(draft.source_name));
        fields.insert("file".into(), json!(prepared));
        fields.insert(
            "mime".into(),
            overlay.data["import_preview"]["mime"].clone(),
        );
        fields.insert(
            "thumbnail".into(),
            overlay.data["import_preview"]["thumbnail"].clone(),
        );
        fields.insert(
            "thumbnail_mime".into(),
            overlay.data["import_preview"]["thumbnail_mime"].clone(),
        );
        fields.insert(
            "board".into(),
            json!(if overlay.room.is_empty() {
                self.board.clone().unwrap_or_default()
            } else {
                overlay.room.clone()
            }),
        );
        let fields = Value::Object(fields);
        if self.preview_mode {
            let _ = std::fs::write(
                self.backend.directory.join("preview-import-publish.json"),
                fields.to_string(),
            );
            let id = self.next_request();
            draft.job = Some(id);
            draft.phase = ImportPhase::Publishing;
            self.store_import_draft(&draft);
            if let Some(overlay) = &mut self.overlay {
                overlay.request = Some(id);
            }
            let _ = std::fs::write(
                self.backend.directory.join("preview-import-published.json"),
                json!({"board": fields["board"], "meme": meme}).to_string(),
            );
            self.receive(
                Event::Completed {
                    id,
                    data: json!({"import_published": true, "board": fields["board"], "meme": meme}),
                },
                window,
                cx,
            );
            return;
        }
        draft.phase = ImportPhase::Publishing;
        self.store_import_draft(&draft);
        self.act(
            UiAction::Mutate(Mutation::PublishImport, String::new(), fields),
            window,
            cx,
        );
        if let Some(overlay) = &mut self.overlay {
            draft.job = overlay.request;
            overlay.data["draft"] = draft.value();
        }
    }

    /// Aperçu : l'installation elle-même est réseau, donc simulée. Le fichier
    /// binaire vient d'une fixture locale et remplace celui du profil, comme
    /// le ferait l'installateur géré ; l'analyse suivante utilise le vrai
    /// chemin yt-dlp/backend.
    #[cfg(debug_assertions)]
    pub(super) fn preview_import_install(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.begin_board_url(ImportPhase::Installing) else {
            return;
        };
        let source = std::env::var_os("SION_GPUI_TEST_YTDLP_INSTALL_SOURCE").map(PathBuf::from);
        let directory = self.backend.directory.clone();
        cx.spawn_in(window, async move |view, cx| {
            for percent in [15u64, 45, 75, 100] {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(120))
                    .await;
                if view
                    .update_in(cx, |this, _, cx| {
                        this.board_url_progress(id, "install", percent);
                        cx.notify();
                    })
                    .is_err()
                {
                    return;
                }
            }
            cx.background_executor()
                .timer(std::time::Duration::from_millis(150))
                .await;
            let installed = source.is_some_and(|source| {
                let folder = directory.join("bin");
                let destination = folder.join(if cfg!(windows) {
                    "yt-dlp.exe"
                } else {
                    "yt-dlp"
                });
                if std::fs::create_dir_all(&folder).is_err()
                    || std::fs::copy(&source, &destination).is_err()
                {
                    return false;
                }
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(
                        &destination,
                        std::fs::Permissions::from_mode(0o700),
                    );
                }
                true
            });
            if installed {
                crate::tools::configure_directory(&directory);
                crate::tools::set("yt-dlp", String::new());
            }
            let _ = view.update_in(cx, |this, window, cx| {
                this.board_url_result(
                    id,
                    Ok(BoardUrlOutcome::Ready { installed }),
                    window,
                    cx,
                );
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    #[cfg(debug_assertions)]
    pub(super) fn preview_import(
        &mut self,
        id: u64,
        stage: &str,
        fields: Value,
        board: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.preview_settings_action("import-stage", stage);
        let meme = fields["meme"] == true;
        let folder = self.backend.directory.join("cache/imports");
        let data = if stage == "choose" {
            #[cfg(debug_assertions)]
            if std::env::var_os("SION_GPUI_TEST_IMPORT_CANCEL").is_some() {
                // Fixture d'annulation : le sélecteur réel rend la main sans
                // source. L'interface ne doit ni changer d'origine ni peindre
                // de champs.
                self.receive(
                    Event::Completed {
                        id,
                        data: json!({ "import_cancelled": true }),
                    },
                    window,
                    cx,
                );
                return;
            }
            let replacing = fields["source_staged"]
                .as_str()
                .is_some_and(|path| !path.is_empty());
            let extension = if meme { "mp4" } else { "wav" };
            let suffix = if replacing { "-2" } else { "" };
            let staged = folder.join(format!("source-preview{suffix}.{extension}"));
            // Le découpeur a besoin d'un vrai fichier audio : la fixture peut
            // fournir une source réelle (WAV généré par le check), l'original
            // restant intact hors de la copie privée.
            // Un mème a lui aussi son découpeur : une vraie vidéo de fixture
            // (`SION_GPUI_TEST_IMPORT_VIDEO`) donne frise et enveloppe.
            let original = std::env::var_os(if meme {
                "SION_GPUI_TEST_IMPORT_VIDEO"
            } else {
                "SION_GPUI_TEST_IMPORT_AUDIO"
            })
            .map(PathBuf::from)
            .filter(|path| path.is_file());
            let (duration, source_name, source_size) = if let Some(original) = original {
                let bytes = std::fs::read(&original).unwrap_or_default();
                let _ = crate::config::private_write(&staged, &bytes);
                let probed = crate::video_loader::available()
                    .and_then(|module| module.info(&staged).ok())
                    .map(|info| info.duration_ms as f64 / 1000.0)
                    .filter(|duration| *duration > 0.0);
                (
                    probed.unwrap_or(25.),
                    if meme {
                        format!("controle{suffix}.mp4")
                    } else {
                        original
                            .file_name()
                            .map(|name| name.to_string_lossy().into_owned())
                            .unwrap_or_else(|| format!("controle.{extension}"))
                    },
                    bytes.len() as u64,
                )
            } else {
                // Une forme d'onde nulle ne prouverait rien : la fixture son
                // stage un vrai WAV court (25 s), le mème garde ses octets
                // factices (son découpeur vidéo est un autre lot).
                let bytes = if meme {
                    b"fixture".to_vec()
                } else {
                    preview_wav(25.0)
                };
                let _ = crate::config::private_write(&staged, &bytes);
                (
                    25.,
                    if meme {
                        format!("controle{suffix}.mp4")
                    } else {
                        format!("controle{suffix}.wav")
                    },
                    bytes.len() as u64,
                )
            };
            json!({"import":{
                "source_staged":staged,
                "source_name":source_name,
                "source_size":source_size,
                "source_mime":crate::imports::mime_for_extension(extension, meme),
                "duration":duration,
                "width":320,
                "height":240,
            }})
        } else if stage == "inspect-url" {
            json!({"import":{
                "url":fields["url"],
                "title":"Extrait de contrôle",
                "duration":25.,
                "origin":"link",
                "origin_url":fields["url"],
                "origin_title":"Extrait de contrôle",
            }})
        } else {
            let source_duration = fields["source_duration"].as_f64().unwrap_or(25.);
            let range = match fields["mode"].as_str() {
                Some("file") if fields["source_staged"].is_string() => clip_range(
                    fields["start"].as_str().unwrap_or_default(),
                    fields["end"].as_str().unwrap_or_default(),
                    meme,
                ),
                Some("url") if fields["url"].as_str().is_some_and(|url| !url.trim().is_empty()) => {
                    clip_range(
                        fields["start"].as_str().unwrap_or_default(),
                        fields["end"].as_str().unwrap_or_default(),
                        meme,
                    )
                }
                _ => Err(anyhow::anyhow!(t("gpui.importAmbiguousSource"))),
            }
            .and_then(|range| {
                crate::imports::validate_clip_against_source(range.0, range.1, source_duration)?;
                Ok(range)
            });
            if let Err(error) = range {
                self.receive(
                    Event::Failed {
                        id: Some(id),
                        message: error.to_string(),
                    },
                    window,
                    cx,
                );
                return;
            }
            let (start, end) = range.unwrap();
            let file = folder.join(if meme {
                "preview-clip.mp4"
            } else {
                "preview-clip.ogg"
            });
            // La fixture applique la même règle pure que l'encodeur :
            // une fenêtre complète ≤ 20 s et ≤ 1 Mio garde ses octets.
            let staged = fields["source_staged"].as_str().map(PathBuf::from);
            let source_bytes = staged
                .as_ref()
                .and_then(|path| std::fs::metadata(path).ok())
                .map(|metadata| metadata.len())
                .unwrap_or_default();
            let kept = !meme
                && staged.as_ref().is_some_and(|path| path.is_file())
                && crate::imports::is_full_window(start, end, source_duration)
                && crate::imports::keep_original(
                    true,
                    end - start,
                    source_bytes,
                    SOUND_MAX_SECONDS,
                    crate::imports::SOUND_KEEP_ORIGINAL_BYTES,
                );
            let (mime, size) = if kept {
                let bytes = std::fs::read(staged.as_ref().unwrap()).unwrap_or_default();
                let _ = crate::config::private_write(&file, &bytes);
                (
                    fields["source_mime"]
                        .as_str()
                        .filter(|mime| !mime.is_empty())
                        .unwrap_or("audio/ogg"),
                    bytes.len(),
                )
            } else {
                let _ = crate::config::private_write(&file, b"fixture");
                (if meme { "video/mp4" } else { "audio/ogg" }, 7)
            };
            let thumbnail = if meme {
                let path = file.with_file_name("preview-clip_apercu.webp");
                image::RgbaImage::from_pixel(24, 24, image::Rgba([50, 140, 210, 255]))
                    .save(&path)
                    .expect("vignette de contrôle");
                Some(path)
            } else {
                None
            };
            json!({"import_preview":{
                "file":file,
                "mime":mime,
                "duration":end-start,
                "width":320,
                "height":240,
                "size":size,
                "kept_original":kept,
                "thumbnail":thumbnail,
                "thumbnail_mime":"image/webp",
            },"import_fields":fields,"board":board})
        };
        self.receive(Event::Completed { id, data }, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::browser_panel_visible;

    #[test]
    fn the_browser_choice_gives_way_to_the_qualities_once_analysed() {
        // Sans refus d'Instagram, jamais de panneau.
        assert!(!browser_panel_visible(false, false, false));
        assert!(!browser_panel_visible(false, true, true));
        // Refus anonyme : on choisit le navigateur.
        assert!(browser_panel_visible(true, false, false));
        // Analyse réussie avec le navigateur : seules les qualités restent.
        assert!(!browser_panel_visible(true, true, false));
        // Un échec ensuite (import refusé) redonne le choix du navigateur.
        assert!(browser_panel_visible(true, true, true));
    }
}
