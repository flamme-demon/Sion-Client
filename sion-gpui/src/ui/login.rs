//! Connexion et inscription, le serveur d'abord : Sion lui demande comment on
//! y entre, puis ne montre que ce qui sert (mot de passe, page du serveur,
//! fournisseur, token, e-mail, captcha, conditions). Les règles viennent de
//! `sion_matrix::entree`, communes avec Android ; l'affichage est dans `view`.
//!
//! Un compte suspendu à l'inscription (validation par un admin) reste sur un
//! écran d'attente tant qu'il n'est pas accepté, même après un redémarrage.
use super::*;
use gpui_component::input::OtpState;
use sion_matrix::{
    ActionCompte, DemandeInscription, Disponibilite, EntreeNavigateur, Entrees, GenrePorte, MotifPage, PolitiqueMotDePasse,
    Porte, Refus, RegleMotDePasse, SuiviEntree, caracteres_refuses, courriel_complet, nom_inscription,
};

mod qr;
mod view;

/// Étape de l'inscription remplie dans Sion.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(super) enum Step {
    #[default]
    Server,
    Account,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(super) enum TokenCheck {
    #[default]
    Idle,
    Checking,
    Invalid,
}

/// Gestes propres à ces écrans.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum EntryAction {
    /// Redemande au serveur comment on y entre.
    Retry,
    /// Choisit une des portes proposées.
    Door(usize),
    /// Entre par le fournisseur à cette place.
    Provider(usize),
    ShowPassword,
    Terms,
    /// Ouvre un des documents à accepter.
    Document(String),
    /// Rouvre la page en attente.
    Reopen,
    ResendMail,
    /// Abandonne l'attente et revient au formulaire.
    Cancel,
    /// Affiche un QR code à scanner avec un téléphone déjà connecté.
    Qr,
    /// Envoie le code lu sur le téléphone.
    QrCode,
    /// Quitte l'écran d'arrivée ; `true` : crée une clé de récupération.
    QrDone(bool),
}

/// Compte créé en attente de validation par un admin.
pub(super) struct Pending {
    /// Compte créé à l'instant, ou retrouvé à la connexion.
    fresh: bool,
    checking: bool,
    /// Heure de la dernière vérification terminée (ms).
    checked_at: Option<i64>,
    error: Option<String>,
}

/// Identifiant demandé au serveur (« est-il libre ? »).
#[derive(Default)]
struct NameCheck {
    target: Option<(String, String)>,
    /// `None` : réponse attendue.
    result: Option<Disponibilite>,
    generation: u64,
}

pub(super) struct LoginState {
    pub step: Step,
    /// Serveur sondé (ou en attente de sonde) ; `entries` vaut `None` pendant
    /// la sonde.
    probe_target: Option<String>,
    entries: Option<Entrees>,
    probe_generation: u64,
    /// Porte choisie parmi `entries.portes`.
    door: usize,
    token_check: TokenCheck,
    /// Dès que le serveur a répondu, vérifier le token et passer au compte :
    /// invitation ouverte par un lien, ou collée sur un serveur fermé.
    resume: bool,
    /// L'invitation reçue ne vaut plus.
    spent: bool,
    name: NameCheck,
    pub email: Entity<InputState>,
    /// La personne a quitté le champ : une adresse incomplète se signale.
    email_seen: bool,
    show_password: bool,
    terms: bool,
    /// Entrée demandée au moteur, pas encore aboutie ni refusée.
    entering: bool,
    /// Connexion par QR code en cours, ou tout juste aboutie.
    qr: Option<qr::QrEntry>,
    /// Le dernier refus vient du QR code : il s'affiche sous son bouton.
    qr_refused: bool,
    /// Code à deux chiffres lu sur le téléphone.
    pub code: Entity<OtpState>,
    /// Ce que l'entrée attend de la personne (page, e-mail).
    progress: SuiviEntree,
    error: Option<String>,
    pending: Option<Pending>,
    pending_generation: u64,
    /// Le compte vient d'être créé : l'écran attend de savoir s'il est
    /// suspendu avant d'ouvrir l'espace.
    awaiting_check: bool,
    /// La suspension a été lue pour cette session (une seule fois).
    suspension_checked: bool,
    /// Assistant d'accueil (mot de passe) gardé jusqu'à la validation.
    held_onboarding: Option<onboarding::HeldPassword>,
    /// Même chose pour un compte créé dans le navigateur, sans mot de passe.
    held_setup: bool,
    /// Invitation reçue par lien. Elle ne vaut que tant que le champ du
    /// serveur la désigne encore.
    invitation: Option<sion_matrix::Invitation>,
    /// Invitation reçue pendant la reprise de la session : on ne sait pas
    /// encore si un compte est ouvert sur cet appareil.
    deferred_invitation: Option<sion_matrix::Invitation>,
}

impl LoginState {
    pub(super) fn new(window: &mut Window, cx: &mut Context<SionApp>) -> Self {
        let email = cx.new(|cx| InputState::new(window, cx).placeholder(t("entry.emailPlaceholder")));
        Self {
            step: Step::Server,
            probe_target: None,
            entries: None,
            probe_generation: 0,
            door: 0,
            token_check: TokenCheck::Idle,
            resume: false,
            spent: false,
            name: NameCheck::default(),
            email,
            email_seen: false,
            show_password: false,
            terms: false,
            entering: false,
            qr: None,
            qr_refused: false,
            code: cx.new(|cx| OtpState::new(2, window, cx)),
            progress: SuiviEntree::Repos,
            error: None,
            pending: None,
            pending_generation: 0,
            awaiting_check: false,
            suspension_checked: false,
            held_onboarding: None,
            held_setup: false,
            invitation: None,
            deferred_invitation: None,
        }
    }

    /// L'écran de connexion reste affiché malgré une session ouverte : compte
    /// en attente, ou verdict de suspension attendu après l'inscription.
    pub(super) fn holds_screen(&self) -> bool {
        self.pending.is_some() || self.awaiting_check || self.qr.as_ref().is_some_and(qr::QrEntry::arrived)
    }

    /// Session fermée : rien de l'attente ne survit.
    pub(super) fn reset_session(&mut self) {
        self.pending = None;
        self.pending_generation += 1;
        self.awaiting_check = false;
        self.suspension_checked = false;
        self.held_onboarding = None;
        self.held_setup = false;
        if self.qr.as_ref().is_some_and(qr::QrEntry::arrived) {
            self.qr = None;
        }
    }

    /// Une entrée demandée attend sa réponse : un échec est le sien.
    pub(super) fn entering(&self) -> bool {
        self.entering
    }

    fn porte(&self) -> Option<Porte> {
        self.entries.as_ref()?.portes.get(self.door).copied()
    }

    /// Le token se saisit : la porte en demande un, ou il n'y a pas de porte
    /// et seule une nouvelle invitation peut en ouvrir une.
    fn wants_token(&self) -> bool {
        match (&self.entries, self.porte()) {
            (_, Some(porte)) => porte.exigences.jeton,
            (Some(entries), None) => entries.joignable,
            (None, _) => false,
        }
    }

    #[cfg(debug_assertions)]
    pub(super) fn status(&self) -> Value {
        json!({
            "step": match (&self.pending, &self.progress) {
                (Some(_), _) => "approval",
                _ if self.qr.is_some() => self.qr.as_ref().map_or("", qr::QrEntry::status),
                (None, SuiviEntree::Courriel { .. }) => "mail",
                (None, SuiviEntree::Page { motif: MotifPage::Captcha, .. }) => "captcha",
                (None, SuiviEntree::Page { .. }) => "browser",
                (None, _) => match self.step { Step::Server => "server", Step::Account => "account" },
            },
            "probe_target": self.probe_target,
            "probe": self.entries.as_ref().map(|entries| match (entries.joignable, entries.refus) {
                (false, _) => json!("unreachable"),
                (true, Some(Refus::Fermee)) => json!("closed"),
                (true, Some(Refus::EtapeInconnue)) => json!("unknown"),
                (true, None) => json!(entries.portes.iter().map(|p| p.genre).collect::<Vec<_>>()),
            }),
            "software": self.entries.as_ref().and_then(|entries| entries.logiciel.clone()),
            "door": self.porte().map(|porte| porte.genre),
            "token_check": match self.token_check {
                TokenCheck::Idle => "idle",
                TokenCheck::Checking => "checking",
                TokenCheck::Invalid => "invalid",
            },
            "spent": self.spent,
            "name": match &self.name.result {
                None => "waiting",
                Some(Disponibilite::Libre) => "free",
                Some(Disponibilite::Pris) => "taken",
                Some(Disponibilite::Refuse { .. }) => "refused",
                Some(Disponibilite::Inconnue) => "unknown",
            },
            "mails": match &self.progress { SuiviEntree::Courriel { envois, .. } => *envois, _ => 0 },
            "terms": self.terms,
            "show_password": self.show_password,
            "error": self.error,
            "pending": self.pending.is_some(),
            "pending_fresh": self.pending.as_ref().is_some_and(|p| p.fresh),
            "pending_checking": self.pending.as_ref().is_some_and(|p| p.checking),
            "pending_checked": self.pending.as_ref().is_some_and(|p| p.checked_at.is_some()),
            "pending_error": self.pending.as_ref().and_then(|p| p.error.clone()),
            "awaiting_check": self.awaiting_check,
            "suspension_checked": self.suspension_checked,
            "invitation": self.invitation.as_ref().map(|invitation| json!({
                "server": invitation.serveur,
                "space": invitation.espace,
                "expire": invitation.expire,
            })),
        })
    }
}

/// Code Matrix d'un refus (« M_USER_IN_USE … »).
fn error_code(message: &str) -> Option<&str> {
    message
        .split(|c: char| !(c.is_ascii_uppercase() || c == '_'))
        .find(|word| word.starts_with("M_") && word.len() > 2)
}

/// Refus du serveur ou du navigateur : le code devient une phrase. Un autre
/// message reste tel quel.
fn entry_error(message: &str, server: &str, register: bool) -> String {
    let server_args = [("server", server.to_owned())];
    let key = match error_code(message) {
        Some("M_FORBIDDEN") if register => return t_args("entry.error.closed", &server_args),
        Some("M_FORBIDDEN" | "M_UNAUTHORIZED") => "entry.error.credentials",
        Some("M_USER_DEACTIVATED") => "entry.error.deactivated",
        Some("M_LIMIT_EXCEEDED") => "entry.error.rateLimited",
        Some("M_USER_IN_USE") => "entry.error.usernameTaken",
        Some("M_INVALID_USERNAME") => "entry.error.usernameInvalid",
        Some("M_EXCLUSIVE") => "entry.error.usernameReserved",
        Some("M_INVALID_TOKEN") => "entry.tokenInvalid",
        Some("M_PASSWORD_TOO_SHORT") => "entry.error.passwordShort",
        Some("M_PASSWORD_NO_DIGIT") => "entry.error.passwordDigit",
        Some("M_PASSWORD_NO_SYMBOL") => "entry.error.passwordSymbol",
        Some("M_PASSWORD_NO_LOWERCASE") => "entry.error.passwordLower",
        Some("M_PASSWORD_NO_UPPERCASE") => "entry.error.passwordUpper",
        Some("M_WEAK_PASSWORD" | "M_PASSWORD_IN_DICTIONARY") => "entry.error.passwordWeak",
        Some("M_THREEPID_IN_USE") => "entry.error.emailUsed",
        Some("M_THREEPID_DENIED") => "entry.error.emailDenied",
        Some("M_SION_ETAPES") => "entry.error.steps",
        Some("M_SION_DELAI") => "entry.error.expired",
        Some("M_SION_QR_CODE") => "entry.qr.error.code",
        Some("M_SION_QR_EXPIRE") => "entry.qr.error.expired",
        Some("M_SION_QR_REFUSE") => "entry.qr.error.refused",
        Some("M_SION_QR_SERVEUR") => "entry.qr.error.server",
        Some("M_SION_QR_RENCONTRE") => "entry.qr.error.rendezvous",
        Some("M_SION_QR_ECHEC") => "entry.qr.error.failed",
        Some("M_SION_NAVIGATEUR") => {
            let detail = message.split_once("M_SION_NAVIGATEUR").map_or("", |(_, rest)| rest.trim());
            return t_args("entry.error.browser", &[("detail", detail.to_owned())]);
        }
        _ => return message.to_owned(),
    };
    t(key).to_owned()
}

/// Refus d'un nouveau mot de passe, en une phrase (fenêtre « Changer le mot
/// de passe »).
pub(super) fn password_error(message: String) -> String {
    match error_code(&message) {
        Some(code) if code.starts_with("M_PASSWORD_") || code == "M_WEAK_PASSWORD" => entry_error(&message, "", false),
        _ => message,
    }
}

/// Nom du serveur tel qu'on le montre : sans schéma ni barre finale.
pub(super) fn server_label(raw: &str) -> String {
    raw.trim()
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_end_matches('/')
        .to_owned()
}

/// Texte du champ Serveur pour une adresse enregistrée : « https:// » va sans
/// dire, « http:// » reste visible (serveur local, sans chiffrement).
pub(super) fn server_field_text(raw: &str) -> String {
    let raw = raw.trim();
    if raw.starts_with("http://") { raw.to_owned() } else { server_label(raw) }
}

/// Échéance d'une invitation, en jour et mois (« 25 déc. »).
pub(super) fn invitation_date(seconds: i64) -> Option<String> {
    use chrono::Datelike;
    let date = chrono::DateTime::from_timestamp(seconds, 0)?.with_timezone(&chrono::Local);
    let month = t("gpui.shortMonths").split('|').nth(date.month0() as usize)?.to_owned();
    Some(t_args("gpui.login.invitationDate", &[("day", date.day().to_string()), ("month", month)]))
}

/// Une règle de mot de passe, telle qu'on la lit dans une liste.
fn password_rule(rule: RegleMotDePasse, policy: &PolitiqueMotDePasse) -> String {
    match rule {
        RegleMotDePasse::Longueur => t_args("entry.ruleLength", &[("count", policy.longueur.to_string())]),
        RegleMotDePasse::Chiffre => t("entry.ruleDigit").to_owned(),
        RegleMotDePasse::Symbole => t("entry.ruleSymbol").to_owned(),
        RegleMotDePasse::Minuscule => t("entry.ruleLower").to_owned(),
        RegleMotDePasse::Majuscule => t("entry.ruleUpper").to_owned(),
    }
}

/// « 12 caractères au moins, un chiffre » ; avec `password`, seulement ce qui
/// lui manque (vide : il convient).
pub(super) fn password_rules(policy: &PolitiqueMotDePasse, password: Option<&str>) -> String {
    policy
        .verifier(password.unwrap_or_default())
        .into_iter()
        .filter(|(_, met)| password.is_none() || !met)
        .map(|(rule, _)| password_rule(rule, policy))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Ce que l'on sait de l'identifiant saisi.
#[derive(Debug, PartialEq)]
enum NameState {
    Empty,
    /// Caractères que Matrix n'accepte pas.
    Forbidden(Vec<char>),
    Checking,
    Free,
    Taken,
    Refused(String),
    /// Le serveur ne sait pas répondre avant la création.
    Unknown,
}

impl NameState {
    fn usable(&self) -> bool {
        matches!(self, Self::Free | Self::Unknown)
    }
}

impl SionApp {
    /// Champs du formulaire vus par le harnais (aperçu).
    #[cfg(debug_assertions)]
    pub(super) fn login_fields_status(&self, cx: &App) -> Value {
        json!({
            "server": self.login_server(cx),
            "localpart": nom_inscription(&self.username.read(cx).value()),
            "password_set": !self.password.read(cx).value().is_empty(),
            "email": self.login.email.read(cx).value().to_string(),
            "token_set": !self.registration_token.read(cx).value().is_empty(),
            "ready": self.can_create(cx),
            "user": self.compte.as_ref().map(|(user, _)| user.clone()),
        })
    }

    /// Un compte OAuth se gère sur la page de son serveur : ces formulaires,
    /// qui demandent un mot de passe, laissent la place au navigateur. `true`
    /// si c'est le cas.
    pub(super) fn browser_account_form(&mut self, kind: &FormKind, target: &str) -> bool {
        if !self.browser_account {
            if matches!(kind, FormKind::Password) && !self.preview_mode {
                self.backend.dispatch(Action::PasswordPolicy);
            }
            return false;
        }
        let action = match kind {
            FormKind::Password => ActionCompte::Profil,
            FormKind::RemoveDevice => ActionCompte::SupprimerAppareil(target.to_owned()),
            FormKind::DeleteAccount => ActionCompte::SupprimerCompte,
            FormKind::LoginQr => {
                let server = admin_menu::own_server(self.user_id()).unwrap_or_default();
                self.notice = Some((t_args("entry.phoneByBrowser", &[("server", server)]), Instant::now()));
                return true;
            }
            _ => return false,
        };
        if self.preview_mode {
            self.notice = Some((t("entry.accountPageOpened").into(), Instant::now()));
            return true;
        }
        let id = self.next_request();
        self.backend.dispatch(Action::AccountPage { id, action });
        true
    }

    /// Nom du serveur saisi, pour les textes.
    fn login_server(&self, cx: &App) -> String {
        server_label(&self.server.read(cx).value())
    }

    /// Adresse du serveur saisi, pour le moteur : un « http:// » y reste, sans
    /// quoi un serveur local serait interrogé en https.
    fn login_address(&self, cx: &App) -> String {
        server_field_text(&self.server.read(cx).value())
    }

    /// Une entrée est en route : rien ne se modifie ni ne se renvoie.
    fn login_working(&self) -> bool {
        self.login_busy || self.restoring || self.login.entering || self.login.awaiting_check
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
    /// remplis, et va droit au compte si l'invitation vaut encore. Une session
    /// déjà ouverte n'est pas quittée : le lien est fait pour quelqu'un
    /// d'autre.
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
        if self.login_working() {
            return;
        }
        log::info!("[Sion][inscription] invitation reçue pour {}", invitation.serveur);
        self.register = true;
        self.error = None;
        let (server, token) = (invitation.serveur.clone(), invitation.jeton.clone());
        self.server.update(cx, |input, cx| input.set_value(server, window, cx));
        self.registration_token.update(cx, |input, cx| input.set_value(token, window, cx));
        self.probe_again(cx);
        self.login.resume = true;
        self.login.invitation = Some(invitation);
        cx.notify();
    }

    /// Oublie ce qu'on savait du serveur et le redemande.
    fn probe_again(&mut self, cx: &mut Context<Self>) {
        self.login.step = Step::Server;
        self.login.probe_target = None;
        self.ensure_server_probe(cx);
    }

    /// Demande au serveur saisi comment on y entre, une fois la frappe posée
    /// (450 ms).
    fn ensure_server_probe(&mut self, cx: &mut Context<Self>) {
        let server = self.login_address(cx);
        if self.login.probe_target.as_deref() == Some(server.as_str()) {
            return;
        }
        let login = &mut self.login;
        login.probe_target = Some(server.clone());
        login.entries = None;
        login.door = 0;
        login.token_check = TokenCheck::Idle;
        login.resume = false;
        login.spent = false;
        login.terms = false;
        login.error = None;
        login.probe_generation += 1;
        let generation = login.probe_generation;
        if server.is_empty() {
            login.entries = Some(Entrees::default());
            return;
        }
        cx.spawn(async move |view, cx| {
            cx.background_executor().timer(Duration::from_millis(450)).await;
            let _ = view.update(cx, |this, _cx| {
                if this.login.probe_generation != generation {
                    return;
                }
                #[cfg(debug_assertions)]
                if this.preview_mode {
                    let entries = Box::new(preview_entries(&server));
                    this.backend.inject(Event::ServerProbe { server, entries });
                    return;
                }
                this.backend.dispatch(Action::ProbeServer(server));
            });
        })
        .detach();
    }

    /// Demande si l'identifiant est libre, une fois la frappe posée.
    fn ensure_name_check(&mut self, cx: &mut Context<Self>) {
        let target = (self.login_address(cx), nom_inscription(&self.username.read(cx).value()));
        if self.login.name.target.as_ref() == Some(&target) {
            return;
        }
        let check = &mut self.login.name;
        check.target = Some(target.clone());
        check.result = None;
        check.generation += 1;
        let generation = check.generation;
        let (server, name) = target;
        if name.is_empty() || !caracteres_refuses(&name).is_empty() {
            return;
        }
        cx.spawn(async move |view, cx| {
            cx.background_executor().timer(Duration::from_millis(450)).await;
            let _ = view.update(cx, |this, _cx| {
                if this.login.name.generation != generation {
                    return;
                }
                #[cfg(debug_assertions)]
                if this.preview_mode {
                    let taken = ["admin", "trinity"].contains(&name.as_str());
                    let result = if taken { Disponibilite::Pris } else { Disponibilite::Libre };
                    this.backend.inject(Event::UsernameChecked { server, name, result });
                    return;
                }
                this.backend.dispatch(Action::CheckUsername { server, name });
            });
        })
        .detach();
    }

    fn name_state(&self, cx: &App) -> NameState {
        let name = nom_inscription(&self.username.read(cx).value());
        if name.is_empty() {
            return NameState::Empty;
        }
        let forbidden = caracteres_refuses(&name);
        if !forbidden.is_empty() {
            return NameState::Forbidden(forbidden);
        }
        let check = &self.login.name;
        if check.target.as_ref().is_none_or(|(_, asked)| *asked != name) {
            return NameState::Checking;
        }
        match &check.result {
            None => NameState::Checking,
            Some(Disponibilite::Libre) => NameState::Free,
            Some(Disponibilite::Pris) => NameState::Taken,
            Some(Disponibilite::Refuse { message }) => NameState::Refused(message.clone()),
            Some(Disponibilite::Inconnue) => NameState::Unknown,
        }
    }

    /// Tout ce que la porte demande est rempli et accepté.
    fn can_create(&self, cx: &App) -> bool {
        let (Some(entries), Some(porte)) = (&self.login.entries, self.login.porte()) else {
            return false;
        };
        self.name_state(cx).usable()
            && entries.politique.accepte(&self.password.read(cx).value())
            && (!porte.exigences.courriel || courriel_complet(&self.login.email.read(cx).value()))
            && (!porte.exigences.conditions || self.login.terms)
    }

    /// Événements de la connexion ; `true` si l'événement est traité.
    pub(super) fn login_event(&mut self, event: &Event, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match event {
            Event::ServerProbe { server, entries } => {
                if self.login.probe_target.as_deref() == Some(server.as_str()) {
                    self.login.entries = Some((**entries).clone());
                    self.resume_invitation(cx);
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
                match valid {
                    Ok(false) => self.token_refused(window, cx),
                    // `Err` : le serveur ne sait pas vérifier un token à part ;
                    // l'inscription tranchera.
                    Ok(true) | Err(_) => {
                        if let Err(error) = valid {
                            log::info!("[Sion][inscription] token non vérifiable à l'avance : {error}");
                        }
                        self.open_account_step(window, cx);
                    }
                }
            }
            Event::UsernameChecked { server, name, result } => {
                if self.login.name.target.as_ref().is_some_and(|(s, n)| s == server && n == name) {
                    self.login.name.result = Some(result.clone());
                }
            }
            Event::EntryProgress(progress) => {
                if let SuiviEntree::Page { url, .. } = progress
                    && self.login.progress != *progress
                {
                    self.open_entry_page(url);
                }
                self.qr_progress(progress, window, cx);
                self.login.progress = progress.clone();
            }
            Event::NewAccount(needs_setup) => {
                if *needs_setup {
                    self.open_onboarding(None, window, cx);
                }
            }
            Event::Suspended(result) => self.suspension_verdict(result.clone(), window, cx),
            _ => return false,
        }
        cx.notify();
        true
    }

    /// Ouvre une page du serveur dans le navigateur de la personne. Son
    /// adresse porte un secret : elle n'est pas journalisée.
    fn open_entry_page(&mut self, url: &str) {
        #[cfg(debug_assertions)]
        if self.preview_mode {
            let _ = std::fs::write(self.backend.directory.join("preview-login-page.txt"), url);
            return;
        }
        if let Err(error) = open::that_detached(url) {
            log::warn!("[Sion][connexion] navigateur non ouvert : {error}");
            self.set_error(error.to_string());
        }
    }

    /// Le serveur a répondu : une invitation ouverte par un lien (ou recollée)
    /// se vérifie sans attendre un clic.
    fn resume_invitation(&mut self, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.login.resume) {
            return;
        }
        let Some(entries) = self.login.entries.as_ref().filter(|entries| entries.joignable) else {
            // Injoignable : l'invitation reste en place pour « Réessayer ».
            self.login.resume = true;
            return;
        };
        let expired = self
            .login
            .invitation
            .as_ref()
            .is_some_and(|invitation| invitation.expiree(chrono::Utc::now().timestamp()));
        match entries.portes.iter().position(|porte| porte.exigences.jeton) {
            Some(door) if !expired => {
                self.login.door = door;
                self.check_token(cx);
            }
            _ => self.login.token_check = TokenCheck::Invalid,
        }
        if self.login.token_check == TokenCheck::Invalid && self.login.invitation.take().is_some() {
            self.login.spent = true;
        }
    }

    fn check_token(&mut self, cx: &mut Context<Self>) {
        let token = self.registration_token.read(cx).value().trim().to_owned();
        if token.is_empty() || self.login.token_check == TokenCheck::Checking {
            return;
        }
        let server = self.login_address(cx);
        self.login.token_check = TokenCheck::Checking;
        #[cfg(debug_assertions)]
        if self.preview_mode {
            // Aperçu : « invalide » est refusé, tout autre token est accepté.
            let valid = Ok(token != "invalide");
            self.backend.inject(Event::RegistrationToken { server, token, valid });
            return;
        }
        self.backend.dispatch(Action::CheckRegistrationToken { server, token });
    }

    /// Token refusé : celui d'un lien vaut pour toute l'invitation, qui n'est
    /// plus à corriger mais à redemander.
    fn token_refused(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.login.step = Step::Server;
        self.login.token_check = TokenCheck::Invalid;
        if self.login.invitation.take().is_some() {
            self.login.spent = true;
            self.registration_token.update(cx, |input, cx| input.set_value("", window, cx));
        }
    }

    fn open_account_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.login.token_check = TokenCheck::Idle;
        self.login.spent = false;
        self.login.step = Step::Account;
        self.login.email_seen = false;
        self.login.error = None;
        self.username.update(cx, |input, cx| input.focus(window, cx));
    }

    /// Frappe dans le champ du token : un lien collé remplit aussi le serveur.
    pub(super) fn login_token_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let value = self.registration_token.read(cx).value().trim().to_owned();
        self.login.token_check = TokenCheck::Idle;
        if self.login.invitation.as_ref().is_some_and(|invitation| invitation.jeton != value) {
            self.login.invitation = None;
        }
        if !sion_matrix::est_invitation(&value) {
            return;
        }
        // Tapé lettre à lettre, un lien se lit déjà avant sa fin.
        cx.spawn_in(window, async move |view, cx| {
            cx.background_executor().timer(Duration::from_millis(250)).await;
            let _ = view.update_in(cx, |this, window, cx| {
                if this.registration_token.read(cx).value().trim() == value
                    && let Some(invitation) = sion_matrix::lire_invitation(&value)
                {
                    this.open_invitation(invitation, window, cx);
                }
            });
        })
        .detach();
    }

    /// Champ de l'identifiant quitté : il montre l'identifiant retenu
    /// (« @Neo:serveur » → « neo »).
    pub(super) fn login_username_left(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.register || self.login.step != Step::Account {
            return;
        }
        let value = self.username.read(cx).value().to_string();
        let name = nom_inscription(&value);
        if name != value {
            self.username.update(cx, |input, cx| input.set_value(name, window, cx));
        }
    }

    pub(super) fn login_email_left(&mut self) {
        self.login.email_seen = true;
    }

    /// Session ouverte (connexion, inscription ou reprise). Le compte peut
    /// attendre la validation d'un admin : on le lit une fois par session.
    pub(super) fn login_connected(
        &mut self,
        onboarding: Option<onboarding::HeldPassword>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let by_page = matches!(self.login.progress, SuiviEntree::Page { .. });
        self.login.entering = false;
        self.login.progress = SuiviEntree::Repos;
        self.login.error = None;
        self.qr_arrived(window);
        if by_page {
            // La personne est dans son navigateur : Sion repasse devant.
            window.activate_window();
        }
        if self.login.suspension_checked {
            if let Some(password) = onboarding {
                self.open_onboarding(Some(password), window, cx);
            }
            return;
        }
        self.login.suspension_checked = true;
        if self.register {
            // Inscription : l'espace attend le verdict, l'assistant d'accueil
            // attend la validation du compte.
            self.login.awaiting_check = true;
            self.login.held_setup = onboarding.is_none();
            self.login.held_onboarding = onboarding;
            self.keep_invitation_space();
        } else if let Some(password) = onboarding {
            self.open_onboarding(Some(password), window, cx);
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
                    self.open_onboarding(Some(password), window, cx);
                } else if std::mem::take(&mut self.login.held_setup) {
                    // Compte créé dans le navigateur : il existait peut-être
                    // déjà. L'assistant ne s'ouvre que si rien n'est en place.
                    self.backend.dispatch(Action::CheckNewAccount);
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

    /// L'entrée demandée a échoué : retour au formulaire, là où la personne
    /// peut corriger.
    pub(super) fn login_failed(&mut self, message: String, window: &mut Window, cx: &mut Context<Self>) {
        self.login.entering = false;
        self.login.progress = SuiviEntree::Repos;
        self.login_busy = false;
        self.restoring = false;
        self.pending_onboarding = None;
        self.login.qr_refused = self.qr_closed(window);
        let server = self.login_server(cx);
        match error_code(&message) {
            Some("M_SION_ANNULEE") => return,
            Some("M_USER_IN_USE") if self.register => {
                self.login.name.result = Some(Disponibilite::Pris);
                return;
            }
            Some("M_INVALID_TOKEN") if self.register => {
                // Le serveur n'offre peut-être plus d'inscription du tout.
                let had_link = self.login.invitation.take().is_some();
                self.probe_again(cx);
                self.login.spent = had_link;
                self.login.token_check = TokenCheck::Invalid;
                self.registration_token.update(cx, |input, cx| input.set_value("", window, cx));
                return;
            }
            Some("M_SION_ETAPES") => self.probe_again(cx),
            _ => {}
        }
        log::warn!("[Sion][connexion] refusée : {}", error_code(&message).unwrap_or("sans code"));
        if self.login.qr_refused {
            // Le détail n'aide pas la personne ; il ne contient aucun secret.
            log::warn!("[Sion][connexion] QR code : {message}");
        }
        self.login.error = Some(entry_error(&message, &server, self.register));
    }

    pub(super) fn login_action(&mut self, action: &UiAction, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match action {
            UiAction::LoginTab(register) => {
                if self.login_working() {
                    return true;
                }
                self.register = *register;
                self.login.step = Step::Server;
                self.login.token_check = TokenCheck::Idle;
                self.login.error = None;
                self.error = None;
            }
            UiAction::RegisterBack => {
                if self.login_working() {
                    return true;
                }
                self.login.step = Step::Server;
                self.login.error = None;
            }
            UiAction::RegisterNext => self.register_next(window, cx),
            UiAction::Entry(action) => self.entry_action(action.clone(), window, cx),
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

    fn entry_action(&mut self, action: EntryAction, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            EntryAction::Retry => {
                let resume = self.login.resume;
                self.probe_again(cx);
                self.login.resume = resume;
            }
            EntryAction::Door(door) => {
                self.login.door = door;
                self.login.token_check = TokenCheck::Idle;
            }
            EntryAction::Provider(index) => {
                let provider = self.login.entries.as_ref().and_then(|entries| entries.connexion.fournisseurs.get(index));
                if let Some(id) = provider.map(|provider| provider.id.clone()) {
                    self.enter_by_browser(EntreeNavigateur::Fournisseur { id, creer: self.register }, cx);
                }
            }
            EntryAction::ShowPassword => {
                self.login.show_password = !self.login.show_password;
                let masked = !self.login.show_password;
                self.password.update(cx, |input, cx| input.set_masked(masked, window, cx));
            }
            EntryAction::Terms => self.login.terms = !self.login.terms,
            EntryAction::Document(url) => self.open_entry_page(&url),
            EntryAction::Reopen => {
                if let SuiviEntree::Page { url, .. } = self.login.progress.clone() {
                    self.open_entry_page(&url);
                }
            }
            EntryAction::ResendMail => {
                #[cfg(debug_assertions)]
                if self.preview_mode {
                    if let SuiviEntree::Courriel { envois, .. } = &mut self.login.progress {
                        *envois += 1;
                    }
                    return;
                }
                self.backend.resend_mail();
            }
            EntryAction::Qr => self.enter_by_qr(cx),
            EntryAction::QrCode => self.send_qr_code(window, cx),
            EntryAction::QrDone(new_key) => self.leave_qr_arrival(new_key, window, cx),
            EntryAction::Cancel => {
                self.qr_closed(window);
                let mail = matches!(self.login.progress, SuiviEntree::Courriel { .. });
                self.login.progress = SuiviEntree::Repos;
                #[cfg(debug_assertions)]
                if self.preview_mode {
                    self.backend.inject(Event::Failed { id: None, message: "M_SION_ANNULEE".into() });
                } else {
                    self.backend.cancel_entry();
                }
                #[cfg(not(debug_assertions))]
                self.backend.cancel_entry();
                if mail {
                    self.login.email.update(cx, |input, cx| input.focus(window, cx));
                }
            }
        }
    }

    fn enter_by_browser(&mut self, entry: EntreeNavigateur, cx: &mut Context<Self>) {
        if self.login_working() {
            return;
        }
        let server = self.remember_server(cx);
        self.login.entering = true;
        self.login_busy = true;
        #[cfg(debug_assertions)]
        if self.preview_mode {
            let url = format!("https://{}/connexion", server_label(&server));
            let motif = if self.register { MotifPage::Inscription } else { MotifPage::Connexion };
            self.backend.inject(Event::EntryProgress(SuiviEntree::Page { url, motif }));
            return;
        }
        self.backend.dispatch(Action::EnterByBrowser { server, entry });
    }

    fn remember_server(&mut self, cx: &App) -> String {
        let server = self.server.read(cx).value().trim().to_owned();
        self.preferences.server = server.clone();
        self.persist();
        self.error = None;
        self.login.error = None;
        self.login.qr_refused = false;
        server
    }

    /// Bouton principal de la connexion.
    pub(super) fn sign_in(&mut self, cx: &mut Context<Self>) {
        if self.login_working() {
            return;
        }
        let Some(entries) = &self.login.entries else { return };
        if !entries.joignable {
            self.probe_again(cx);
            return;
        }
        if entries.connexion.navigateur {
            self.enter_by_browser(EntreeNavigateur::Serveur { creer: false }, cx);
            return;
        }
        let username = self.username.read(cx).value().trim().to_owned();
        let password = self.password.read(cx).value().to_string();
        if username.is_empty() || password.is_empty() {
            return;
        }
        let server = self.remember_server(cx);
        self.login.entering = true;
        #[cfg(debug_assertions)]
        if self.preview_mode {
            // Aperçu : pas de serveur, la connexion est refusée.
            let message = "M_FORBIDDEN Invalid username or password".to_owned();
            self.backend.inject(Event::Failed { id: None, message });
            return;
        }
        self.login_busy = true;
        self.backend.dispatch(Action::Login { server, username, password });
    }

    fn register_next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.login_working() || self.login.progress != SuiviEntree::Repos {
            return;
        }
        if self.login.step == Step::Account {
            self.submit_registration(window, cx);
            return;
        }
        let Some(entries) = &self.login.entries else { return };
        if !entries.joignable {
            self.entry_action(EntryAction::Retry, window, cx);
            return;
        }
        match self.login.porte() {
            // Serveur fermé : un token collé a pu rouvrir l'inscription.
            None => {
                if !self.registration_token.read(cx).value().trim().is_empty() {
                    self.probe_again(cx);
                    self.login.resume = true;
                }
            }
            Some(porte) => match porte.genre {
                GenrePorte::Navigateur => self.enter_by_browser(EntreeNavigateur::Serveur { creer: true }, cx),
                // Un bouton par fournisseur.
                GenrePorte::Fournisseur => {}
                _ if porte.exigences.jeton => self.check_token(cx),
                _ => self.open_account_step(window, cx),
            },
        }
    }

    fn submit_registration(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.login.email_seen = true;
        if !self.can_create(cx) {
            return;
        }
        let Some(porte) = self.login.porte() else { return };
        let username = nom_inscription(&self.username.read(cx).value());
        let password = self.password.read(cx).value().to_string();
        let filled = |input: &Entity<InputState>, wanted: bool| {
            wanted.then(|| input.read(cx).value().trim().to_owned()).filter(|value| !value.is_empty())
        };
        let token = filled(&self.registration_token, porte.exigences.jeton);
        let email = filled(&self.login.email, porte.exigences.courriel);
        let server = self.remember_server(cx);
        #[cfg(debug_assertions)]
        if self.preview_mode {
            self.preview_registration(&server, &username, email, porte, window, cx);
            return;
        }
        let _ = window;
        self.login_busy = true;
        self.login.entering = true;
        // L'assistant d'accueil (clé de récupération) s'ouvrira avec ce mot
        // de passe, une fois le compte accepté.
        self.pending_onboarding = Some(onboarding::HeldPassword::new(password.clone()));
        let request = DemandeInscription {
            identifiant: username,
            mot_de_passe: password,
            jeton: token,
            courriel: email,
            conditions_acceptees: self.login.terms,
        };
        self.backend.dispatch(Action::Register { server, request });
    }

    /// Aperçu : compte créé sur le serveur fictif, sans réseau ; l'e-mail et
    /// le captcha s'arrêtent sur leur écran d'attente.
    #[cfg(debug_assertions)]
    fn preview_registration(
        &mut self,
        server: &str,
        username: &str,
        email: Option<String>,
        porte: Porte,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let waiting = match (email, porte.exigences.captcha) {
            (Some(adresse), _) => Some(SuiviEntree::Courriel { adresse, envois: 1 }),
            (None, true) => {
                let url = format!("https://{}/captcha", server_label(server));
                Some(SuiviEntree::Page { url, motif: MotifPage::Captcha })
            }
            (None, false) => None,
        };
        if let Some(waiting) = waiting {
            self.login.entering = true;
            self.backend.inject(Event::EntryProgress(waiting));
            return;
        }
        let user = format!("@{username}:{}", server_label(server));
        self.connection = EtatConnexion::Connecte {
            utilisateur: user.clone(),
            appareil: "APERCU".into(),
            navigateur: false,
        };
        self.compte = Some((user, "APERCU".into()));
        self.login_connected(None, window, cx);
    }
}

/// Serveurs fictifs de l'aperçu : un par façon d'entrer.
#[cfg(debug_assertions)]
fn preview_entries(server: &str) -> Entrees {
    use sion_matrix::{Document, EntreeConnexion, Exigences, Fournisseur, TexteDocument};
    let porte = |genre: GenrePorte, conditions: bool| Porte {
        genre,
        exigences: Exigences {
            jeton: genre == GenrePorte::Invitation,
            courriel: genre == GenrePorte::Courriel,
            captcha: genre == GenrePorte::Captcha,
            conditions,
        },
    };
    let provider = |name: &str| Fournisseur { id: Some(name.to_lowercase()), nom: Some(name.to_owned()) };
    let mut entries = Entrees {
        joignable: true,
        logiciel: Some("Synapse 1.158.0".into()),
        connexion: EntreeConnexion { mot_de_passe: true, ..Default::default() },
        ..Default::default()
    };
    match server {
        "sion.test" => {
            entries.logiciel = Some("Continuwuity 26.9.0".into());
            entries.portes = vec![porte(GenrePorte::Invitation, false)];
        }
        "ouvert.test" => entries.portes = vec![porte(GenrePorte::Libre, false)],
        "courriel.test" => {
            entries.portes = vec![porte(GenrePorte::Courriel, true)];
            entries.politique = PolitiqueMotDePasse { longueur: 12, chiffre: true, ..Default::default() };
            let text = |name: &str| TexteDocument { nom: name.to_owned(), url: "https://courriel.test/conditions".into() };
            let langues = [("fr", "Conditions d'utilisation"), ("en", "Terms of use")];
            entries.conditions = vec![Document { langues: langues.map(|(code, name)| (code.to_owned(), text(name))).into() }];
        }
        "choix.test" => entries.portes = vec![porte(GenrePorte::Invitation, false), porte(GenrePorte::Courriel, false)],
        "captcha.test" => entries.portes = vec![porte(GenrePorte::Captcha, false)],
        "page.test" => {
            entries.portes = vec![porte(GenrePorte::Navigateur, false)];
            entries.page = Some("compte.page.test".into());
            entries.connexion = EntreeConnexion { navigateur: true, ..Default::default() };
        }
        "ecole.test" => {
            entries.portes = vec![porte(GenrePorte::Fournisseur, false)];
            entries.connexion.fournisseurs = vec![provider("Keycloak"), provider("GitHub")];
        }
        "ferme.test" => entries.refus = Some(Refus::Fermee),
        "sms.test" => entries.refus = Some(Refus::EtapeInconnue),
        _ => return Entrees::default(),
    }
    entries
}

#[cfg(test)]
mod tests {
    use super::{entry_error, error_code, password_error, password_rules, server_field_text, server_label};
    use crate::i18n::{args as t_args, t};

    #[test]
    fn refusals_become_sentences() {
        let shown = |message: &str, register| entry_error(message, "sion.test", register);
        assert_eq!(shown("M_USER_IN_USE Username is not available.", true), t("entry.error.usernameTaken"));
        assert_eq!(shown("M_INVALID_TOKEN Invalid registration token", true), t("entry.tokenInvalid"));
        assert_eq!(shown("M_FORBIDDEN Invalid password", false), t("entry.error.credentials"));
        let closed = t_args("entry.error.closed", &[("server", "sion.test".to_owned())]);
        assert_eq!(shown("M_FORBIDDEN Registration has been disabled", true), closed);
        assert_eq!(shown("connexion refusée", false), "connexion refusée");
        assert!(shown("M_SION_NAVIGATEUR accès refusé", false).ends_with("accès refusé"));
    }

    #[test]
    fn a_code_is_found_anywhere_in_the_message() {
        assert_eq!(error_code("serveur : M_LIMIT_EXCEEDED trop vite"), Some("M_LIMIT_EXCEEDED"));
        assert_eq!(error_code("M_ seul ne compte pas"), None);
    }

    #[test]
    fn only_password_refusals_are_translated_in_the_password_dialog() {
        assert_eq!(password_error("M_PASSWORD_TOO_SHORT court".into()), t("entry.error.passwordShort"));
        assert_eq!(password_error("M_FORBIDDEN ancien mot de passe".into()), "M_FORBIDDEN ancien mot de passe");
    }

    #[test]
    fn missing_password_rules_are_listed() {
        let policy = sion_matrix::PolitiqueMotDePasse { longueur: 12, chiffre: true, ..Default::default() };
        let digit = t("entry.ruleDigit");
        assert!(password_rules(&policy, None).ends_with(digit));
        assert_eq!(password_rules(&policy, Some("matrice-verte")), digit);
        assert_eq!(password_rules(&policy, Some("matrice-verte-42")), "");
    }

    #[test]
    fn server_label_drops_scheme_and_trailing_slash() {
        assert_eq!(server_label("https://sion.test/"), "sion.test");
        assert_eq!(server_label(" sion.test "), "sion.test");
    }

    #[test]
    fn server_field_hides_https_but_keeps_http() {
        assert_eq!(server_field_text("https://sion.test/"), "sion.test");
        assert_eq!(server_field_text("sion.test"), "sion.test");
        assert_eq!(server_field_text("http://127.0.0.1:8448"), "http://127.0.0.1:8448");
    }
}
