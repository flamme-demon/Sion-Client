//! Assistant d'accueil, ouvert une fois juste après l'inscription.
//!
//! 1. Sécurité : la clé de récupération est créée tout de suite avec le mot
//!    de passe de l'inscription (aucune nouvelle saisie), à copier ou
//!    enregistrer ; le téléphone peut se connecter par QR code.
//! 2. Profil : nom affiché et photo (éditeur de recadrage existant).
//! 3. Rejoindre : lien d'invitation, annuaire (avec demande d'accès) ou
//!    création d'un Espace.
//!
//! Le mot de passe n'est gardé en mémoire que pendant l'étape Sécurité, puis
//! effacé. En aperçu, rien ne part au réseau : chaque geste est consigné dans
//! `preview-onboarding-actions.jsonl`.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum OnboardingStep {
    Security,
    Profile,
    Join,
}

impl OnboardingStep {
    pub(super) fn id(self) -> &'static str {
        match self {
            Self::Security => "security",
            Self::Profile => "profile",
            Self::Join => "join",
        }
    }

    fn index(self) -> usize {
        match self {
            Self::Security => 0,
            Self::Profile => 1,
            Self::Join => 2,
        }
    }
}

/// Vue de l'étape Rejoindre : trois choix d'abord, puis le seul chemin
/// choisi (« Créer mon espace » ouvre directement sa fenêtre).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum JoinView {
    Menu,
    Invite,
    Discover,
}

impl JoinView {
    #[cfg(debug_assertions)]
    fn id(self) -> &'static str {
        match self {
            Self::Menu => "menu",
            Self::Invite => "invite",
            Self::Discover => "discover",
        }
    }
}

/// Mot de passe de l'inscription, écrasé dès qu'il ne sert plus.
pub(super) struct HeldPassword(String);

impl HeldPassword {
    pub(super) fn new(password: String) -> Self {
        Self(password)
    }

    fn get(&self) -> String {
        self.0.clone()
    }
}

impl Drop for HeldPassword {
    fn drop(&mut self) {
        // Au mieux : les copies déjà envoyées au backend ne sont pas
        // concernées, mais celle-ci ne traîne pas dans la mémoire libérée.
        zeroize::Zeroize::zeroize(&mut self.0);
    }
}

pub(super) struct Onboarding {
    pub step: OnboardingStep,
    password: Option<HeldPassword>,
    /// Compte créé dans le navigateur : aucun mot de passe dans Sion, le
    /// téléphone se connecte aussi par le navigateur.
    by_browser: bool,
    pub key: Option<String>,
    pub key_request: Option<u64>,
    pub key_error: Option<String>,
    /// « J'ai mis ma clé en lieu sûr ».
    pub key_confirmed: bool,
    /// « Copier » a servi : le bouton le dit jusqu'à la fin de l'étape.
    pub key_copied: bool,
    /// Fichier de clé : chemin écrit, ou l'échec à afficher.
    pub key_saved: Option<Result<String, String>>,
    /// Téléphone connecté pendant l'assistant.
    pub phone: Option<String>,
    /// Bannière posée pendant l'assistant (adresse mxc), pour l'aperçu.
    pub banner: Option<String>,
    pub name: Entity<InputState>,
    pub name_request: Option<u64>,
    pub name_error: Option<String>,
    pub join_view: JoinView,
    _subscriptions: Vec<Subscription>,
}

/// La clé se lit par groupes de quatre, comme l'affichent les autres clients.
pub(super) fn grouped_key(key: &str) -> String {
    let compact: String = key.chars().filter(|c| !c.is_whitespace()).collect();
    compact
        .chars()
        .collect::<Vec<_>>()
        .chunks(4)
        .map(|chunk| chunk.iter().collect::<String>())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Le dossier où la clé a été écrite, pour le bouton : « Enregistrée dans
/// Téléchargements ».
pub(super) fn saved_folder(path: &str) -> Option<String> {
    std::path::Path::new(path)
        .parent()?
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
}

/// Contenu du fichier de clé : la clé, et ce qu'elle permet.
pub(super) fn key_file(key: &str, user: &str) -> String {
    format!(
        "{}\n\n{}\n{}\n\n{}\n",
        t("gpui.onboarding.keyFileTitle"),
        t_args(
            "gpui.onboarding.keyFileAccount",
            &[("user", user.to_owned())]
        ),
        grouped_key(key),
        t("gpui.onboarding.keyFileHelp"),
    )
}

/// Le nom proposé : le nom affiché connu, sinon la partie locale de
/// l'identifiant (`@lea:serveur` → `lea`).
pub(super) fn suggested_name(profile: Option<&str>, user: &str) -> String {
    profile
        .map(str::trim)
        .filter(|name| !name.is_empty() && *name != user)
        .map(str::to_owned)
        .unwrap_or_else(|| sion_matrix::nom_demande(user, None))
}

impl SionApp {
    /// Ouvre l'assistant juste après une inscription réussie.
    pub(super) fn open_onboarding(
        &mut self,
        password: Option<HeldPassword>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let suggested = suggested_name(self.profile_name.as_deref(), self.user_id());
        let name = cx.new(|cx| InputState::new(window, cx).default_value(suggested));
        let subscriptions =
            vec![
                cx.subscribe_in(&name, window, |this, _, event: &InputEvent, window, cx| {
                    if matches!(
                        event,
                        InputEvent::PressEnter {
                            secondary: false,
                            ..
                        }
                    ) {
                        this.onboarding_next(window, cx);
                    }
                    cx.notify();
                }),
            ];
        self.onboarding = Some(Onboarding {
            step: OnboardingStep::Security,
            by_browser: password.is_none(),
            password,
            key: None,
            key_request: None,
            key_error: None,
            key_confirmed: false,
            key_copied: false,
            key_saved: None,
            phone: None,
            banner: None,
            name,
            name_request: None,
            name_error: None,
            join_view: JoinView::Menu,
            _subscriptions: subscriptions,
        });
        self.onboarding_create_key(cx);
        cx.notify();
    }

    /// Crée la signature croisée et la sauvegarde chiffrée, qui rendent la
    /// clé de récupération.
    pub(super) fn onboarding_create_key(
        &mut self,
        #[cfg_attr(not(debug_assertions), allow(unused_variables))] cx: &mut Context<Self>,
    ) {
        let Some(onboarding) = &mut self.onboarding else {
            return;
        };
        let password = onboarding.password.as_ref().map(HeldPassword::get);
        onboarding.key_error = None;
        #[cfg(debug_assertions)]
        if self.preview_mode {
            self.preview_onboarding_action(json!({ "action": "create-key" }));
            let fail =
                std::fs::remove_file(self.backend.directory.join("preview-onboarding-key-fail"))
                    .is_ok();
            if let Some(onboarding) = &mut self.onboarding {
                if fail {
                    onboarding.key_error = Some(t("gpui.onboarding.keyFailedPreview").to_owned());
                } else {
                    onboarding.key =
                        Some("EsTc 6Lyj Vz5G w4dM qPrL 9xBn Hs2K eTu7 Jf3W aZ8m Rc4D yNp6".into());
                }
            }
            cx.notify();
            return;
        }
        let id = self.next_request();
        if let Some(onboarding) = &mut self.onboarding {
            onboarding.key_request = Some(id);
        }
        self.backend.dispatch(Action::Mutate {
            id,
            kind: Mutation::InitializeEncryption,
            room: String::new(),
            target: String::new(),
            fields: json!({ "password": password }),
        });
    }

    /// Réponses destinées à l'assistant ; `true` si l'événement lui revenait.
    pub(super) fn onboarding_event(&mut self, event: &Event, cx: &mut Context<Self>) -> bool {
        let (id, result) = match event {
            Event::Completed { id, data } => (*id, Ok(data.clone())),
            Event::Failed {
                id: Some(id),
                message,
            } => (*id, Err(message.clone())),
            Event::PhoneConnected { name } => {
                if let Some(onboarding) = &mut self.onboarding {
                    onboarding.phone = Some(name.clone());
                }
                return false;
            }
            _ => return false,
        };
        let Some(onboarding) = &mut self.onboarding else {
            return false;
        };
        if onboarding.key_request == Some(id) {
            onboarding.key_request = None;
            match result {
                Ok(data) => match data["key"].as_str() {
                    Some(key) => onboarding.key = Some(key.to_owned()),
                    None => onboarding.key_error = Some(t("gpui.onboarding.keyMissing").to_owned()),
                },
                Err(message) => onboarding.key_error = Some(message),
            }
            cx.notify();
            return true;
        }
        if onboarding.name_request == Some(id) {
            onboarding.name_request = None;
            match result {
                Ok(_) => {
                    let name = onboarding.name.read(cx).value().trim().to_owned();
                    onboarding.step = OnboardingStep::Join;
                    self.profile_name = Some(name);
                }
                Err(message) => onboarding.name_error = Some(message),
            }
            cx.notify();
            return true;
        }
        false
    }

    pub(super) fn onboarding_next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(onboarding) = &mut self.onboarding else {
            return;
        };
        match onboarding.step {
            OnboardingStep::Security => {
                let ready = onboarding.key_confirmed
                    || (onboarding.key.is_none() && onboarding.key_error.is_some());
                if !ready || onboarding.key_request.is_some() {
                    return;
                }
                // Le mot de passe ne sert plus : clé faite, téléphone proposé.
                onboarding.password = None;
                onboarding.step = OnboardingStep::Profile;
                #[cfg(debug_assertions)]
                self.preview_onboarding_action(json!({ "action": "step", "step": "profile" }));
            }
            OnboardingStep::Profile => {
                if onboarding.name_request.is_some() {
                    return;
                }
                let name = onboarding.name.read(cx).value().trim().to_owned();
                onboarding.name_error = None;
                let changed =
                    !name.is_empty() && self.profile_name.as_deref() != Some(name.as_str());
                if !changed {
                    if let Some(onboarding) = &mut self.onboarding {
                        onboarding.step = OnboardingStep::Join;
                    }
                } else {
                    #[cfg(debug_assertions)]
                    if self.preview_mode {
                        self.preview_onboarding_action(json!({ "action": "name", "name": name }));
                        self.profile_name = Some(name);
                        if let Some(onboarding) = &mut self.onboarding {
                            onboarding.step = OnboardingStep::Join;
                        }
                        self.directory_ensure(window, cx);
                        cx.notify();
                        return;
                    }
                    let id = self.next_request();
                    if let Some(onboarding) = &mut self.onboarding {
                        onboarding.name_request = Some(id);
                    }
                    self.backend.dispatch(Action::Mutate {
                        id,
                        kind: Mutation::ProfileName,
                        room: String::new(),
                        target: String::new(),
                        fields: json!({ "name": name }),
                    });
                }
                self.directory_ensure(window, cx);
            }
            OnboardingStep::Join => self.onboarding_finish(window, cx),
        }
        cx.notify();
    }

    pub(super) fn onboarding_back(&mut self, cx: &mut Context<Self>) {
        if let Some(onboarding) = &mut self.onboarding {
            // D'un chemin de Rejoindre, on revient d'abord aux trois choix.
            // La sécurité est faite (le mot de passe est effacé) : on ne
            // revient pas en arrière au-delà du profil.
            if onboarding.step == OnboardingStep::Join && onboarding.join_view != JoinView::Menu {
                onboarding.join_view = JoinView::Menu;
            } else if onboarding.step == OnboardingStep::Join && onboarding.name_request.is_none() {
                onboarding.step = OnboardingStep::Profile;
            }
        }
        cx.notify();
    }

    /// Ouvre un chemin de Rejoindre ; le champ d'invitation prend le focus.
    fn onboarding_join_view(&mut self, view: JoinView, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(debug_assertions)]
        self.preview_onboarding_action(json!({ "action": "join-view", "view": view.id() }));
        if let Some(onboarding) = &mut self.onboarding {
            onboarding.join_view = view;
        }
        self.directory_ensure(window, cx);
        if view == JoinView::Invite {
            if let Some(address) = self.directory.as_ref().map(|d| d.address.clone()) {
                address.update(cx, |input, cx| input.focus(window, cx));
            }
        }
        cx.notify();
    }

    pub(super) fn onboarding_finish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(debug_assertions)]
        self.preview_onboarding_action(json!({ "action": "finish" }));
        self.onboarding = None;
        self.notice = Some((t("gpui.onboarding.welcomeNotice").into(), Instant::now()));
        // Un lien d'invitation reçu avant l'inscription attendait la fin de
        // l'assistant.
        self.open_pending_link(window, cx);
        cx.notify();
    }

    /// QR du téléphone avec le mot de passe de l'inscription : la fenêtre du
    /// code s'ouvre directement, l'assistant revient quand elle se ferme.
    fn onboarding_phone(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(password) = self
            .onboarding
            .as_ref()
            .and_then(|o| o.password.as_ref())
            .map(HeldPassword::get)
        else {
            return;
        };
        self.open_form(FormKind::LoginQr, String::new(), window, cx);
        if let Some(overlay) = &mut self.overlay {
            overlay.fields.clear();
        }
        // Sans champ de mot de passe, rien ne prend le focus : Échap doit
        // pourtant refermer la fenêtre du code.
        self.focus.focus(window, cx);
        self.login_qr_password = Some(password.clone());
        self.login_qr_connected = None;
        #[cfg(debug_assertions)]
        self.preview_onboarding_action(json!({ "action": "phone" }));
        if self.preview_mode {
            self.preview_login_qr(window, cx);
            return;
        }
        let id = self.next_request();
        if let Some(overlay) = &mut self.overlay {
            overlay.request = Some(id);
            overlay.error = None;
        }
        self.backend.dispatch(Action::LoginQr { id, password });
    }

    /// « Enregistrer dans un fichier » : dialogue natif sur le runtime du
    /// backend (comme l'export des transcriptions), issue par canal.
    fn onboarding_save_key(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.onboarding.as_ref().and_then(|o| o.key.clone()) else {
            return;
        };
        let document = key_file(&key, self.user_id());
        let forced_path =
            std::env::var_os("SION_GPUI_TEST_EXPORT_PATH").map(std::path::PathBuf::from);
        let name = t("gpui.onboarding.keyFileName").to_owned();
        let (written_tx, written_rx) = tokio::sync::oneshot::channel();
        self.backend.runtime.spawn(async move {
            let written: Option<Result<std::path::PathBuf, String>> =
                if let Some(path) = forced_path {
                    Some(
                        std::fs::write(&path, document.as_bytes())
                            .map(|()| path)
                            .map_err(|e| e.to_string()),
                    )
                } else {
                    rfd::AsyncFileDialog::new()
                        .set_file_name(&name)
                        .add_filter("Texte", &["txt"])
                        .save_file()
                        .await
                        .map(|file| {
                            let path = file.path().to_path_buf();
                            std::fs::write(&path, document.as_bytes())
                                .map(|()| path)
                                .map_err(|e| e.to_string())
                        })
                };
            let _ = written_tx.send(written);
        });
        cx.spawn(async move |view, cx| {
            let Ok(Some(result)) = written_rx.await else {
                return;
            };
            let _ = view.update(cx, |this, cx| {
                if let Some(onboarding) = &mut this.onboarding {
                    onboarding.key_saved = Some(
                        result
                            .map(|path| path.display().to_string())
                            .map_err(|error| error),
                    );
                }
                cx.notify();
            });
        })
        .detach();
    }

    #[cfg(debug_assertions)]
    fn preview_onboarding_action(&self, payload: Value) {
        use std::io::Write;
        if !self.preview_mode {
            return;
        }
        if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(
            self.backend
                .directory
                .join("preview-onboarding-actions.jsonl"),
        ) {
            let _ = writeln!(file, "{payload}");
        }
    }

    #[cfg(debug_assertions)]
    pub(super) fn onboarding_status(&self, cx: &App) -> Value {
        let Some(onboarding) = &self.onboarding else {
            return Value::Null;
        };
        json!({
            "step": onboarding.step.id(),
            "password_held": onboarding.password.is_some(),
            "key": onboarding.key.is_some(),
            "key_busy": onboarding.key_request.is_some(),
            "key_error": onboarding.key_error,
            "key_confirmed": onboarding.key_confirmed,
            "key_copied": onboarding.key_copied,
            "key_saved": match &onboarding.key_saved {
                Some(Ok(path)) => json!({ "ok": path }),
                Some(Err(error)) => json!({ "error": error }),
                None => Value::Null,
            },
            "phone": onboarding.phone,
            "banner": onboarding.banner,
            "banner_busy": self.banner_uploading,
            "name": onboarding.name.read(cx).value().to_string(),
            "name_busy": onboarding.name_request.is_some(),
            "name_error": onboarding.name_error,
            "join_view": onboarding.join_view.id(),
            "hidden": self.onboarding_hidden(),
        })
    }

    /// Masqué tant que la fenêtre du QR téléphone est ouverte par-dessus.
    pub(super) fn onboarding_hidden(&self) -> bool {
        self.overlay
            .as_ref()
            .is_some_and(|overlay| matches!(overlay.kind, OverlayKind::Form(FormKind::LoginQr)))
    }

    fn onboarding_button(
        &self,
        id: &str,
        label: impl Into<SharedString>,
        primary: bool,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let filled = primary && enabled;
        let hover = if !enabled {
            if filled { p.accent } else { p.high }
        } else if filled {
            self.hover_fill(p.accent)
        } else {
            p.highest
        };
        self.bare_control(SharedString::from(id.to_owned()), UiAction::Noop, cx)
            .relative()
            .flex_shrink_0()
            .px(px(16.))
            .py(px(8.))
            .rounded(px(12.))
            .text_size(px(13.))
            .font_weight(FontWeight::SEMIBOLD)
            .bg(if filled { p.accent } else { p.high })
            .hover(move |style| style.bg(hover))
            .text_color(if filled { p.on_accent } else { p.text })
            .when(!filled, |d| d.border_1().border_color(p.outline_variant))
            .when(!enabled, |d| d.opacity(0.55).cursor_default())
            .child(label.into())
            .child(self.record_bounds(id))
    }

    pub(super) fn render_onboarding(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.onboarding_hidden() {
            return div().into_any_element();
        }
        let p = self.palette;
        let Some(onboarding) = &self.onboarding else {
            return div().into_any_element();
        };
        let step = onboarding.step;
        let viewport = window.viewport_size();
        let titles = [
            t("gpui.onboarding.stepSecurity"),
            t("gpui.onboarding.stepProfile"),
            t("gpui.onboarding.stepJoin"),
        ];
        let mut steps = div().flex().items_center().gap(px(8.));
        for (index, title) in titles.iter().enumerate() {
            let done = index < step.index();
            let current = index == step.index();
            if index > 0 {
                steps = steps.child(div().w(px(24.)).h(px(1.)).bg(p.outline_variant));
            }
            steps = steps.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        div()
                            .size(px(20.))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(11.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .bg(if current || done { p.accent } else { p.high })
                            .text_color(if current || done {
                                p.on_accent
                            } else {
                                p.muted
                            })
                            .child(if done {
                                "✓".to_owned()
                            } else {
                                (index + 1).to_string()
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(if current { p.text } else { p.muted })
                            .when(current, |d| d.font_weight(FontWeight::SEMIBOLD))
                            .child(title.to_string()),
                    ),
            );
        }
        let (body, footer) = match step {
            OnboardingStep::Security => self.render_onboarding_security(cx),
            OnboardingStep::Profile => self.render_onboarding_profile(cx),
            OnboardingStep::Join => self.render_onboarding_join(window, cx),
        };
        let card = div()
            .id("onboarding-card")
            .relative()
            .w(px(600.))
            .max_w(viewport.width - px(32.))
            .max_h(viewport.height - px(48.))
            .flex()
            .flex_col()
            .rounded(px(20.))
            .border_1()
            .border_color(p.outline_variant)
            .bg(p.surface)
            .shadow_lg()
            .occlude()
            .child(self.record_bounds("onboarding-card"))
            .child(
                div()
                    .flex_shrink_0()
                    .px(px(24.))
                    .pt(px(20.))
                    .pb(px(14.))
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .border_b_1()
                    .border_color(p.outline_variant)
                    .child(
                        div()
                            .font_family("Sion Heading")
                            .text_size(px(18.))
                            .font_weight(FontWeight::BOLD)
                            .child(t("gpui.onboarding.title")),
                    )
                    .child(steps),
            )
            .child(
                // La sonde de la zone défilante est posée à côté d'elle, pas
                // dedans : elle ne rallonge pas ce qui défile.
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id("onboarding-scroll")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .px(px(24.))
                            .py(px(16.))
                            .child(div().relative().child(body).child(
                                self.record_bounds(&format!("onboarding-step-{}", step.id())),
                            )),
                    )
                    .child(self.record_bounds("onboarding-scroll")),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .px(px(24.))
                    .py(px(14.))
                    .border_t_1()
                    .border_color(p.outline_variant)
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(8.))
                    .child(footer),
            );
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(hsla(0., 0., 0., 0.55))
            .occlude()
            .child(card)
            .into_any_element()
    }

    /// Titre d'une étape, comme la question de Rejoindre.
    fn onboarding_title(&self, text: impl Into<SharedString>) -> Div {
        div()
            .font_family("Sion Heading")
            .text_size(px(17.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(self.palette.text)
            .child(text.into())
    }

    /// Petit bouton cerclé (Copier, Enregistrer, photo, bannière) : l'icône
    /// devient une coche verte une fois le geste fait.
    fn onboarding_outlined(
        &self,
        id: &'static str,
        icon: IconName,
        done: bool,
        label: String,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        self.bare_control(id, UiAction::Noop, cx)
            .relative()
            .h(px(34.))
            .px(px(12.))
            .gap(px(6.))
            .border_1()
            .border_color(p.outline_variant)
            .hover(move |style| style.bg(p.high))
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(p.text)
            .child(
                div()
                    .flex()
                    .text_color(if done { p.green } else { p.muted })
                    .child(Icon::new(if done { IconName::Check } else { icon }).size(px(15.))),
            )
            .child(
                div()
                    .max_w(px(280.))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(label),
            )
            .child(self.record_bounds(id))
    }

    fn render_onboarding_security(&mut self, cx: &mut Context<Self>) -> (AnyElement, AnyElement) {
        let p = self.palette;
        let onboarding = self.onboarding.as_ref().expect("assistant ouvert");
        let key = onboarding.key.clone();
        let busy = onboarding.key_request.is_some();
        let error = onboarding.key_error.clone();
        let confirmed = onboarding.key_confirmed;
        let copied = onboarding.key_copied;
        let saved = onboarding.key_saved.clone();
        let phone = onboarding.phone.clone();
        let by_browser = onboarding.by_browser;
        let mut body = div().flex().flex_col().gap(px(16.)).child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(self.onboarding_title(t("gpui.onboarding.securityTitle")))
                .child(
                    div()
                        .text_size(px(13.))
                        .line_height(relative(1.5))
                        .text_color(p.muted)
                        .child(t("gpui.onboarding.securityHelp")),
                ),
        );
        // Un seul bloc : la clé, puis ce qu'on en fait.
        let mut key_box = div()
            .relative()
            .p(px(16.))
            .rounded(px(14.))
            .bg(p.card)
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(self.record_bounds("onboarding-key-box"));
        let key_shown = !busy && error.is_none() && key.is_some();
        if busy {
            key_box = key_box.child(self.caption(t("gpui.onboarding.keyCreating")));
        } else if let Some(error) = &error {
            key_box = key_box
                .child(
                    div()
                        .relative()
                        .text_size(px(12.))
                        .text_color(p.error)
                        .child(t_args(
                            "gpui.onboarding.keyFailed",
                            &[("error", error.clone())],
                        ))
                        .child(self.record_bounds("onboarding-key-error")),
                )
                .child(
                    div().flex().gap(px(8.)).child(
                        self.onboarding_button(
                            "onboarding-key-retry",
                            t("gpui.onboarding.retry"),
                            false,
                            true,
                            cx,
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.onboarding_create_key(cx))),
                    ),
                )
                .child(self.caption(t("gpui.onboarding.keyLater")));
        } else if let Some(key) = &key {
            let copy = key.clone();
            // Deux lignes de six groupes : la clé se lit d'un coup d'œil.
            let grouped = grouped_key(key);
            let groups: Vec<&str> = grouped.split(' ').collect();
            let mut lines = div()
                .relative()
                .flex()
                .flex_col()
                .gap(px(4.))
                .font_family("Sion Mono")
                .text_size(px(15.))
                .line_height(px(24.))
                .text_color(p.text);
            for row in groups.chunks(6) {
                lines = lines.child(
                    div()
                        .flex()
                        .gap(px(18.))
                        .children(row.iter().map(|group| div().child(group.to_string()))),
                );
            }
            lines = lines.child(self.record_bounds("onboarding-key"));
            let file_saved = matches!(saved, Some(Ok(_)));
            let save_label = match &saved {
                Some(Ok(path)) => match saved_folder(path) {
                    Some(folder) => t_args("gpui.onboarding.keySavedIn", &[("folder", folder)]),
                    None => t("gpui.onboarding.keySavedDone").to_owned(),
                },
                _ => t("gpui.onboarding.keySave").to_owned(),
            };
            key_box = key_box.child(lines).child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(
                        self.onboarding_outlined(
                            "onboarding-key-copy",
                            IconName::Copy,
                            copied,
                            if copied {
                                t("gpui.onboarding.keyCopied")
                            } else {
                                t("gpui.onboarding.keyCopy")
                            }
                            .to_owned(),
                            cx,
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.act(UiAction::Copy(copy.clone()), window, cx);
                            #[cfg(debug_assertions)]
                            this.preview_onboarding_action(json!({ "action": "copy-key" }));
                            if let Some(onboarding) = &mut this.onboarding {
                                onboarding.key_copied = true;
                            }
                            cx.notify();
                        })),
                    )
                    .child(
                        self.onboarding_outlined(
                            "onboarding-key-save",
                            IconName::Download,
                            file_saved,
                            save_label,
                            cx,
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.onboarding_save_key(cx))),
                    ),
            );
            if let Some(Err(error)) = &saved {
                key_box = key_box.child(
                    div()
                        .relative()
                        .text_size(px(12.))
                        .text_color(p.error)
                        .child(error.clone())
                        .child(self.record_bounds("onboarding-key-feedback")),
                );
            }
        }
        body = body.child(key_box);
        if key_shown {
            body = body.child(
                self.bare_control("onboarding-key-confirm", UiAction::Noop, cx)
                    .relative()
                    .justify_start()
                    .gap(px(10.))
                    .text_size(px(13.))
                    .text_color(p.text)
                    .child(
                        div()
                            .size(px(16.))
                            .rounded(px(4.))
                            .border_1()
                            .border_color(if confirmed { p.accent } else { p.outline })
                            .bg(if confirmed { p.accent } else { p.surface })
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(p.on_accent)
                            .when(confirmed, |d| {
                                d.child(Icon::new(IconName::Check).size(px(11.)))
                            }),
                    )
                    .child(t("gpui.onboarding.keyConfirm"))
                    .child(self.record_bounds("onboarding-key-confirm"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(onboarding) = &mut this.onboarding {
                            onboarding.key_confirmed = !onboarding.key_confirmed;
                        }
                        cx.notify();
                    })),
            );
        }
        // Téléphone : facultatif, une ligne sous un filet plutôt qu'une carte.
        let mut phone_text = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(
                div()
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t("gpui.onboarding.phoneTitle")),
            );
        phone_text = match &phone {
            Some(name) => phone_text.child(
                div()
                    .relative()
                    .text_size(px(12.))
                    .text_color(p.green)
                    .child(t_args(
                        "gpui.onboarding.phoneConnected",
                        &[("name", name.clone())],
                    ))
                    .child(self.record_bounds("onboarding-phone-done")),
            ),
            None => phone_text.child(
                div()
                    .text_size(px(12.))
                    .text_color(p.muted)
                    .child(if by_browser {
                        let server = admin_menu::own_server(self.user_id()).unwrap_or_default();
                        t_args("entry.phoneByBrowser", &[("server", server)])
                    } else {
                        t("gpui.onboarding.phoneHelp").to_owned()
                    }),
            ),
        };
        let mut phone_row = div()
            .relative()
            .mt(px(4.))
            .pt(px(16.))
            .border_t_1()
            .border_color(p.outline_variant.opacity(0.6))
            .flex()
            .items_center()
            .gap(px(12.))
            .child(self.record_bounds("onboarding-phone-row"))
            .child(
                div()
                    .size(px(36.))
                    .flex_shrink_0()
                    .rounded(px(11.))
                    .bg(p.high)
                    .text_color(p.muted)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Icon::new(IconName::Smartphone).size(px(18.))),
            )
            .child(phone_text);
        if phone.is_none() && !by_browser {
            phone_row = phone_row.child(
                self.bare_control("onboarding-phone", UiAction::Noop, cx)
                    .relative()
                    .h(px(32.))
                    .px(px(12.))
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.accent)
                    .hover(move |style| style.bg(p.accent.opacity(0.12)))
                    .child(t("gpui.onboarding.phoneAction"))
                    .child(self.record_bounds("onboarding-phone"))
                    .on_click(cx.listener(|this, _, window, cx| this.onboarding_phone(window, cx))),
            );
        }
        body = body.child(phone_row);
        let ready = confirmed || (key.is_none() && error.is_some() && !busy);
        let footer = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .when(!ready, |d| {
                d.child(self.caption(t("gpui.onboarding.keyRequired")))
            })
            .child(
                self.onboarding_button(
                    "onboarding-next",
                    if key.is_none() && error.is_some() {
                        t("gpui.onboarding.continueWithoutKey")
                    } else {
                        t("gpui.onboarding.continue")
                    },
                    true,
                    ready,
                    cx,
                )
                .on_click(cx.listener(|this, _, window, cx| this.onboarding_next(window, cx))),
            );
        (body.into_any_element(), footer.into_any_element())
    }

    /// Profil : photo, bannière et nom à gauche ; à droite, l'aperçu de ce
    /// que les autres verront (la carte qui s'ouvre sur ton nom, puis un
    /// message), qui suit chaque changement.
    fn render_onboarding_profile(&mut self, cx: &mut Context<Self>) -> (AnyElement, AnyElement) {
        let p = self.palette;
        let onboarding = self.onboarding.as_ref().expect("assistant ouvert");
        let input = onboarding.name.clone();
        let busy = onboarding.name_request.is_some();
        let error = onboarding.name_error.clone();
        let banner = onboarding.banner.clone();
        let name = input.read(cx).value().trim().to_owned();
        let shown = if name.is_empty() {
            self.user_id().to_owned()
        } else {
            name
        };
        let avatar_url = self.profile_avatar.clone();
        let avatar_busy = self.avatar_uploading;
        let banner_busy = self.banner_uploading;

        // Colonne de gauche : ce qu'on règle.
        let photo = div()
            .flex()
            .items_center()
            .gap(px(14.))
            .child(
                self.bare_control("onboarding-avatar-tile", UiAction::Avatar, cx)
                    .relative()
                    .rounded_full()
                    .when(avatar_busy, |d| d.opacity(0.5))
                    .hover(|style| style.opacity(0.85))
                    .child(self.avatar_tile(avatar_url.as_deref(), &shown, 64., true))
                    .child(self.record_bounds("onboarding-avatar-tile")),
            )
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(px(4.))
                    .child(
                        self.onboarding_outlined(
                            "onboarding-avatar",
                            IconName::Camera,
                            false,
                            if avatar_url.is_some() {
                                t("gpui.onboarding.avatarChange")
                            } else {
                                t("gpui.onboarding.avatarPick")
                            }
                            .to_owned(),
                            cx,
                        )
                        .when(avatar_busy, |d| d.opacity(0.5))
                        .on_click(cx.listener(|this, _, window, cx| {
                            #[cfg(debug_assertions)]
                            this.preview_onboarding_action(json!({ "action": "avatar" }));
                            this.act(UiAction::Avatar, window, cx);
                        })),
                    )
                    .child(self.caption(t("gpui.onboarding.avatarHelp"))),
            );
        let remove = banner.is_some();
        let banner_action = div()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(4.))
            .child(
                self.onboarding_outlined(
                    "onboarding-banner",
                    IconName::Image,
                    false,
                    if remove {
                        t("gpui.onboarding.bannerRemove")
                    } else {
                        t("gpui.onboarding.bannerPick")
                    }
                    .to_owned(),
                    cx,
                )
                .when(banner_busy, |d| d.opacity(0.5))
                .on_click(cx.listener(move |this, _, window, cx| {
                    #[cfg(debug_assertions)]
                    this.preview_onboarding_action(json!({
                        "action": if remove { "banner-remove" } else { "banner" }
                    }));
                    this.act(UiAction::ProfileBanner(remove), window, cx);
                })),
            )
            .child(self.caption(t("gpui.onboarding.bannerHelp")));
        let mut settings = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(photo)
            .child(banner_action)
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(self.caption(t("settings.displayName")))
                    .child(Input::new(&input))
                    .child(self.record_bounds("onboarding-name")),
            );
        if let Some(error) = error {
            settings = settings.child(
                div()
                    .relative()
                    .text_size(px(12.))
                    .text_color(p.error)
                    .child(error)
                    .child(self.record_bounds("onboarding-name-error")),
            );
        }

        // Colonne de droite : l'aperçu. Le bandeau garde le 3:1 exact de la
        // carte membre ; vide, c'est un emplacement qui ouvre le sélecteur.
        let mut slot = self
            .bare_control("onboarding-banner-slot", UiAction::ProfileBanner(false), cx)
            .relative()
            .w_full()
            .rounded(px(8.))
            .overflow_hidden()
            .when(banner_busy, |d| d.opacity(0.5))
            .child(self.record_bounds("onboarding-banner-slot"));
        slot.style().aspect_ratio = Some(3.);
        if let Some(url) = banner.as_deref() {
            slot = slot.child(self.watch_image(url, 512));
            if let Some(image) = self.images.get(url).cloned() {
                slot = slot.child(
                    img(image)
                        .absolute()
                        .inset_0()
                        .size_full()
                        .object_fit(ObjectFit::Cover),
                );
            }
            slot = slot.child(self.record_bounds("onboarding-banner-image"));
        } else {
            slot = slot
                .gap(px(6.))
                .border_1()
                .border_dashed()
                .border_color(p.outline)
                .text_size(px(11.))
                .hover(move |style| style.border_color(p.muted).text_color(p.text))
                .child(Icon::new(IconName::Plus).size(px(14.)))
                .child(t("gpui.onboarding.bannerSlot"));
        }
        let name_line = |size: f32| {
            div()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_size(px(size))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text)
                .child(shown.clone())
        };
        let preview = div()
            .relative()
            .flex_1()
            .min_w_0()
            .p(px(14.))
            .rounded(px(14.))
            .bg(p.card)
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(self.record_bounds("onboarding-preview"))
            .child(
                div()
                    .text_size(px(11.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.muted)
                    .child(t("gpui.onboarding.previewTitle").to_uppercase()),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(slot)
                    .child(
                        div()
                            .px(px(2.))
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(self.avatar_tile(avatar_url.as_deref(), &shown, 24., true))
                            .child(name_line(12.).flex_1()),
                    ),
            )
            .child(div().h(px(1.)).bg(p.outline_variant.opacity(0.6)))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(10.))
                    .child(self.avatar_tile(avatar_url.as_deref(), &shown, 32., true))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(name_line(13.))
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .text_size(px(11.))
                                            .text_color(p.muted)
                                            .child(
                                                chrono::Local::now().format("%H:%M").to_string(),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .text_color(p.muted)
                                    .child(t("gpui.onboarding.previewMessage")),
                            ),
                    ),
            );

        let body = div()
            .flex()
            .flex_col()
            .gap(px(18.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(self.onboarding_title(t("gpui.onboarding.profileTitle")))
                    .child(
                        div()
                            .text_size(px(13.))
                            .line_height(relative(1.5))
                            .text_color(p.muted)
                            .child(t("gpui.onboarding.profileHelp")),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(20.))
                    .child(settings)
                    .child(preview),
            );
        let footer = div().flex().items_center().gap(px(8.)).child(
            self.onboarding_button(
                "onboarding-next",
                if busy {
                    t("gpui.onboarding.saving")
                } else {
                    t("gpui.onboarding.continue")
                },
                true,
                !busy,
                cx,
            )
            .on_click(cx.listener(|this, _, window, cx| this.onboarding_next(window, cx))),
        );
        (body.into_any_element(), footer.into_any_element())
    }

    /// Une tuile des trois choix : pastille d'icône teintée, titre, phrase
    /// d'aide et chevron.
    fn onboarding_choice(
        &self,
        id: &str,
        icon: IconName,
        tint: Hsla,
        title: String,
        help: String,
    ) -> Stateful<Div> {
        let p = self.palette;
        div()
            .id(SharedString::from(id.to_owned()))
            .relative()
            .w_full()
            .flex()
            .items_center()
            .gap(px(14.))
            .p(px(16.))
            .rounded(px(16.))
            .border_1()
            .border_color(p.high)
            .bg(p.card)
            .cursor_pointer()
            .hover(move |style| style.bg(p.high).border_color(p.outline_variant))
            .child(
                div()
                    .size(px(44.))
                    .flex_shrink_0()
                    .rounded(px(13.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(Hsla { a: 0.2, ..tint })
                    .text_color(tint)
                    .child(Icon::new(icon).size(px(20.))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .child(title),
                    )
                    .child(div().text_size(px(12.)).text_color(p.muted).child(help)),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_color(p.muted)
                    .child(Icon::new(IconName::ChevronRight).size(px(18.))),
            )
            .child(self.record_bounds(id))
    }

    fn render_onboarding_join(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (AnyElement, AnyElement) {
        let p = self.palette;
        let view = self
            .onboarding
            .as_ref()
            .map(|onboarding| onboarding.join_view)
            .unwrap_or(JoinView::Menu);
        let title = |text: &str| self.onboarding_title(text.to_owned());
        let body = if view == JoinView::Menu {
            let own = directory::server_of(self.user_id()).to_owned();
            div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(title(t("gpui.onboarding.joinQuestion")).mb(px(4.)))
                .child(
                    self.onboarding_choice(
                        "onboarding-choice-invite",
                        IconName::Link,
                        p.accent,
                        t("gpui.onboarding.choiceInviteTitle").to_owned(),
                        t("gpui.onboarding.choiceInviteHelp").to_owned(),
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.onboarding_join_view(JoinView::Invite, window, cx);
                    })),
                )
                .child(
                    self.onboarding_choice(
                        "onboarding-choice-discover",
                        IconName::Search,
                        p.green,
                        t("gpui.onboarding.choiceDiscoverTitle").to_owned(),
                        t_args(
                            "gpui.onboarding.choiceDiscoverHelp",
                            &[("server", if own.is_empty() { "Matrix".into() } else { own })],
                        ),
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.onboarding_join_view(JoinView::Discover, window, cx);
                    })),
                )
                .child(
                    self.onboarding_choice(
                        "onboarding-choice-create",
                        IconName::Plus,
                        p.orange,
                        t("gpui.onboarding.createTitle").to_owned(),
                        t("gpui.onboarding.choiceCreateHelp").to_owned(),
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        #[cfg(debug_assertions)]
                        this.preview_onboarding_action(json!({ "action": "create-space" }));
                        this.open_add_space(window, cx);
                        this.add_space_tab(true, window, cx);
                    })),
                )
                .child(
                    div()
                        .mt(px(8.))
                        .text_center()
                        .text_size(px(12.))
                        .text_color(p.muted)
                        .child(t("gpui.onboarding.joinLater")),
                )
        } else {
            let back = div()
                .id("onboarding-join-menu")
                .relative()
                .flex()
                .items_center()
                .gap(px(6.))
                .h(px(28.))
                .pr(px(6.))
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.muted)
                .cursor_pointer()
                .hover(move |style| style.text_color(p.text))
                .child(Icon::new(IconName::ChevronLeft).size(px(16.)))
                .child(t("gpui.onboarding.allOptions"))
                .child(self.record_bounds("onboarding-join-menu"))
                .on_click(cx.listener(|this, _, _, cx| this.onboarding_back(cx)));
            let content = if view == JoinView::Invite {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(title(t("gpui.onboarding.inviteTitle")))
                    .child(self.caption(t("gpui.onboarding.inviteLabel")))
                    .child(self.render_directory_address(window, cx))
            } else {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(title(t("gpui.onboarding.choiceDiscoverTitle")))
                    .child(self.render_directory_browser(
                        directory::DirectoryHost::Onboarding,
                        window,
                        cx,
                    ))
            };
            div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(div().flex().child(back))
                .child(content)
        };
        let footer = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                self.onboarding_button(
                    "onboarding-back",
                    t("gpui.onboarding.back"),
                    false,
                    true,
                    cx,
                )
                .on_click(cx.listener(|this, _, _, cx| this.onboarding_back(cx))),
            )
            .child(
                self.onboarding_button(
                    "onboarding-finish",
                    t("gpui.onboarding.finish"),
                    true,
                    true,
                    cx,
                )
                .on_click(cx.listener(|this, _, window, cx| this.onboarding_finish(window, cx))),
            );
        (body.into_any_element(), footer.into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::{grouped_key, saved_folder, suggested_name};

    #[test]
    fn la_cle_se_lit_par_groupes_de_quatre() {
        assert_eq!(grouped_key("EsTc6LyjVz5G"), "EsTc 6Lyj Vz5G");
        assert_eq!(grouped_key("EsTc 6Lyj  Vz5G w"), "EsTc 6Lyj Vz5G w");
    }

    #[test]
    fn le_bouton_nomme_le_dossier_de_la_cle() {
        assert_eq!(
            saved_folder("/home/lea/Téléchargements/sion-cle.txt").as_deref(),
            Some("Téléchargements")
        );
        assert_eq!(saved_folder("sion-cle.txt"), None);
        assert_eq!(saved_folder("/sion-cle.txt"), None);
    }

    #[test]
    fn le_nom_propose_vient_du_profil_ou_de_l_identifiant() {
        assert_eq!(suggested_name(Some("Léa"), "@lea:sion.test"), "Léa");
        assert_eq!(suggested_name(None, "@lea:sion.test"), "lea");
        assert_eq!(
            suggested_name(Some("@lea:sion.test"), "@lea:sion.test"),
            "lea"
        );
        assert_eq!(suggested_name(Some("  "), "@lea:sion.test"), "lea");
    }
}
