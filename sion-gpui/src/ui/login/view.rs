//! Affichage des écrans d'entrée : une colonne de 416 px, à côté de la
//! mascotte quand la fenêtre est assez large.
use super::*;
use gpui_component::{
    checkbox::Checkbox,
    menu::{DropdownMenu as _, PopupMenuItem},
};

const ASIDE: f32 = 420.;
const COLUMN: f32 = 416.;
/// En dessous, la mascotte laisse sa place au formulaire.
const WIDE: f32 = 900.;

/// Champ de saisie : sa clé, ce qui l'entoure et son état.
#[derive(Default)]
struct Field<'a> {
    key: &'a str,
    label: &'a str,
    before: Option<AnyElement>,
    after: Option<AnyElement>,
    refused: bool,
    /// Ligne d'aide et sa couleur.
    hint: Option<(String, Hsla)>,
}

/// Une porte telle qu'on l'annonce.
struct DoorText {
    icon: IconName,
    title: &'static str,
    alone: &'static str,
    text: String,
    short: &'static str,
}

/// Écran d'attente : ce que la personne doit faire ailleurs.
struct Waiting {
    icon: IconName,
    title: String,
    text: String,
    note: Option<(String, Hsla)>,
    main: (&'static str, String, UiAction, bool),
    other: (&'static str, String, UiAction),
}

fn door_text(porte: Porte, server: &str, page: &str) -> DoorText {
    let args = [("server", server.to_owned()), ("page", page.to_owned())];
    let (icon, title, alone, text, short) = match porte.genre {
        GenrePorte::Invitation => (
            IconName::Key,
            t("entry.door.invitation.title"),
            t("entry.door.invitation.alone"),
            t("entry.door.invitation.text").to_owned(),
            t("entry.door.invitation.short"),
        ),
        GenrePorte::Libre => (
            IconName::UserPlus,
            t("entry.door.open.title"),
            t("entry.door.open.alone"),
            t("entry.door.open.text").to_owned(),
            t("entry.door.open.short"),
        ),
        GenrePorte::Courriel => (
            IconName::Mail,
            t("entry.door.mail.title"),
            t("entry.door.mail.alone"),
            t("entry.door.mail.text").to_owned(),
            t("entry.door.mail.short"),
        ),
        GenrePorte::Captcha => (
            IconName::Shield,
            t("entry.door.captcha.title"),
            t("entry.door.captcha.alone"),
            t("entry.door.captcha.text").to_owned(),
            t("entry.door.captcha.short"),
        ),
        GenrePorte::Navigateur => (
            IconName::Globe,
            t("entry.door.browser.title"),
            t("entry.door.browser.alone"),
            t_args("entry.door.browser.text", &args[1..]),
            t("entry.door.browser.short"),
        ),
        GenrePorte::Fournisseur => (
            IconName::Globe,
            t("entry.door.provider.title"),
            t("entry.door.provider.alone"),
            t_args("entry.door.provider.text", &args[..1]),
            t("entry.door.provider.short"),
        ),
    };
    let needs = porte.exigences;
    let also = [
        (needs.courriel && porte.genre != GenrePorte::Courriel, "entry.door.alsoMail"),
        (needs.captcha && porte.genre != GenrePorte::Captcha, "entry.door.alsoCaptcha"),
        (needs.conditions, "entry.door.alsoTerms"),
    ];
    let text = also.iter().filter(|(wanted, _)| *wanted).fold(text, |text, (_, key)| format!("{text} {}", t(key)));
    DoorText { icon, title, alone, text, short }
}

/// Étapes annoncées pour une porte.
fn door_steps(porte: Porte) -> Vec<&'static str> {
    if matches!(porte.genre, GenrePorte::Navigateur | GenrePorte::Fournisseur) {
        return vec![t("entry.steps.server"), t("entry.steps.browser")];
    }
    let mut steps = vec![t("entry.steps.server"), t("entry.steps.account")];
    if porte.exigences.courriel {
        steps.push(t("entry.steps.mail"));
    }
    if porte.exigences.captcha {
        steps.push(t("entry.steps.captcha"));
    }
    steps
}

/// « é », l'espace… : les caractères refusés, tels qu'on les nomme.
fn named_characters(characters: &[char]) -> String {
    characters
        .iter()
        .map(|c| match c {
            c if c.is_whitespace() => t("entry.usernameSpace").to_owned(),
            c => t_args("entry.usernameQuoted", &[("text", c.to_string())]),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

impl SionApp {
    pub(in crate::ui) fn render_login(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.ensure_server_probe(cx);
        let wide = f32::from(window.viewport_size().width) >= WIDE;
        let content = if self.login.pending.is_some() {
            self.approval_rows(cx)
        } else if self.login.qr.is_some() {
            self.qr_rows(cx)
        } else if self.login.progress != SuiviEntree::Repos {
            self.waiting_rows(cx)
        } else if !self.register {
            self.sign_in_rows(window, cx)
        } else if self.login.step == Step::Account {
            self.ensure_name_check(cx);
            self.account_rows(window, cx)
        } else {
            self.server_rows(window, cx)
        };
        let form = div()
            .relative()
            .w_full()
            .max_w(px(COLUMN))
            .flex()
            .flex_col()
            .gap(px(22.))
            .when(!wide, |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(img("sion/logo-texte.webp").h(px(52.)).ml(px(-12.)).object_fit(ObjectFit::Contain))
                        .child(self.login_language(cx)),
                )
            })
            .children(content)
            .child(self.record_bounds("login-form"));
        // Le lien d'invitation en attente se pose en bas de la fenêtre.
        let bottom = if self.incoming_links.pending.is_some() { 110. } else { 40. };
        let main = div()
            .id("login-scroll")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .child(
                div()
                    .min_h_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .when(wide, |d| d.justify_center())
                    .px(px(32.))
                    .pt(px(if wide { 56. } else { 28. }))
                    .pb(px(bottom))
                    .child(form),
            );
        div()
            .id("login-screen")
            .size_full()
            .flex()
            .overflow_hidden()
            .bg(self.palette.background)
            .text_color(self.palette.text)
            .text_size(px(15.))
            .line_height(relative(1.45))
            .when(wide, |d| {
                d.child(
                    div()
                        .relative()
                        .w(px(ASIDE))
                        .h_full()
                        .flex_shrink_0()
                        .overflow_hidden()
                        .bg(rgb(0x000000))
                        .child(img("sion/demarrage-mobile.webp").size_full().object_fit(ObjectFit::Cover))
                        .child(self.record_bounds("login-aside")),
                )
            })
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .child(main)
                    .when(wide, |d| {
                        d.child(div().absolute().top(px(12.)).right(px(16.)).child(self.login_language(cx)))
                    }),
            )
            .into_any_element()
    }

    /// Langue de Sion, réglable avant toute connexion.
    fn login_language(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let view = cx.entity().downgrade();
        let current = match self.preferences.language.as_str() {
            "fr" => "FR",
            "en" => "EN",
            _ => t("entry.languageAuto"),
        };
        let field = Button::new("login-language")
            .ghost()
            .h(px(36.))
            .px(px(10.))
            .rounded(px(10.))
            .text_size(px(13.))
            .text_color(p.muted)
            .tooltip(t("entry.language").to_owned())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(Icon::new(IconName::Globe).size(px(14.)))
                    .child(current),
            )
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                for (label, language) in [(t("settings.languageFr"), "fr"), (t("settings.languageEn"), "en"), (t("entry.languageAuto"), "")] {
                    let view = view.clone();
                    menu = menu.item(PopupMenuItem::new(label.to_owned()).on_click(move |_, window, cx| {
                        let _ = view.update(cx, |this, cx| this.act(UiAction::Language(language), window, cx));
                    }));
                }
                menu
            });
        div().relative().flex_shrink_0().child(field).child(self.record_bounds("login-language")).into_any_element()
    }

    pub(super) fn entry_title(&self, title: &str, subtitle: Option<&str>) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .font_family("Sion Heading")
                    .text_size(px(28.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .line_height(relative(1.2))
                    .child(title.to_owned()),
            )
            .children(subtitle.map(|text| div().text_color(self.palette.muted).child(text.to_owned())))
            .into_any_element()
    }

    /// Barre d'étapes, propre à la façon d'entrer du serveur.
    fn entry_steps(&self, steps: &[&str], current: usize) -> AnyElement {
        let p = self.palette;
        div()
            .relative()
            .flex()
            .gap(px(8.))
            .children(steps.iter().enumerate().map(|(index, name)| {
                div()
                    .flex_1()
                    .min_w_0()
                    .border_t_3()
                    .border_color(if index <= current { p.accent } else { p.outline_variant })
                    .pt(px(8.))
                    .text_size(px(13.))
                    .text_color(if index == current { p.text } else { p.muted })
                    .child((*name).to_owned())
            }))
            .child(self.record_bounds("register-steps"))
            .into_any_element()
    }

    fn entry_field(&self, field: Field, input: &Entity<InputState>, window: &Window, cx: &App) -> AnyElement {
        let p = self.palette;
        let focused = input.focus_handle(cx).is_focused(window);
        let border = match (field.refused, focused) {
            (true, _) => p.error,
            (false, true) => p.accent,
            (false, false) => p.high,
        };
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.muted)
                    .child(field.label.to_owned()),
            )
            .child(
                div()
                    .relative()
                    .h(px(48.))
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .px(px(14.))
                    .rounded(px(12.))
                    .bg(p.high)
                    .border_2()
                    .border_color(border)
                    .text_size(px(16.))
                    .children(field.before)
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(input)
                                .appearance(false)
                                .bordered(false)
                                .px(px(0.))
                                .text_size(px(16.))
                                .disabled(self.login_working()),
                        ),
                    )
                    .children(field.after)
                    .child(self.record_bounds(field.key)),
            )
            .children(field.hint.map(|(text, color)| {
                div()
                    .relative()
                    .text_size(px(13.))
                    .text_color(color)
                    .child(text)
                    .child(self.record_bounds(&format!("{}-hint", field.key)))
            }))
            .into_any_element()
    }

    /// Bouton principal, en pilule. Inactif, il ne réagit plus et se fond
    /// dans l'écran.
    pub(super) fn entry_button(&self, id: &'static str, label: &str, action: UiAction, enabled: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let base = if enabled {
            self.filled_control(id, action, cx)
        } else {
            div().id(id).flex().items_center().justify_center().bg(p.highest).text_color(p.muted)
        };
        base.relative()
            .w_full()
            .h(px(50.))
            .rounded_full()
            .text_size(px(16.))
            .font_weight(FontWeight::MEDIUM)
            .child(label.to_owned())
            .child(self.record_bounds(id))
            .into_any_element()
    }

    /// Second choix de l'écran : même taille, contour seul.
    fn outlined_button(&self, id: &'static str, label: &str, action: UiAction, enabled: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let base = if enabled {
            self.bare_control(id, action, cx).text_color(p.accent).hover(move |s| s.bg(p.high))
        } else {
            div().id(id).flex().items_center().justify_center().text_color(p.muted)
        };
        base.relative()
            .w_full()
            .h(px(50.))
            .rounded_full()
            .border_1()
            .border_color(if enabled { p.outline } else { p.outline_variant })
            .text_size(px(16.))
            .font_weight(FontWeight::MEDIUM)
            .child(label.to_owned())
            .child(self.record_bounds(id))
            .into_any_element()
    }

    /// « ou avec », entre deux traits.
    fn entry_divider(&self, text: &str) -> AnyElement {
        let p = self.palette;
        let line = || div().flex_1().h(px(1.)).bg(p.outline_variant);
        div()
            .flex()
            .items_center()
            .gap(px(12.))
            .py(px(2.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(p.muted)
            .child(line())
            .child(text.to_owned())
            .child(line())
            .into_any_element()
    }

    pub(super) fn entry_link(&self, id: &'static str, label: &str, action: UiAction, cx: &mut Context<Self>) -> AnyElement {
        self.bare_control(id, action, cx)
            .relative()
            .min_h(px(36.))
            .px(px(4.))
            .text_size(px(15.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(self.palette.accent)
            .hover(|s| s.underline())
            .child(label.to_owned())
            .child(self.record_bounds(id))
            .into_any_element()
    }

    /// « Déjà un compte ? Se connecter », en bas du formulaire.
    fn entry_switch(&self, cx: &mut Context<Self>) -> AnyElement {
        let (question, id, label) = if self.register {
            (t("entry.haveAccount"), "register-signin", t("entry.signInTitle"))
        } else {
            (t("entry.noAccount"), "registration", t("entry.signUpTitle"))
        };
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(4.))
            .text_color(self.palette.muted)
            .child(question)
            .child(self.entry_link(id, label, UiAction::LoginTab(!self.register), cx))
            .into_any_element()
    }

    /// Icône, titre et texte ; sur fond plein pour un message.
    fn entry_message(&self, key: &str, icon: IconName, title: &str, text: String, colors: Option<(Hsla, Hsla)>) -> AnyElement {
        let p = self.palette;
        div()
            .relative()
            .flex()
            .gap(px(14.))
            .when_some(colors, |d, (background, ink)| d.p(px(16.)).rounded(px(16.)).bg(background).text_color(ink))
            .child(
                div()
                    .flex_shrink_0()
                    .pt(px(1.))
                    .child(Icon::new(icon).size(px(22.)).text_color(colors.map_or(p.accent, |(_, ink)| ink))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(div().text_size(px(16.)).font_weight(FontWeight::MEDIUM).child(title.to_owned()))
                    .child(div().text_color(colors.map_or(p.muted, |(_, ink)| ink)).child(text)),
            )
            .child(self.record_bounds(key))
            .into_any_element()
    }

    /// Refus du serveur, juste au-dessus du bouton qui l'a provoqué.
    fn entry_refusal(&self) -> Option<AnyElement> {
        let p = self.palette;
        self.login.error.as_ref().map(|error| {
            div()
                .relative()
                .flex()
                .gap(px(10.))
                .px(px(14.))
                .py(px(12.))
                .rounded(px(12.))
                .bg(p.error_container)
                .text_color(p.error)
                .child(div().flex_shrink_0().pt(px(2.)).child(Icon::new(IconName::Ban).size(px(16.))))
                .child(div().flex_1().min_w_0().child(error.clone()))
                .child(self.record_bounds("login-error"))
                .into_any_element()
        })
    }

    /// Aucun serveur saisi : rien à demander ni à annoncer.
    fn no_server(&self) -> bool {
        self.login.probe_target.as_deref() == Some("")
    }

    fn server_field(&self, window: &Window, cx: &App) -> AnyElement {
        let p = self.palette;
        let (dot, state) = match &self.login.entries {
            None => (p.yellow, t("entry.serverChecking").to_owned()),
            Some(entries) if !entries.joignable => (p.error, t("entry.serverUnreachable").to_owned()),
            Some(entries) => {
                // Le numéro de version ne dit rien à la personne.
                let software = entries.logiciel.as_deref().and_then(|name| name.split_whitespace().next());
                (p.green, software.unwrap_or(t("entry.serverReachable")).to_owned())
            }
        };
        let after = div()
            .relative()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(6.))
            .pl(px(8.))
            .text_size(px(13.))
            .text_color(p.muted)
            .child(div().size(px(8.)).rounded_full().bg(dot))
            .child(state)
            .child(self.record_bounds("login-server-state"))
            .into_any_element();
        let after = Some(after).filter(|_| !self.no_server());
        let field = Field { key: "login-server", label: t("entry.server"), after, ..Default::default() };
        self.entry_field(field, &self.server, window, cx)
    }

    /// Le serveur ne répond pas encore, ou pas du tout.
    fn server_silence(&self) -> Option<AnyElement> {
        let p = self.palette;
        match &self.login.entries {
            _ if self.no_server() => None,
            None => Some(
                div()
                    .relative()
                    .text_color(p.muted)
                    .child(t("entry.probing"))
                    .child(self.record_bounds("login-probing"))
                    .into_any_element(),
            ),
            Some(entries) if !entries.joignable => Some(self.entry_message(
                "login-unreachable",
                IconName::WifiOff,
                t("entry.unreachableTitle"),
                t("entry.unreachableText").to_owned(),
                Some((p.error_container, p.error)),
            )),
            Some(_) => None,
        }
    }

    fn password_field(&self, hint: Option<(String, Hsla)>, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let label = if self.login.show_password { t("entry.hide") } else { t("entry.show") };
        let after = self
            .bare_control("login-show-password", UiAction::Entry(EntryAction::ShowPassword), cx)
            .relative()
            .h(px(36.))
            .pl(px(10.))
            .text_size(px(14.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(self.palette.accent)
            .hover(|s| s.underline())
            .child(label)
            .child(self.record_bounds("login-show-password"))
            .into_any_element();
        let field = Field { key: "login-password", label: t("entry.password"), after: Some(after), hint, ..Default::default() };
        self.entry_field(field, &self.password, window, cx)
    }

    /// Un bouton par fournisseur de compte du serveur.
    fn provider_buttons(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let providers = &self.login.entries.as_ref()?.connexion.fournisseurs;
        if providers.is_empty() {
            return None;
        }
        let p = self.palette;
        let background = p.secondary_container;
        let hover = self.hover_fill(background);
        let mut row = div().flex().flex_wrap().gap(px(10.));
        for (index, provider) in providers.iter().enumerate() {
            let name = provider.nom.clone().unwrap_or_else(|| t("entry.providerUnnamed").to_owned());
            // À la connexion, « ou avec » précède déjà les noms.
            let label = if self.register || provider.nom.is_none() {
                t_args("entry.continueWith", &[("provider", name)])
            } else {
                name
            };
            let key = format!("login-provider-{index}");
            row = row.child(
                self.bare_control(SharedString::from(key.clone()), UiAction::Entry(EntryAction::Provider(index)), cx)
                    .relative()
                    .flex_1()
                    .min_w(px(if self.register { COLUMN - 80. } else { 130. }))
                    .h(px(50.))
                    .px(px(16.))
                    .rounded_full()
                    .bg(background)
                    .text_color(p.text)
                    .text_size(px(16.))
                    .font_weight(FontWeight::MEDIUM)
                    .hover(move |s| s.bg(hover))
                    .child(label)
                    .child(self.record_bounds(&key)),
            );
        }
        Some(row.into_any_element())
    }

    fn sign_in_rows(&mut self, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = self.palette;
        let mut rows = vec![
            self.entry_title(t("entry.signInTitle"), Some(t("entry.signInSubtitle"))),
            self.qr_button(cx),
        ];
        // Un refus du QR code se lit sous son bouton, pas sous le formulaire.
        rows.extend(self.entry_refusal().filter(|_| self.login.qr_refused));
        rows.push(self.entry_divider(t("entry.qr.or")));
        rows.push(self.server_field(window, cx));
        rows.extend(self.server_silence());
        let reachable = self.login.entries.as_ref().is_some_and(|entries| entries.joignable);
        let by_page = self.login.entries.as_ref().is_some_and(|entries| entries.connexion.navigateur);
        let mut actions = div().flex().flex_col().gap(px(10.));
        if reachable && !by_page {
            let field = Field { key: "login-username", label: t("entry.username"), ..Default::default() };
            rows.push(self.entry_field(field, &self.username, window, cx));
            rows.push(self.password_field(None, window, cx));
        }
        rows.extend(self.entry_refusal().filter(|_| !self.login.qr_refused));
        if self.login.entries.is_some() {
            let working = self.login_working();
            let filled = !self.username.read(cx).value().trim().is_empty() && !self.password.read(cx).value().is_empty();
            let label = match (reachable, by_page) {
                _ if self.no_server() => t("entry.continue"),
                (false, _) => t("entry.retry"),
                _ if working => t("entry.signingIn"),
                (true, true) => t("entry.continueBrowser"),
                (true, false) => t("entry.signInTitle"),
            };
            let enabled = !working && !self.no_server() && (!reachable || by_page || filled);
            actions = actions.child(self.outlined_button("login", label, UiAction::Login, enabled, cx));
        }
        if let Some(providers) = self.provider_buttons(cx).filter(|_| reachable) {
            actions = actions.child(self.entry_divider(t("entry.orWith"))).child(providers);
        }
        if by_page {
            let page = self.entry_page(cx);
            actions = actions.child(
                div().text_size(px(13.)).text_color(p.muted).child(t_args("entry.signInOn", &[("page", page)])),
            );
        }
        rows.push(actions.into_any_element());
        rows.push(self.entry_switch(cx));
        rows
    }

    /// Domaine de la page du serveur ; à défaut, le serveur lui-même.
    fn entry_page(&self, cx: &App) -> String {
        let page = self.login.entries.as_ref().and_then(|entries| entries.page.clone());
        page.unwrap_or_else(|| self.login_server(cx))
    }

    fn server_rows(&mut self, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = self.palette;
        let server = self.login_server(cx);
        let page = self.entry_page(cx);
        let porte = self.login.porte();
        let mut rows = Vec::new();
        if let Some(porte) = porte {
            rows.push(self.entry_steps(&door_steps(porte), 0));
        }
        rows.push(self.entry_title(t("entry.signUpTitle"), Some(t("entry.signUpSubtitle"))));
        rows.push(self.server_field(window, cx));
        rows.extend(self.server_silence());
        let Some(entries) = self.login.entries.clone() else {
            rows.push(self.entry_switch(cx));
            return rows;
        };
        let neutral = Some((p.high, p.text));
        let args = [("server", server.clone())];
        if self.login.spent {
            rows.push(self.entry_message(
                "register-spent",
                IconName::Hourglass,
                t("entry.spentTitle"),
                t_args("entry.spentText", &args),
                neutral,
            ));
        } else if entries.refus == Some(Refus::Fermee) {
            rows.push(self.entry_message(
                "register-closed",
                IconName::Ban,
                t("entry.closedTitle"),
                t_args("entry.closedText", &args),
                neutral,
            ));
        } else if entries.refus == Some(Refus::EtapeInconnue) {
            rows.push(self.entry_message(
                "register-unknown",
                IconName::Ban,
                t("entry.unknownTitle"),
                t_args("entry.unknownText", &args),
                neutral,
            ));
        }
        match entries.portes.as_slice() {
            [] => {}
            // Une seule façon d'entrer : elle s'annonce, il n'y a rien à
            // choisir. Une invitation périmée dit déjà ce qu'il faut.
            [seule] => {
                if !self.login.spent {
                    let door = door_text(*seule, &server, &page);
                    rows.push(self.entry_message("register-door", door.icon, door.alone, door.text, None));
                }
            }
            portes => rows.push(self.door_choice(portes, &server, &page, cx)),
        }
        if self.login.wants_token() {
            let invalid = self.login.token_check == TokenCheck::Invalid && !self.login.spent;
            let field = Field {
                key: "register-token",
                label: if porte.is_none() || self.login.spent { t("entry.tokenNewLabel") } else { t("entry.tokenLabel") },
                refused: invalid,
                hint: invalid.then(|| (t("entry.tokenInvalid").to_owned(), p.error)),
                ..Default::default()
            };
            rows.push(self.entry_field(field, &self.registration_token, window, cx));
        }
        rows.extend(self.entry_refusal());
        let mut actions = div().flex().flex_col().gap(px(10.));
        if porte.is_some_and(|porte| porte.genre == GenrePorte::Fournisseur) {
            actions = actions.children(self.provider_buttons(cx));
        } else {
            let checking = self.login.token_check == TokenCheck::Checking;
            let missing = self.login.wants_token() && self.registration_token.read(cx).value().trim().is_empty();
            let label = if !entries.joignable && !self.no_server() {
                t("entry.retry")
            } else if checking {
                t("entry.serverChecking")
            } else if porte.is_some_and(|porte| porte.genre == GenrePorte::Navigateur) {
                t("entry.continueBrowser")
            } else {
                t("entry.continue")
            };
            let enabled = !checking && !missing && !self.no_server() && !self.login_working();
            actions = actions.child(self.entry_button("register-next", label, UiAction::RegisterNext, enabled, cx));
        }
        rows.push(actions.into_any_element());
        rows.push(self.entry_switch(cx));
        rows
    }

    /// « Ce serveur te laisse choisir » : une carte par façon d'entrer.
    fn door_choice(&self, portes: &[Porte], server: &str, page: &str, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let mut list = div().flex().flex_col().gap(px(10.)).child(
            div()
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.muted)
                .child(t("entry.choose")),
        );
        for (index, porte) in portes.iter().enumerate() {
            let door = door_text(*porte, server, page);
            let chosen = index == self.login.door;
            let key = format!("register-door-{index}");
            list = list.child(
                self.bare_control(SharedString::from(key.clone()), UiAction::Entry(EntryAction::Door(index)), cx)
                    .relative()
                    .w_full()
                    .items_start()
                    .justify_start()
                    .gap(px(14.))
                    .p(px(16.))
                    .rounded(px(16.))
                    .border_2()
                    .border_color(if chosen { p.accent } else { p.outline_variant })
                    .bg(if chosen { p.high } else { p.surface })
                    .text_color(p.text)
                    .hover(move |s| s.bg(p.high))
                    .child(div().flex_shrink_0().pt(px(1.)).child(Icon::new(door.icon).size(px(22.)).text_color(p.accent)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(div().text_size(px(16.)).font_weight(FontWeight::MEDIUM).child(door.title))
                            .child(div().text_color(p.muted).child(door.text)),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .mt(px(2.))
                            .size(px(20.))
                            .rounded_full()
                            .border_2()
                            .border_color(if chosen { p.accent } else { p.outline })
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(chosen, |d| d.child(div().size(px(10.)).rounded_full().bg(p.accent))),
                    )
                    .child(self.record_bounds(&key)),
            );
        }
        list.into_any_element()
    }

    /// Ce que l'identifiant saisi vaut, en une phrase.
    fn name_hint(&self, state: &NameState, cx: &App) -> (String, Hsla) {
        let p = self.palette;
        let args = [("name", nom_inscription(&self.username.read(cx).value())), ("server", self.login_server(cx))];
        match state {
            NameState::Empty => (t("entry.usernameOnce").to_owned(), p.muted),
            NameState::Forbidden(characters) => {
                (t_args("entry.usernameForbidden", &[("chars", named_characters(characters))]), p.error)
            }
            NameState::Checking => (t("entry.serverChecking").to_owned(), p.muted),
            NameState::Free => (t_args("entry.usernameFree", &args[..1]), p.green),
            NameState::Taken => (t_args("entry.usernameTaken", &args), p.error),
            NameState::Refused(reason) => {
                let [_, server] = args;
                (t_args("entry.usernameRefused", &[server, ("reason", reason.clone())]), p.error)
            }
            NameState::Unknown => (t_args("entry.usernameUnknown", &args[1..]), p.muted),
        }
    }

    /// Règles du mot de passe, cochées au fil de la frappe.
    fn password_rules(&self, entries: &Entrees, cx: &App) -> AnyElement {
        let p = self.palette;
        let checks = entries.politique.verifier(&self.password.read(cx).value());
        div()
            .relative()
            .flex()
            .flex_wrap()
            .gap_x(px(16.))
            .gap_y(px(4.))
            .text_size(px(13.))
            .children(checks.into_iter().map(|(rule, met)| {
                let mark = if met {
                    Icon::new(IconName::Check).size(px(14.)).into_any_element()
                } else {
                    div().size(px(12.)).m(px(1.)).rounded_full().border_2().border_color(p.outline).into_any_element()
                };
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_color(if met { p.green } else { p.muted })
                    .child(mark)
                    .child(password_rule(rule, &entries.politique))
            }))
            .child(self.record_bounds("register-password-rules"))
            .into_any_element()
    }

    fn account_rows(&mut self, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = self.palette;
        let (Some(entries), Some(porte)) = (self.login.entries.clone(), self.login.porte()) else {
            return self.server_rows(window, cx);
        };
        let server = self.login_server(cx);
        let working = self.login_working();
        let recap = t_args(
            "entry.recap",
            &[("server", server.clone()), ("door", door_text(porte, &server, "").short.to_owned())],
        );
        let mut rows = vec![
            self.entry_steps(&door_steps(porte), 1),
            self.entry_title(t("entry.accountTitle"), Some(t("entry.accountSubtitle"))),
            div()
                .relative()
                .flex()
                .items_center()
                .gap(px(12.))
                .pl(px(16.))
                .pr(px(10.))
                .py(px(6.))
                .rounded(px(14.))
                .bg(p.card)
                .child(Icon::new(IconName::Check).size(px(18.)).text_color(p.green))
                .child(div().flex_1().min_w_0().child(recap))
                .child(self.entry_link("register-back", t("entry.edit"), UiAction::RegisterBack, cx))
                .child(self.record_bounds("register-recap"))
                .into_any_element(),
        ];
        let state = self.name_state(cx);
        let affix = |text: String| div().flex_shrink_0().max_w(px(190.)).truncate().text_color(p.muted).child(text).into_any_element();
        let field = Field {
            key: "register-username",
            label: t("entry.username"),
            before: Some(affix("@".into())),
            after: Some(affix(format!(":{server}"))),
            refused: matches!(state, NameState::Forbidden(_) | NameState::Taken | NameState::Refused(_)),
            hint: Some(self.name_hint(&state, cx)),
        };
        rows.push(self.entry_field(field, &self.username, window, cx));
        if porte.exigences.courriel {
            let email = self.login.email.read(cx).value();
            let refused = self.login.email_seen && !email.is_empty() && !courriel_complet(&email);
            let field = Field {
                key: "register-email",
                label: t("entry.email"),
                refused,
                hint: Some(if refused {
                    (t("entry.emailIncomplete").to_owned(), p.error)
                } else {
                    (t("entry.emailHint").to_owned(), p.muted)
                }),
                ..Default::default()
            };
            rows.push(self.entry_field(field, &self.login.email, window, cx));
        }
        rows.push(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(self.password_field(None, window, cx))
                .child(self.password_rules(&entries, cx))
                .into_any_element(),
        );
        if porte.exigences.conditions {
            rows.push(self.terms_row(&entries, &server, cx));
        }
        rows.extend(self.entry_refusal());
        let label = if working { t("entry.creating") } else { t("entry.create") };
        let ready = !working && self.can_create(cx);
        rows.push(
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(self.entry_button("register-create", label, UiAction::RegisterNext, ready, cx))
                .when(porte.exigences.jeton, |d| {
                    d.child(div().text_size(px(13.)).text_color(p.muted).child(t("entry.approvalHint")))
                })
                .into_any_element(),
        );
        rows.push(self.entry_switch(cx));
        rows
    }

    /// Conditions du serveur : une case, et chaque document à lire.
    fn terms_row(&self, entries: &Entrees, server: &str, cx: &mut Context<Self>) -> AnyElement {
        let language = crate::i18n::language();
        let mut documents = div().flex().flex_wrap().gap_x(px(14.)).pl(px(26.));
        for (index, text) in entries.conditions.iter().filter_map(|document| document.pour(language)).enumerate() {
            let key = format!("register-terms-{index}");
            documents = documents.child(
                self.bare_control(
                    SharedString::from(key.clone()),
                    UiAction::Entry(EntryAction::Document(text.url.clone())),
                    cx,
                )
                .relative()
                .text_color(self.palette.accent)
                .hover(|s| s.underline())
                .child(text.nom.clone())
                .child(self.record_bounds(&key)),
            );
        }
        let view = cx.entity().downgrade();
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .relative()
                    .child(
                        Checkbox::new("register-terms")
                            .large()
                            .checked(self.login.terms)
                            .label(t_args("entry.termsAccept", &[("server", server.to_owned())]))
                            .on_click(move |_, window, cx| {
                                let _ = view.update(cx, |this, cx| this.act(UiAction::Entry(EntryAction::Terms), window, cx));
                            }),
                    )
                    .child(self.record_bounds("register-terms")),
            )
            .child(documents)
            .into_any_element()
    }

    /// Pastille, titre et texte d'un écran d'attente.
    pub(super) fn waiting_head(&self, icon: IconName, title: &str, text: &str) -> AnyElement {
        let p = self.palette;
        div()
            .relative()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(16.))
            .child(
                div()
                    .size(px(64.))
                    .rounded_full()
                    .bg(p.accent_container)
                    .text_color(p.on_accent_container)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Icon::new(icon).size(px(30.))),
            )
            .child(self.entry_title(title, None))
            .child(div().text_size(px(16.)).text_color(p.muted).child(text.to_owned()))
            .child(self.record_bounds("login-waiting"))
            .into_any_element()
    }

    fn waiting_view(&self, waiting: Waiting, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let (main_id, main_label, main_action, enabled) = waiting.main;
        let (other_id, other_label, other_action) = waiting.other;
        vec![
            self.waiting_head(waiting.icon, &waiting.title, &waiting.text),
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(self.entry_button(main_id, &main_label, main_action, enabled, cx))
                .children(waiting.note.map(|(text, color)| {
                    div()
                        .relative()
                        .text_size(px(13.))
                        .text_color(color)
                        .child(text)
                        .child(self.record_bounds("login-waiting-note"))
                }))
                .into_any_element(),
            div().flex().child(self.entry_link(other_id, &other_label, other_action, cx)).into_any_element(),
        ]
    }

    /// La personne finit ailleurs : sa boîte mail, ou son navigateur.
    fn waiting_rows(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = self.palette;
        let cancel = |id: &'static str, label: &str| (id, label.to_owned(), UiAction::Entry(EntryAction::Cancel));
        let reopen = ("login-reopen", t("entry.reopen").to_owned(), UiAction::Entry(EntryAction::Reopen), true);
        let waiting = match self.login.progress.clone() {
            SuiviEntree::Courriel { adresse, envois } => Waiting {
                icon: IconName::Mail,
                title: t("entry.mailTitle").to_owned(),
                text: t_args("entry.mailText", &[("email", adresse)]),
                note: (envois > 1).then(|| (t("entry.mailResent").to_owned(), p.muted)),
                main: ("login-resend", t("entry.mailResend").to_owned(), UiAction::Entry(EntryAction::ResendMail), true),
                other: cancel("login-cancel", t("entry.mailChange")),
            },
            SuiviEntree::Page { motif: MotifPage::Captcha, .. } => Waiting {
                icon: IconName::Shield,
                title: t("entry.captchaTitle").to_owned(),
                text: t_args("entry.captchaText", &[("server", self.login_server(cx))]),
                note: None,
                main: reopen,
                other: cancel("login-cancel", t("entry.cancel")),
            },
            _ => Waiting {
                icon: IconName::Globe,
                title: t("entry.browserTitle").to_owned(),
                text: t_args("entry.browserText", &[("page", self.entry_page(cx))]),
                note: None,
                main: reopen,
                other: cancel("login-cancel", t("entry.cancel")),
            },
        };
        let mut rows = Vec::new();
        if let (true, Some(porte)) = (self.register, self.login.porte()) {
            let steps = door_steps(porte);
            let current = match &self.login.progress {
                SuiviEntree::Courriel { .. } => 2,
                _ => steps.len() - 1,
            };
            rows.push(self.entry_steps(&steps, current));
        }
        rows.extend(self.waiting_view(waiting, cx));
        rows
    }

    /// Compte créé, qu'un admin doit encore accepter.
    fn approval_rows(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = self.palette;
        let Some(pending) = &self.login.pending else { return Vec::new() };
        let note = match (&pending.error, pending.checked_at.and_then(chrono::DateTime::from_timestamp_millis)) {
            (Some(error), _) => Some((t_args("entry.approvalFailed", &[("error", error.clone())]), p.error)),
            (None, Some(at)) => {
                let time = at.with_timezone(&chrono::Local).format("%H:%M").to_string();
                Some((t_args("entry.approvalChecked", &[("time", time)]), p.muted))
            }
            (None, None) => None,
        };
        let title = if pending.fresh { t("entry.approvalNewTitle") } else { t("entry.approvalTitle") };
        let check = if pending.checking { t("entry.approvalChecking") } else { t("entry.approvalCheck") };
        let waiting = Waiting {
            icon: IconName::Hourglass,
            title: title.to_owned(),
            text: t_args("entry.approvalText", &[("address", self.user_id().to_owned())]),
            note,
            main: ("pending-check", check.to_owned(), UiAction::PendingCheck, !pending.checking),
            other: ("pending-logout", t("entry.signOut").to_owned(), UiAction::PendingLogout),
        };
        self.waiting_view(waiting, cx)
    }
}

#[cfg(test)]
mod tests {
    use super::{GenrePorte, Porte, door_steps, door_text, named_characters, t};
    use sion_matrix::Exigences;

    fn porte(genre: GenrePorte, exigences: Exigences) -> Porte {
        Porte { genre, exigences }
    }

    #[test]
    fn the_steps_follow_what_the_server_asks() {
        let count = |genre, exigences| door_steps(porte(genre, exigences)).len();
        assert_eq!(count(GenrePorte::Libre, Exigences::default()), 2);
        assert_eq!(count(GenrePorte::Navigateur, Exigences::default()), 2);
        let mail = Exigences { courriel: true, ..Default::default() };
        assert_eq!(count(GenrePorte::Courriel, mail), 3);
        assert_eq!(count(GenrePorte::Courriel, Exigences { captcha: true, ..mail }), 4);
    }

    #[test]
    fn extra_requirements_are_announced_once() {
        let exigences = Exigences { courriel: true, captcha: true, conditions: true, jeton: false };
        let door = door_text(porte(GenrePorte::Courriel, exigences), "sion.test", "sion.test");
        assert!(!door.text.contains(t("entry.door.alsoMail")));
        assert!(door.text.contains(t("entry.door.alsoCaptcha")) && door.text.contains(t("entry.door.alsoTerms")));
    }

    #[test]
    fn refused_characters_are_named() {
        let named = named_characters(&['é', ' ']);
        assert!(named.contains('é') && named.contains(t("entry.usernameSpace")), "{named}");
    }
}
