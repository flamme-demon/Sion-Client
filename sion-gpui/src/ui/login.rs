//! Connexion et inscription, d'après la maquette B : un écran partagé (la
//! marque et le serveur à gauche, le formulaire à droite) et une inscription
//! guidée en trois étapes — Invitation (serveur et token), Ton compte (nom,
//! identifiant, mot de passe), Validation (un admin accepte le compte).
//!
//! La troisième étape sert aussi d'écran d'attente : un compte suspendu à
//! l'inscription (validation par un admin, comme `isSuspended` côté Tauri) y
//! reste tant qu'il n'est pas accepté, même après un redémarrage.
use super::*;

/// Régime d'inscription déduit des étapes annoncées par le serveur.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Regime {
    /// Une suite d'étapes sans token suffit.
    Open,
    /// Toutes les suites que Sion sait mener demandent un token.
    Token,
    /// Le serveur refuse les nouveaux comptes.
    Closed,
    /// Les suites demandent une étape que Sion ne mène pas (e-mail, captcha,
    /// conditions d'utilisation).
    Unsupported,
}

impl Regime {
    /// Étapes que `CoeurMatrix::inscrire` sait franchir sans autre saisie,
    /// en plus du token. Le choix de la suite est commun avec Android
    /// (`sion_matrix::mode_inscription`).
    const KNOWN: [&'static str; 1] = [sion_matrix::ETAPE_FACTICE];

    pub(super) fn from_flows(flows: &Value, disabled: bool) -> Self {
        match sion_matrix::mode_inscription(flows, disabled, &Self::KNOWN).regime {
            sion_matrix::RegimeInscription::Libre => Self::Open,
            sion_matrix::RegimeInscription::Jeton => Self::Token,
            sion_matrix::RegimeInscription::Fermee => Self::Closed,
            sion_matrix::RegimeInscription::NonPrise => Self::Unsupported,
        }
    }

    #[cfg(debug_assertions)]
    fn id(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Token => "token",
            Self::Closed => "closed",
            Self::Unsupported => "unsupported",
        }
    }
}

/// Ce que l'on sait du serveur saisi.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Probe {
    Unreachable,
    Ready {
        software: Option<String>,
        regime: Regime,
    },
}

impl Probe {
    pub(super) fn from_sonde(sonde: Option<&sion_matrix::SondeServeur>) -> Self {
        match sonde {
            Some(sonde) if sonde.joignable => Self::Ready {
                software: sonde.logiciel.clone(),
                regime: Regime::from_flows(&sonde.etapes.flows, sonde.etapes.disabled),
            },
            _ => Self::Unreachable,
        }
    }

    fn regime(&self) -> Option<Regime> {
        match self {
            Self::Ready { regime, .. } => Some(*regime),
            Self::Unreachable => None,
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(super) enum Step {
    #[default]
    Invitation,
    Account,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(super) enum TokenCheck {
    #[default]
    Idle,
    Checking,
    Invalid,
}

/// Compte créé en attente de validation par un admin.
pub(super) struct Pending {
    /// Compte créé à l'instant (« C'est envoyé ») ou retrouvé à la
    /// connexion (« Ton compte attend sa validation »).
    fresh: bool,
    checking: bool,
    /// Heure de la dernière vérification terminée (ms).
    checked_at: Option<i64>,
    error: Option<String>,
}

pub(super) struct LoginState {
    pub step: Step,
    /// Champ du serveur ouvert dans le volet de gauche (« Changer »).
    pub server_edit: bool,
    /// Serveur sondé (ou en attente de sonde) et son résultat ; `None`
    /// pendant la sonde.
    probe_target: Option<String>,
    pub probe: Option<Probe>,
    probe_generation: u64,
    pub token_check: TokenCheck,
    pub display_name: Entity<InputState>,
    pub confirm: Entity<InputState>,
    /// Un envoi a été tenté : les champs vides sont signalés.
    tried: bool,
    pub pending: Option<Pending>,
    pending_generation: u64,
    /// Le compte vient d'être créé : l'écran attend de savoir s'il est
    /// suspendu avant d'ouvrir l'espace.
    pub awaiting_check: bool,
    /// La suspension a été lue pour cette session (une seule fois, comme
    /// Tauri à la connexion et à la reprise).
    suspension_checked: bool,
    /// Assistant d'accueil (mot de passe et nom choisi) gardé jusqu'à la
    /// validation du compte.
    held_onboarding: Option<onboarding::HeldPassword>,
    held_name: Option<String>,
    /// Invitation reçue par lien : serveur et token pré-remplis. Elle ne
    /// vaut que tant que le champ du serveur la désigne encore.
    pub invitation: Option<sion_matrix::Invitation>,
    /// Invitation reçue pendant la reprise de la session : on ne sait pas
    /// encore si un compte est ouvert sur cet appareil.
    deferred_invitation: Option<sion_matrix::Invitation>,
}

impl LoginState {
    pub(super) fn new(window: &mut Window, cx: &mut Context<SionApp>) -> Self {
        let display_name = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t("gpui.login.displayNamePlaceholder"))
        });
        let confirm = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("gpui.login.confirmPlaceholder"))
                .masked(true)
        });
        Self {
            step: Step::Invitation,
            server_edit: false,
            probe_target: None,
            probe: None,
            probe_generation: 0,
            token_check: TokenCheck::Idle,
            display_name,
            confirm,
            tried: false,
            pending: None,
            pending_generation: 0,
            awaiting_check: false,
            suspension_checked: false,
            held_onboarding: None,
            held_name: None,
            invitation: None,
            deferred_invitation: None,
        }
    }

    /// L'écran de connexion reste affiché malgré une session ouverte : compte
    /// en attente, ou verdict de suspension attendu après l'inscription.
    pub(super) fn holds_screen(&self) -> bool {
        self.pending.is_some() || self.awaiting_check
    }

    /// Session fermée : rien de l'attente ne survit.
    pub(super) fn reset_session(&mut self) {
        self.pending = None;
        self.pending_generation += 1;
        self.awaiting_check = false;
        self.suspension_checked = false;
        self.held_onboarding = None;
        self.held_name = None;
    }

    #[cfg(debug_assertions)]
    pub(super) fn status(&self) -> Value {
        json!({
            "step": if self.pending.is_some() { "approval" } else {
                match self.step { Step::Invitation => "invitation", Step::Account => "account" }
            },
            "server_edit": self.server_edit,
            "probe_target": self.probe_target,
            "probe": match &self.probe {
                None => json!(null),
                Some(Probe::Unreachable) => json!("unreachable"),
                Some(Probe::Ready { regime, .. }) => json!(regime.id()),
            },
            "software": match &self.probe { Some(Probe::Ready { software, .. }) => json!(software), _ => json!(null) },
            "token_check": match self.token_check {
                TokenCheck::Idle => "idle",
                TokenCheck::Checking => "checking",
                TokenCheck::Invalid => "invalid",
            },
            "tried": self.tried,
            "pending": self.pending.is_some(),
            "pending_fresh": self.pending.as_ref().is_some_and(|p| p.fresh),
            "pending_checking": self.pending.as_ref().is_some_and(|p| p.checking),
            "pending_checked": self.pending.as_ref().is_some_and(|p| p.checked_at.is_some()),
            "pending_error": self.pending.as_ref().and_then(|p| p.error.clone()),
            "awaiting_check": self.awaiting_check,
            "suspension_checked": self.suspension_checked,
            "held_name": self.held_name,
            "invitation": self.invitation.as_ref().map(|invitation| json!({
                "server": invitation.serveur,
                "space": invitation.espace,
                "expire": invitation.expire,
            })),
        })
    }
}

/// Partie locale demandée : « @Hugo:sion.test » → « hugo ».
pub(super) fn localpart(input: &str) -> String {
    input
        .trim()
        .trim_start_matches('@')
        .split(':')
        .next()
        .unwrap_or_default()
        .to_lowercase()
}

/// Caractères permis dans un identifiant Matrix (partie locale).
pub(super) fn valid_localpart(localpart: &str) -> bool {
    !localpart.is_empty()
        && localpart
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "._=-/+".contains(c))
}

/// Refus du serveur à l'inscription : le code Matrix devient une phrase
/// (textes partagés avec Android). Un autre message reste tel quel.
pub(super) fn auth_error_text(message: String) -> String {
    let code = message
        .split(|c: char| !(c.is_ascii_uppercase() || c == '_'))
        .find(|mot| mot.starts_with("M_") && mot.len() > 2);
    let cle = match code {
        Some("M_USER_IN_USE") => "auth.errorUsernameExists",
        Some("M_INVALID_USERNAME") => "auth.errorInvalidUsername",
        Some("M_INVALID_TOKEN") => "auth.errorInvalidToken",
        Some("M_EXCLUSIVE") => "auth.errorExclusive",
        Some("M_WEAK_PASSWORD") => "auth.errorWeakPassword",
        _ => return message,
    };
    t(cle).to_owned()
}

/// Nom du serveur tel qu'on le montre : sans schéma ni barre finale.
pub(super) fn server_label(raw: &str) -> String {
    raw.trim()
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_end_matches('/')
        .to_owned()
}

/// Échéance d'une invitation, en jour et mois (« 25 déc. »).
pub(super) fn invitation_date(seconds: i64) -> Option<String> {
    use chrono::Datelike;
    let date = chrono::DateTime::from_timestamp(seconds, 0)?.with_timezone(&chrono::Local);
    let month = t("gpui.shortMonths").split('|').nth(date.month0() as usize)?.to_owned();
    Some(t_args("gpui.login.invitationDate", &[("day", date.day().to_string()), ("month", month)]))
}

impl SionApp {
    /// Champs du formulaire vus par le harnais (aperçu) : partie locale
    /// retenue et cohérence des mots de passe.
    #[cfg(debug_assertions)]
    pub(super) fn login_fields_status(&self, cx: &App) -> Value {
        let handle = localpart(&self.username.read(cx).value());
        let password = self.password.read(cx).value().to_string();
        let confirm = self.login.confirm.read(cx).value().to_string();
        json!({
            "server": self.login_server(cx),
            "localpart": handle,
            "valid": valid_localpart(&handle),
            "password_set": !password.is_empty(),
            "passwords_match": password == confirm,
            "display_name": self.login.display_name.read(cx).value().to_string(),
            "user": self.compte.as_ref().map(|(user, _)| user.clone()),
        })
    }

    fn login_server(&self, cx: &App) -> String {
        server_label(&self.server.read(cx).value())
    }

    /// Invitation encore désignée par le champ du serveur.
    fn current_invitation(&self, cx: &App) -> Option<&sion_matrix::Invitation> {
        let server = self.login_server(cx);
        self.login
            .invitation
            .as_ref()
            .filter(|invitation| invitation.serveur.eq_ignore_ascii_case(&server))
    }

    /// La reprise de la session est terminée : l'invitation reçue entre-temps
    /// est ouverte, ou signalée si un compte est déjà ouvert.
    pub(super) fn open_deferred_invitation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.restoring
            && let Some(invitation) = self.login.deferred_invitation.take()
        {
            self.open_invitation(invitation, window, cx);
        }
    }

    /// Lien d'invitation reçu : l'inscription s'ouvre, serveur et token
    /// remplis. Une session déjà ouverte n'est pas quittée pour autant :
    /// le lien est fait pour quelqu'un d'autre.
    pub(super) fn open_invitation(
        &mut self,
        invitation: sion_matrix::Invitation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.restoring {
            self.login.deferred_invitation = Some(invitation);
            return;
        }
        if self.compte().is_some() || self.session_ouverte || self.login.holds_screen() {
            self.set_error(t_args("gpui.links.invitationSignedIn", &[("server", invitation.serveur)]));
            cx.notify();
            return;
        }
        if self.login_busy {
            return;
        }
        log::info!("[Sion][inscription] invitation reçue pour {}", invitation.serveur);
        self.register = true;
        self.login.step = Step::Invitation;
        self.login.token_check = TokenCheck::Idle;
        self.login.tried = false;
        self.login.server_edit = false;
        self.error = None;
        let (server, token) = (invitation.serveur.clone(), invitation.jeton.clone());
        self.server.update(cx, |input, cx| input.set_value(server, window, cx));
        self.registration_token.update(cx, |input, cx| input.set_value(token, window, cx));
        self.login.invitation = Some(invitation);
        self.ensure_server_probe(cx);
        cx.notify();
    }

    /// Sonde le serveur saisi, une fois la frappe posée (450 ms) : le volet
    /// et l'étape Invitation disent s'il répond et s'il accepte des comptes.
    fn ensure_server_probe(&mut self, cx: &mut Context<Self>) {
        let server = self.login_server(cx);
        if self.login.probe_target.as_deref() == Some(server.as_str()) {
            return;
        }
        self.login.probe_target = Some(server.clone());
        self.login.probe = None;
        self.login.token_check = TokenCheck::Idle;
        self.login.probe_generation += 1;
        let generation = self.login.probe_generation;
        if server.is_empty() {
            self.login.probe = Some(Probe::Unreachable);
            return;
        }
        cx.spawn(async move |view, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(450))
                .await;
            let _ = view.update(cx, |this, #[cfg_attr(not(debug_assertions), allow(unused_variables))] cx| {
                if this.login.probe_generation != generation {
                    return;
                }
                #[cfg(debug_assertions)]
                if this.preview_mode {
                    this.login.probe = Some(preview_probe(&server));
                    cx.notify();
                    return;
                }
                this.backend.dispatch(Action::ProbeServer(server));
            });
        })
        .detach();
    }

    /// Événements de la connexion ; `true` si l'événement est traité.
    pub(super) fn login_event(
        &mut self,
        event: &Event,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match event {
            Event::ServerProbe { server, probe } => {
                if self.login.probe_target.as_deref() == Some(server.as_str()) {
                    self.login.probe = Some(Probe::from_sonde(probe.as_ref()));
                }
            }
            Event::RegistrationToken { server, token, valid } => {
                let current = self.registration_token.read(cx).value().trim().to_owned();
                if self.login.token_check != TokenCheck::Checking
                    || self.login.probe_target.as_deref() != Some(server.as_str())
                    || &current != token
                {
                    return true;
                }
                self.token_verdict(valid.clone(), window, cx);
            }
            Event::Suspended(result) => self.suspension_verdict(result.clone(), window, cx),
            _ => return false,
        }
        cx.notify();
        true
    }

    fn token_verdict(&mut self, valid: Result<bool, String>, window: &mut Window, cx: &mut Context<Self>) {
        match valid {
            Ok(false) => self.login.token_check = TokenCheck::Invalid,
            // `Err` : le serveur ne sait pas vérifier un token à part ;
            // l'inscription tranchera.
            Ok(true) | Err(_) => {
                if let Err(error) = &valid {
                    log::info!("[Sion][inscription] token non vérifiable à l'avance : {error}");
                }
                self.login.token_check = TokenCheck::Idle;
                self.login.step = Step::Account;
                self.login.tried = false;
                self.username.update(cx, |input, cx| input.focus(window, cx));
            }
        }
    }

    /// Session ouverte (connexion, inscription ou reprise). Le compte peut
    /// attendre la validation d'un admin : on le lit une fois par session.
    pub(super) fn login_connected(
        &mut self,
        onboarding: Option<onboarding::HeldPassword>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.login.suspension_checked {
            if let Some(password) = onboarding {
                self.open_onboarding(password, window, cx);
            }
            return;
        }
        self.login.suspension_checked = true;
        if self.register {
            // Inscription : l'espace attend le verdict, l'assistant d'accueil
            // attend la validation du compte.
            self.login.awaiting_check = true;
            self.login.held_onboarding = onboarding;
            self.keep_invitation_space();
        } else if let Some(password) = onboarding {
            self.open_onboarding(password, window, cx);
        }
        self.request_suspension_check(window, cx);
    }

    /// Compte créé par une invitation qui mène à un espace : l'espace
    /// devient le lien en attente, ouvert (rejoint, ou demandé) une fois le
    /// compte validé. Un admin l'y a peut-être déjà fait entrer.
    fn keep_invitation_space(&mut self) {
        let Some(invitation) = &self.login.invitation else {
            return;
        };
        let (Some(space), Some(server)) = (&invitation.espace, admin_menu::own_server(self.user_id())) else {
            return;
        };
        if !invitation.serveur.eq_ignore_ascii_case(&server) {
            return;
        }
        let link = admin_menu::space_address(space, &server);
        self.incoming_links.pending = Some(incoming_links::PendingLink {
            link,
            received_at: chrono::Utc::now().timestamp_millis(),
        });
        self.incoming_links.save(&self.backend.directory);
        log::info!("[Sion][inscription] espace de l'invitation gardé pour après la validation");
    }

    fn request_suspension_check(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(debug_assertions)]
        if self.preview_mode {
            // Aperçu : le compte reste en attente tant que le harnais n'a pas
            // posé `preview-login-approved` dans le profil.
            let approved = self.backend.directory.join("preview-login-approved").exists();
            self.suspension_verdict(Ok(!approved), window, cx);
            return;
        }
        let _ = window;
        self.backend.dispatch(Action::CheckSuspended);
        cx.notify();
    }

    fn suspension_verdict(&mut self, result: Result<bool, String>, window: &mut Window, cx: &mut Context<Self>) {
        let now = chrono::Utc::now().timestamp_millis();
        match result {
            Ok(true) => {
                let fresh = std::mem::take(&mut self.login.awaiting_check);
                self.register = false;
                self.login_busy = false;
                match &mut self.login.pending {
                    Some(pending) => {
                        pending.checking = false;
                        pending.checked_at = Some(now);
                        pending.error = None;
                    }
                    None => {
                        self.login.pending = Some(Pending {
                            fresh,
                            checking: false,
                            checked_at: None,
                            error: None,
                        });
                        self.schedule_pending_checks(window, cx);
                    }
                }
            }
            Err(error) if self.login.pending.is_some() => {
                if let Some(pending) = &mut self.login.pending {
                    pending.checking = false;
                    pending.error = Some(error);
                }
            }
            // Validé, ou verdict illisible juste après l'inscription : on
            // entre (Tauri fait de même, `catch(() => false)`).
            verdict => {
                if let Err(error) = &verdict {
                    log::warn!("[Sion][inscription] suspension illisible : {error}");
                }
                self.login.pending = None;
                self.login.pending_generation += 1;
                self.login.awaiting_check = false;
                self.register = false;
                self.login_busy = false;
                if let Some(password) = self.login.held_onboarding.take() {
                    self.open_onboarding(password, window, cx);
                    if let (Some(name), Some(onboarding)) =
                        (self.login.held_name.take(), &self.onboarding)
                    {
                        onboarding
                            .name
                            .update(cx, |input, cx| input.set_value(name, window, cx));
                    }
                }
                // Compte accepté : un lien d'invitation reçu avant peut s'ouvrir
                // (après l'assistant d'accueil s'il s'ouvre).
                self.open_pending_link(window, cx);
            }
        }
        cx.notify();
    }

    /// Revérifie l'attente chaque minute, tant que l'écran d'attente reste.
    fn schedule_pending_checks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.login.pending_generation += 1;
        let generation = self.login.pending_generation;
        cx.spawn_in(window, async move |view, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(60))
                    .await;
                let alive = view
                    .update_in(cx, |this, window, cx| {
                        if this.login.pending_generation != generation {
                            return false;
                        }
                        let idle = this.login.pending.as_ref().is_some_and(|p| !p.checking);
                        if idle {
                            if let Some(pending) = &mut this.login.pending {
                                pending.checking = true;
                            }
                            this.request_suspension_check(window, cx);
                        }
                        true
                    })
                    .unwrap_or(false);
                if !alive {
                    break;
                }
            }
        })
        .detach();
    }

    pub(super) fn login_action(&mut self, action: &UiAction, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match action {
            UiAction::LoginTab(register) => {
                if self.login_busy {
                    return true;
                }
                self.register = *register;
                self.login.step = Step::Invitation;
                self.login.token_check = TokenCheck::Idle;
                self.login.tried = false;
                self.login.server_edit = false;
                self.error = None;
            }
            UiAction::LoginServerEdit => {
                self.login.server_edit = !self.login.server_edit;
                if self.login.server_edit {
                    self.server.update(cx, |input, cx| input.focus(window, cx));
                } else {
                    self.focus.focus(window, cx);
                }
            }
            UiAction::RegisterBack => {
                if self.login_busy || self.login.awaiting_check {
                    return true;
                }
                self.login.step = Step::Invitation;
                self.login.tried = false;
                self.error = None;
            }
            UiAction::RegisterNext => self.register_next(window, cx),
            UiAction::PendingCheck => {
                let Some(pending) = &mut self.login.pending else {
                    return true;
                };
                if pending.checking {
                    return true;
                }
                pending.checking = true;
                pending.error = None;
                self.request_suspension_check(window, cx);
            }
            UiAction::PendingLogout => {
                self.login.reset_session();
                self.register = false;
                #[cfg(debug_assertions)]
                if self.preview_mode {
                    self.connection = EtatConnexion::Deconnecte;
                    self.compte = None;
                    cx.notify();
                    return true;
                }
                self.reset_admin();
                self.backend.dispatch(Action::Logout);
            }
            _ => return false,
        }
        cx.notify();
        true
    }

    fn register_next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.login_busy || self.login.awaiting_check {
            return;
        }
        match self.login.step {
            Step::Invitation => {
                let Some(regime) = self.login.probe.as_ref().and_then(Probe::regime) else {
                    return;
                };
                match regime {
                    Regime::Open => {
                        self.login.step = Step::Account;
                        self.login.tried = false;
                        self.username.update(cx, |input, cx| input.focus(window, cx));
                    }
                    Regime::Token => {
                        let token = self.registration_token.read(cx).value().trim().to_owned();
                        if token.is_empty() || self.login.token_check == TokenCheck::Checking {
                            self.login.tried = true;
                            return;
                        }
                        let server = self.login_server(cx);
                        self.login.token_check = TokenCheck::Checking;
                        #[cfg(debug_assertions)]
                        if self.preview_mode {
                            // Aperçu : « invalide » est refusé, tout autre
                            // token est accepté.
                            self.token_verdict(Ok(token != "invalide"), window, cx);
                            return;
                        }
                        self.backend
                            .dispatch(Action::CheckRegistrationToken { server, token });
                    }
                    Regime::Closed | Regime::Unsupported => {}
                }
            }
            Step::Account => self.submit_registration(window, cx),
        }
    }

    fn submit_registration(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let username = localpart(&self.username.read(cx).value());
        let password = self.password.read(cx).value().to_string();
        let confirm = self.login.confirm.read(cx).value().to_string();
        self.login.tried = true;
        if !valid_localpart(&username) || password.is_empty() || confirm != password {
            return;
        }
        let Some(regime) = self.login.probe.as_ref().and_then(Probe::regime) else {
            return;
        };
        let token = self.registration_token.read(cx).value().trim().to_owned();
        let token = (regime == Regime::Token && !token.is_empty()).then_some(token);
        let name = self.login.display_name.read(cx).value().trim().to_owned();
        self.login.held_name = (!name.is_empty()).then_some(name);
        let server = self.server.read(cx).value().trim().to_owned();
        self.preferences.server = server.clone();
        self.persist();
        self.error = None;
        #[cfg(debug_assertions)]
        if self.preview_mode {
            // Aperçu : compte créé sur le serveur fictif, sans réseau.
            self.connection = EtatConnexion::Connecte {
                utilisateur: format!("@{username}:{}", server_label(&server)),
                appareil: "APERCU".into(),
            };
            self.compte = Some((format!("@{username}:{}", server_label(&server)), "APERCU".into()));
            self.login_connected(None, window, cx);
            return;
        }
        let _ = window;
        self.login_busy = true;
        // L'assistant d'accueil (clé de récupération) s'ouvrira avec ce mot
        // de passe, une fois le compte accepté.
        self.pending_onboarding = Some(onboarding::HeldPassword::new(password.clone()));
        self.backend.dispatch(Action::Login {
            server,
            username,
            password,
            token,
            register: true,
        });
    }

    pub(super) fn render_login(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.ensure_server_probe(cx);
        let wide = f32::from(window.viewport_size().width) >= 820.;
        if self.register || self.login.holds_screen() {
            self.render_register(wide, cx)
        } else {
            self.render_sign_in(wide, cx)
        }
    }

    fn login_brand(&self) -> Div {
        let p = self.palette;
        div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(
                div()
                    .size(px(40.))
                    .rounded(px(13.))
                    .bg(p.accent)
                    .text_color(p.on_accent)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(20.))
                    .font_weight(FontWeight::BOLD)
                    .child("S"),
            )
            .child(
                div()
                    .font_family("Sion Heading")
                    .text_size(px(17.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Sion"),
            )
    }

    fn login_aside(&self, width: f32) -> Div {
        let p = self.palette;
        div()
            .relative()
            .w(px(width))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(28.))
            .p(px(40.))
            .bg(p.surface.blend(p.accent.opacity(0.08)))
            .child(self.record_bounds("login-aside"))
            .child(self.login_brand())
    }

    fn login_label(&self, label: &str) -> Div {
        div()
            .text_size(px(12.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(self.palette.muted)
            .child(label.to_owned())
    }

    fn login_hint(&self, text: impl Into<SharedString>, error: bool) -> Div {
        let p = self.palette;
        div()
            .text_size(px(11.))
            .line_height(relative(1.45))
            .text_color(if error { p.error } else { p.outline })
            .child(text.into())
    }

    fn login_field(&self, key: &str, label: Div, input: impl IntoElement, hint: Option<Div>) -> Div {
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(label)
            .child(div().relative().child(input).child(self.record_bounds(key)))
            .children(hint)
    }

    /// Bouton plein en pilule ; inactif, il ne réagit plus et s'estompe.
    fn login_primary(
        &self,
        id: &str,
        label: &str,
        action: UiAction,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let base = if enabled {
            self.filled_control(SharedString::from(id.to_owned()), action, cx)
        } else {
            div()
                .id(SharedString::from(id.to_owned()))
                .flex()
                .items_center()
                .justify_center()
                .bg(p.accent)
                .text_color(p.on_accent)
                .opacity(0.5)
        };
        base.relative()
            .h(px(46.))
            .px(px(26.))
            .rounded_full()
            .text_size(px(14.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(label.to_owned())
            .child(self.record_bounds(id))
            .into_any_element()
    }

    fn login_secondary(&self, id: &str, label: &str, action: UiAction, outlined: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        self.control(SharedString::from(id.to_owned()), action, cx)
            .relative()
            .h(px(44.))
            .px(px(20.))
            .rounded_full()
            .text_size(px(14.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(p.text)
            .when(outlined, |d| d.border_1().border_color(p.outline_variant))
            .child(label.to_owned())
            .child(self.record_bounds(id))
            .into_any_element()
    }

    fn login_link(&self, id: &str, label: &str, action: UiAction, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        self.bare_control(SharedString::from(id.to_owned()), action, cx)
            .relative()
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(p.accent)
            .hover(|s| s.underline())
            .child(label.to_owned())
            .child(self.record_bounds(id))
            .into_any_element()
    }

    /// Pastille d'état du serveur : point coloré et libellé.
    fn login_server_state(&self) -> (Hsla, String) {
        let p = self.palette;
        match &self.login.probe {
            None => (p.outline, t("gpui.login.probing").to_owned()),
            Some(Probe::Unreachable) => (p.error, t("gpui.login.unreachable").to_owned()),
            Some(Probe::Ready { software, .. }) => (
                p.green,
                match software {
                    Some(software) => t_args("gpui.login.reachableSoftware", &[("software", software.clone())]),
                    None => t("gpui.login.reachable").to_owned(),
                },
            ),
        }
    }

    fn render_sign_in(&mut self, wide: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let server = self.login_server(cx);
        let busy = self.login_busy || self.restoring;
        let tabs = self.login_tabs(false, cx);
        let mut form = div()
            .relative()
            .w_full()
            .max_w(px(400.))
            .flex()
            .flex_col()
            .gap(px(18.))
            .child(tabs)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .font_family("Sion Heading")
                            .text_size(px(24.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(t("gpui.ui.welcome_back")),
                    )
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(p.outline)
                            .child(t_args("gpui.login.signInHint", &[("server", server.clone())])),
                    ),
            );
        if !wide {
            // Fenêtre étroite : pas de volet, le serveur se change ici.
            form = form.child(self.login_field(
                "login-server-input",
                self.login_label(t("gpui.login.server")),
                Input::new(&self.server).large(),
                Some(self.login_server_hint()),
            ));
        }
        form = form
            .child(self.login_field(
                "login-username",
                self.login_label(t("gpui.login.username")),
                Input::new(&self.username).large(),
                None,
            ))
            .child(self.login_field(
                "login-password",
                self.login_label(t("gpui.login.password")),
                Input::new(&self.password).large().mask_toggle(),
                None,
            ))
            .child(
                div().pt(px(4.)).flex().flex_col().child(self.login_primary(
                    "login",
                    if busy { t("gpui.ui.signing_in") } else { t("gpui.login.signIn") },
                    UiAction::Login,
                    !busy,
                    cx,
                )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .text_size(px(12.))
                    .text_color(p.outline)
                    .child(t_args("gpui.login.newHere", &[("server", server)]))
                    .child(self.login_link(
                        "registration",
                        t("gpui.ui.create_an_account"),
                        UiAction::LoginTab(true),
                        cx,
                    )),
            )
            .child(self.record_bounds("login-form"));
        let main = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .justify_center()
            .items_center()
            .px(px(if wide { 64. } else { 28. }))
            .py(px(32.))
            .child(if wide {
                form
            } else {
                div().w_full().max_w(px(400.)).flex().flex_col().gap(px(28.)).child(self.login_brand()).child(form)
            });
        let mut screen = div().id("login-screen").size_full().flex().overflow_hidden();
        if wide {
            screen = screen.child(self.render_sign_in_aside(cx));
        }
        screen.child(main).into_any_element()
    }

    fn render_sign_in_aside(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let feature = |icon: IconName, text: &str| {
            div()
                .flex()
                .items_start()
                .gap(px(12.))
                .child(div().pt(px(1.)).child(Icon::new(icon).size(px(16.)).text_color(p.accent)))
                .child(div().flex_1().min_w_0().child(text.to_owned()))
        };
        let (dot, state) = self.login_server_state();
        let server = self.login_server(cx);
        let card = if self.login.server_edit {
            div()
                .relative()
                .flex()
                .items_center()
                .gap(px(8.))
                .p(px(10.))
                .rounded(px(14.))
                .bg(p.card)
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_w_0()
                        .child(Input::new(&self.server))
                        .child(self.record_bounds("login-server-input")),
                )
                .child(
                    self.filled_control("login-server-ok", UiAction::LoginServerEdit, cx)
                        .relative()
                        .h(px(30.))
                        .px(px(12.))
                        .rounded(px(9.))
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(t("gpui.login.ok"))
                        .child(self.record_bounds("login-server-ok")),
                )
        } else {
            div()
                .relative()
                .flex()
                .items_center()
                .gap(px(10.))
                .px(px(14.))
                .py(px(12.))
                .rounded(px(14.))
                .bg(p.card)
                .child(div().flex_shrink_0().size(px(8.)).rounded_full().bg(dot))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(1.))
                        .child(
                            div()
                                .text_size(px(13.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_ellipsis()
                                .child(server),
                        )
                        .child(
                            div()
                                .relative()
                                .text_size(px(11.))
                                .text_color(p.outline)
                                .text_ellipsis()
                                .child(state)
                                .child(self.record_bounds("login-server-state")),
                        ),
                )
                .child(
                    self.bare_control("login-server-change", UiAction::LoginServerEdit, cx)
                        .relative()
                        .px(px(8.))
                        .py(px(6.))
                        .rounded(px(8.))
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.accent)
                        .hover(move |s| s.bg(p.high))
                        .child(t("gpui.login.change"))
                        .child(self.record_bounds("login-server-change")),
                )
        };
        self.login_aside(400.)
            .child(
                div()
                    .font_family("Sion Heading")
                    .text_size(px(28.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .line_height(relative(1.2))
                    .child(t("gpui.login.tagline")),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .text_size(px(13.))
                    .line_height(relative(1.45))
                    .text_color(p.muted)
                    .child(feature(IconName::Hash, t("gpui.login.featureRooms")))
                    .child(feature(IconName::Screen, t("gpui.login.featureVideo")))
                    .child(feature(IconName::Lock, t("gpui.login.featureE2ee"))),
            )
            .child(
                div()
                    .mt_auto()
                    .relative()
                    .child(card.child(self.record_bounds("login-server-card"))),
            )
            .into_any_element()
    }

    /// Phrase sous le champ du serveur (fenêtre étroite, étape Invitation).
    fn login_server_hint(&self) -> Div {
        let (_, state) = self.login_server_state();
        let error = matches!(self.login.probe, Some(Probe::Unreachable));
        self.login_hint(state, error)
            .relative()
            .child(self.record_bounds("login-server-state"))
    }

    fn login_tabs(&self, register: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let tab = |id: &str, label: &str, selected: bool, value: bool, cx: &mut Context<Self>| {
            self.bare_control(SharedString::from(id.to_owned()), UiAction::LoginTab(value), cx)
                .relative()
                .h(px(30.))
                .px(px(16.))
                .rounded(px(9.))
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .when(selected, |d| d.bg(p.highest).text_color(p.text))
                .when(!selected, |d| d.text_color(p.muted).hover(move |s| s.bg(p.high)))
                .child(label.to_owned())
                .child(self.record_bounds(id))
        };
        div()
            .flex()
            .child(
                div()
                    .flex()
                    .gap(px(3.))
                    .p(px(3.))
                    .rounded(px(12.))
                    .bg(p.high)
                    .child(tab("login-tab-signin", t("gpui.login.tabSignIn"), !register, false, cx))
                    .child(tab("login-tab-register", t("gpui.login.tabRegister"), register, true, cx)),
            )
            .into_any_element()
    }

    fn render_register(&mut self, wide: bool, cx: &mut Context<Self>) -> AnyElement {
        let current = if self.login.pending.is_some() {
            2
        } else if self.login.step == Step::Account {
            1
        } else {
            0
        };
        let body = match current {
            2 => self.register_approval(cx),
            1 => self.register_account(cx),
            _ => self.register_invitation(cx),
        };
        let p = self.palette;
        let header = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .relative()
                    .text_size(px(11.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.outline)
                    .child(t_args("gpui.login.stepOf", &[("n", (current + 1).to_string())]).to_uppercase())
                    .child(self.record_bounds("register-step")),
            );
        let form = div()
            .relative()
            .w_full()
            .max_w(px(440.))
            .flex()
            .flex_col()
            .gap(px(18.))
            .child(header.child(body.0))
            .children(body.1)
            .child(self.record_bounds("register-form"));
        let main = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .justify_center()
            .items_center()
            .px(px(if wide { 64. } else { 28. }))
            .py(px(32.))
            .child(if wide {
                form
            } else {
                div()
                    .w_full()
                    .max_w(px(440.))
                    .flex()
                    .flex_col()
                    .gap(px(28.))
                    .child(self.login_brand())
                    .when(self.login.pending.is_none(), |d| d.child(self.login_tabs(true, cx)))
                    .child(form)
            });
        let mut screen = div().id("register-screen").size_full().flex().overflow_hidden();
        if wide {
            screen = screen.child(self.render_register_aside(current, cx));
        }
        screen.child(main).into_any_element()
    }

    fn render_register_aside(&self, current: usize, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let steps = [
            ("gpui.login.steps.invitation", "gpui.login.steps.invitationHint"),
            ("gpui.login.steps.account", "gpui.login.steps.accountHint"),
            ("gpui.login.steps.approval", "gpui.login.steps.approvalHint"),
        ];
        let mut list = div().flex().flex_col();
        for (index, (title, hint)) in steps.into_iter().enumerate() {
            let done = index < current;
            let now = index == current;
            let last = index + 1 == steps.len();
            let ring = if done || now { p.accent } else { p.outline_variant };
            let mark = div()
                .flex_shrink_0()
                .size(px(28.))
                .rounded_full()
                .border_2()
                .border_color(ring)
                .when(done, |d| d.bg(p.accent))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(12.))
                .font_weight(FontWeight::BOLD)
                .text_color(if done {
                    p.on_accent
                } else if now {
                    p.accent
                } else {
                    p.outline
                })
                .child(if done {
                    Icon::new(IconName::Check).size(px(14.)).into_any_element()
                } else {
                    (index + 1).to_string().into_any_element()
                });
            list = list.child(
                div()
                    .relative()
                    .flex()
                    .gap(px(14.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .child(mark)
                            .child(
                                div()
                                    .w(px(2.))
                                    .flex_1()
                                    .min_h(px(26.))
                                    .when(!last, |d| d.bg(if done { p.accent } else { p.outline_variant })),
                            ),
                    )
                    .child(
                        div()
                            .pt(px(4.))
                            .pb(px(22.))
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(if done || now { p.text } else { p.outline })
                                    .child(t(title)),
                            )
                            .child(div().text_size(px(12.)).text_color(p.outline).child(t(hint))),
                    )
                    .child(self.record_bounds(&format!("register-aside-step-{}", index + 1))),
            );
        }
        let mut aside = self
            .login_aside(340.)
            .px(px(36.))
            .gap(px(30.))
            .child(
                div()
                    .font_family("Sion Heading")
                    .text_size(px(24.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .line_height(relative(1.25))
                    .child(t("gpui.login.registerTitle")),
            )
            .child(list);
        if self.login.pending.is_none() {
            aside = aside.child(
                div()
                    .mt_auto()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .text_size(px(12.))
                    .text_color(p.outline)
                    .child(t("gpui.login.haveAccount"))
                    .child(self.login_link(
                        "register-signin",
                        t("gpui.login.signIn"),
                        UiAction::LoginTab(false),
                        cx,
                    )),
            );
        }
        aside.into_any_element()
    }

    fn register_title(&self, text: &str) -> Div {
        div()
            .font_family("Sion Heading")
            .text_size(px(24.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(text.to_owned())
    }

    /// Étape 1 : serveur (sondé à la frappe) et token d'invitation.
    fn register_invitation(&mut self, cx: &mut Context<Self>) -> (Div, Vec<AnyElement>) {
        let p = self.palette;
        let server = self.login_server(cx);
        let (dot, state) = self.login_server_state();
        let regime = self.login.probe.as_ref().and_then(Probe::regime);
        let chip = div()
            .relative()
            .flex()
            .items_center()
            .gap(px(6.))
            .text_size(px(12.))
            .text_color(p.muted)
            .whitespace_nowrap()
            .child(div().size(px(7.)).rounded_full().bg(dot))
            .child(match &self.login.probe {
                Some(Probe::Ready { .. }) => t("gpui.login.reachableShort").to_owned(),
                _ => state,
            })
            .child(self.record_bounds("register-server-state"));
        let hint = match (&self.login.probe, regime) {
            (None, _) => None,
            (Some(Probe::Unreachable), _) => Some(self.login_hint(t("gpui.login.regimeUnreachable"), true)),
            (_, Some(Regime::Token)) => Some(self.login_hint(t("gpui.login.regimeToken"), false)),
            (_, Some(Regime::Open)) => Some(self.login_hint(t("gpui.login.regimeOpen"), false)),
            (_, Some(Regime::Unsupported)) => Some(self.login_hint(t("gpui.login.regimeUnsupported"), true)),
            (_, Some(Regime::Closed)) | (_, None) => None,
        };
        let mut rows: Vec<AnyElement> = vec![self
            .login_field(
                "register-server",
                self.login_label(t("gpui.login.server")),
                Input::new(&self.server).large().suffix(chip),
                hint.map(|h| h.relative().child(self.record_bounds("register-regime"))),
            )
            .into_any_element()];
        let invitation = self.current_invitation(cx).cloned();
        // Le serveur n'offre l'étape du token que tant qu'un token valide
        // existe : fermé malgré une invitation, c'est elle qui ne vaut plus.
        let invitation_spent = invitation.as_ref().is_some_and(|invitation| {
            regime == Some(Regime::Closed) || invitation.expiree(chrono::Utc::now().timestamp())
        });
        if let Some(invitation) = invitation.as_ref().filter(|_| !invitation_spent) {
            let text = match invitation.expire.and_then(invitation_date) {
                Some(date) => t_args(
                    "gpui.login.invitationUntil",
                    &[("server", invitation.serveur.clone()), ("date", date)],
                ),
                None => t_args("gpui.login.invitationOnce", &[("server", invitation.serveur.clone())]),
            };
            rows.push(
                div()
                    .relative()
                    .flex()
                    .items_start()
                    .gap(px(10.))
                    .px(px(12.))
                    .py(px(10.))
                    .rounded(px(12.))
                    .bg(p.secondary_container)
                    .text_color(p.text)
                    .text_size(px(12.))
                    .line_height(relative(1.45))
                    .child(div().pt(px(1.)).child(Icon::new(IconName::Check).size(px(16.)).text_color(p.green)))
                    .child(div().flex_1().min_w_0().child(text))
                    .child(self.record_bounds("register-invitation"))
                    .into_any_element(),
            );
        }
        if regime == Some(Regime::Closed) || invitation_spent {
            let (title, hint) = if invitation_spent {
                (t("gpui.login.invitationSpent"), t_args("gpui.login.invitationSpentHint", &[("server", server.clone())]))
            } else {
                (t("gpui.login.regimeClosed"), t_args("gpui.login.regimeClosedHint", &[("server", server.clone())]))
            };
            rows.push(
                div()
                    .relative()
                    .flex()
                    .items_start()
                    .gap(px(10.))
                    .px(px(12.))
                    .py(px(10.))
                    .rounded(px(12.))
                    .bg(p.error_container)
                    .text_color(p.error)
                    .text_size(px(12.))
                    .line_height(relative(1.45))
                    .child(div().pt(px(1.)).child(Icon::new(IconName::Ban).size(px(16.))))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                            .child(hint),
                    )
                    .child(self.record_bounds("register-closed"))
                    .into_any_element(),
            );
        }
        let token_value = self.registration_token.read(cx).value().trim().to_owned();
        if regime == Some(Regime::Token) {
            let invalid = self.login.token_check == TokenCheck::Invalid;
            let missing = self.login.tried && token_value.is_empty();
            rows.push(
                self.login_field(
                    "register-token",
                    self.login_label(t("gpui.login.token")),
                    Input::new(&self.registration_token)
                        .large()
                        .prefix(Icon::new(IconName::Key).size(px(16.)).text_color(p.outline)),
                    Some(
                        if invalid {
                            self.login_hint(t("gpui.login.tokenInvalid"), true)
                        } else if missing {
                            self.login_hint(t("gpui.login.tokenMissing"), true)
                        } else {
                            self.login_hint(t("gpui.login.tokenHint"), false)
                        }
                        .relative()
                        .child(self.record_bounds("register-token-hint")),
                    ),
                )
                .into_any_element(),
            );
        }
        let checking = self.login.token_check == TokenCheck::Checking;
        let ready = match regime {
            _ if invitation_spent => false,
            Some(Regime::Open) => true,
            Some(Regime::Token) => !token_value.is_empty() && !checking,
            _ => false,
        };
        rows.push(
            div()
                .pt(px(6.))
                .flex()
                .justify_end()
                .child(self.login_primary(
                    "register-next",
                    if checking { t("gpui.login.checking") } else { t("gpui.login.continue") },
                    UiAction::RegisterNext,
                    ready,
                    cx,
                ))
                .into_any_element(),
        );
        (div().child(self.register_title(t("gpui.login.where"))), rows)
    }

    /// Étape 2 : nom affiché, identifiant (adresse Matrix en direct), mot de
    /// passe et confirmation.
    fn register_account(&mut self, cx: &mut Context<Self>) -> (Div, Vec<AnyElement>) {
        let p = self.palette;
        let server = self.login_server(cx);
        let typed = self.username.read(cx).value().to_string();
        let handle = localpart(&typed);
        let password = self.password.read(cx).value().to_string();
        let confirm = self.login.confirm.read(cx).value().to_string();
        let tried = self.login.tried;
        let busy = self.login_busy || self.login.awaiting_check;
        let username_hint = if !handle.is_empty() && !valid_localpart(&handle) {
            self.login_hint(t("gpui.login.usernameInvalid"), true)
        } else if handle.is_empty() && tried {
            self.login_hint(t("gpui.login.usernameMissing"), true)
        } else {
            let address = format!(
                "@{}:{server}",
                if handle.is_empty() { t("gpui.login.usernameExample") } else { handle.as_str() }
            );
            self.login_hint(t_args("gpui.login.address", &[("address", address)]), false)
        };
        let password_hint = if !confirm.is_empty() && confirm != password {
            Some(self.login_hint(t("gpui.login.mismatch"), true))
        } else if tried && password.is_empty() {
            Some(self.login_hint(t("gpui.login.passwordMissing"), true))
        } else if tried && confirm != password {
            Some(self.login_hint(t("gpui.login.mismatch"), true))
        } else {
            None
        };
        let optional = div()
            .flex()
            .gap(px(4.))
            .child(self.login_label(t("gpui.login.displayName")))
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(p.outline)
                    .child(format!("· {}", t("gpui.login.optional"))),
            );
        let rows = vec![
            self.login_field(
                "register-display-name",
                optional,
                Input::new(&self.login.display_name).large(),
                None,
            )
            .into_any_element(),
            self.login_field(
                "register-username",
                self.login_label(t("gpui.login.username")),
                Input::new(&self.username).large(),
                Some(username_hint.relative().child(self.record_bounds("register-address"))),
            )
            .into_any_element(),
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    div()
                        .flex()
                        .gap(px(12.))
                        .child(
                            self.login_field(
                                "register-password",
                                self.login_label(t("gpui.login.password")),
                                Input::new(&self.password).large().mask_toggle(),
                                None,
                            )
                            .flex_1()
                            .min_w_0(),
                        )
                        .child(
                            self.login_field(
                                "register-confirm",
                                self.login_label(t("gpui.login.confirm")),
                                Input::new(&self.login.confirm).large().mask_toggle(),
                                None,
                            )
                            .flex_1()
                            .min_w_0(),
                        ),
                )
                .children(password_hint.map(|h| h.relative().child(self.record_bounds("register-password-hint"))))
                .into_any_element(),
            div()
                .pt(px(6.))
                .flex()
                .justify_between()
                .child(self.login_secondary(
                    "register-back",
                    t("gpui.login.back"),
                    UiAction::RegisterBack,
                    true,
                    cx,
                ))
                .child(self.login_primary(
                    "register-next",
                    if busy { t("gpui.login.creating") } else { t("gpui.ui.create_my_account") },
                    UiAction::RegisterNext,
                    !busy,
                    cx,
                ))
                .into_any_element(),
        ];
        (div().child(self.register_title(t("gpui.login.accountTitle"))), rows)
    }

    /// Étape 3 : le compte attend la validation d'un admin.
    fn register_approval(&mut self, cx: &mut Context<Self>) -> (Div, Vec<AnyElement>) {
        let p = self.palette;
        let user = self.user_id().to_owned();
        let server = user.split_once(':').map(|(_, s)| s.to_owned()).unwrap_or_default();
        let (fresh, checking, checked_at, error) = self
            .login
            .pending
            .as_ref()
            .map(|p| (p.fresh, p.checking, p.checked_at, p.error.clone()))
            .unwrap_or_default();
        let status = match checked_at {
            Some(at) => t_args(
                "gpui.login.checkedAt",
                &[(
                    "time",
                    chrono::DateTime::from_timestamp_millis(at)
                        .map(|d| d.with_timezone(&chrono::Local).format("%H:%M").to_string())
                        .unwrap_or_default(),
                )],
            ),
            None => t("gpui.login.autoCheck").to_owned(),
        };
        let check = if checking {
            div()
                .id("pending-check")
                .relative()
                .h(px(34.))
                .px(px(14.))
                .rounded_full()
                .border_1()
                .border_color(p.outline_variant)
                .flex()
                .items_center()
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.outline)
                .child(t("gpui.login.checking"))
        } else {
            self.control("pending-check", UiAction::PendingCheck, cx)
                .relative()
                .h(px(34.))
                .px(px(14.))
                .rounded_full()
                .border_1()
                .border_color(p.outline_variant)
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text)
                .child(t("gpui.login.check"))
        }
        .child(self.record_bounds("pending-check"));
        let card = div()
            .relative()
            .flex()
            .items_center()
            .gap(px(12.))
            .px(px(16.))
            .py(px(14.))
            .rounded(px(14.))
            .bg(p.high)
            .child(Icon::new(IconName::Hourglass).size(px(20.)).text_color(p.accent))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(t("gpui.login.waiting")),
                    )
                    .child(
                        div()
                            .relative()
                            .text_size(px(11.))
                            .text_color(p.outline)
                            .child(status)
                            .child(self.record_bounds("pending-status")),
                    ),
            )
            .child(check)
            .child(self.record_bounds("pending-card"));
        let mut rows = vec![card.into_any_element()];
        if let Some(error) = error {
            rows.push(
                self.login_hint(t_args("gpui.login.checkFailed", &[("error", error)]), true)
                    .into_any_element(),
            );
        }
        rows.push(
            self.login_hint(t("gpui.login.afterApproval"), false)
                .text_size(px(12.))
                .into_any_element(),
        );
        rows.push(
            div()
                .pt(px(6.))
                .flex()
                .child(self.login_secondary(
                    "pending-logout",
                    t("gpui.login.logout"),
                    UiAction::PendingLogout,
                    false,
                    cx,
                ))
                .into_any_element(),
        );
        let title = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(self.register_title(if fresh {
                t("gpui.login.sentTitle")
            } else {
                t("gpui.login.waitingTitle")
            }))
            .child(
                div()
                    .relative()
                    .text_size(px(13.))
                    .line_height(relative(1.55))
                    .text_color(p.muted)
                    .child(t_args(
                        if fresh { "gpui.login.sentBody" } else { "gpui.login.waitingBody" },
                        &[("address", user), ("server", server)],
                    ))
                    .child(self.record_bounds("pending-body")),
            );
        (title, rows)
    }
}

/// Serveurs fictifs de l'aperçu : un par régime d'inscription.
#[cfg(debug_assertions)]
fn preview_probe(server: &str) -> Probe {
    let ready = |regime| Probe::Ready {
        software: Some("Continuwuity 0.5.0".into()),
        regime,
    };
    match server {
        "sion.test" => ready(Regime::Token),
        "ouvert.test" => ready(Regime::Open),
        "ferme.test" => ready(Regime::Closed),
        "courriel.test" => ready(Regime::Unsupported),
        _ => Probe::Unreachable,
    }
}

#[cfg(test)]
mod tests {
    use super::{Regime, auth_error_text, localpart, server_label, valid_localpart};
    use serde_json::json;

    #[test]
    fn registration_regime_follows_the_flows_sion_can_complete() {
        let token = json!([{ "stages": ["m.login.registration_token"] }]);
        assert_eq!(Regime::from_flows(&token, false), Regime::Token);
        let open = json!([{ "stages": ["m.login.dummy"] }, { "stages": ["m.login.registration_token"] }]);
        assert_eq!(Regime::from_flows(&open, false), Regime::Open);
        let email = json!([{ "stages": ["m.login.email.identity"] }]);
        assert_eq!(Regime::from_flows(&email, false), Regime::Unsupported);
        let mixed = json!([{ "stages": ["m.login.recaptcha"] }, { "stages": ["m.login.registration_token", "m.login.dummy"] }]);
        assert_eq!(Regime::from_flows(&mixed, false), Regime::Token);
        assert_eq!(Regime::from_flows(&token, true), Regime::Closed);
        assert_eq!(Regime::from_flows(&json!([]), false), Regime::Closed);
    }

    #[test]
    fn sign_up_refusals_become_sentences() {
        let pris = auth_error_text("M_USER_IN_USE Username is not available.".into());
        assert_eq!(pris, crate::i18n::t("auth.errorUsernameExists"));
        let jeton = auth_error_text("M_INVALID_TOKEN Invalid registration token".into());
        assert_eq!(jeton, crate::i18n::t("auth.errorInvalidToken"));
        assert_eq!(auth_error_text("connexion refusée".into()), "connexion refusée");
        assert_eq!(auth_error_text("M_FORBIDDEN Invalid password".into()), "M_FORBIDDEN Invalid password");
    }

    #[test]
    fn localpart_is_lowercase_without_sigil_or_server() {
        assert_eq!(localpart(" @Hugo:sion.test "), "hugo");
        assert_eq!(localpart("lea"), "lea");
        assert!(valid_localpart("hugo.bernard_2"));
        assert!(!valid_localpart("hugo bernard"));
        assert!(!valid_localpart("élise"));
        assert!(!valid_localpart(""));
    }

    #[test]
    fn server_label_drops_scheme_and_trailing_slash() {
        assert_eq!(server_label("https://sion.test/"), "sion.test");
        assert_eq!(server_label(" sion.test "), "sion.test");
    }
}
