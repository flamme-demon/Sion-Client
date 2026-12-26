//! Sign-in of this computer with a phone: it scans the QR code displayed here,
//! shows a code to copy here, then allows the computer on the page of the
//! server. The exchange is in `sion_matrix::connexion_qr`.
use super::*;
use gpui::RenderImage;
use gpui_component::input::OtpInput;

/// The QR code is always black on white, whatever the theme.
const QR_SIZE: f32 = 264.;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Phase {
    Preparing,
    Scan,
    /// Code to copy; `sent`: sent, the phone is answering.
    Code { sent: bool },
    /// The page open on the phone may show this code.
    Allow(String),
    Keys,
    Arrived,
}

pub(in crate::ui) struct QrEntry {
    phase: Phase,
    image: Option<Arc<RenderImage>>,
}

impl QrEntry {
    pub(super) fn arrived(&self) -> bool {
        self.phase == Phase::Arrived
    }

    #[cfg(debug_assertions)]
    pub(super) fn status(&self) -> &'static str {
        match self.phase {
            Phase::Preparing => "qr-preparing",
            Phase::Scan => "qr",
            Phase::Code { sent: false } => "qr-code",
            Phase::Code { sent: true } => "qr-code-sent",
            Phase::Allow(_) => "qr-allow",
            Phase::Keys => "qr-keys",
            Phase::Arrived => "qr-arrived",
        }
    }
}

/// Meeting points: the typed server first, then that of Sion.
fn rendezvous_servers(typed: &str) -> Vec<String> {
    let sion = crate::config::Preferences::default().server;
    let mut servers = vec![typed.trim().to_owned(), sion.clone()];
    servers.retain(|server| !server.is_empty());
    if server_label(typed) == server_label(&sion) {
        servers.truncate(1);
    }
    servers
}

impl SionApp {
    pub(super) fn enter_by_qr(&mut self, cx: &mut Context<Self>) {
        if self.login_working() {
            return;
        }
        self.error = None;
        self.login.error = None;
        self.login.qr_refused = false;
        self.login.entering = true;
        self.login_busy = true;
        self.login.qr = Some(QrEntry { phase: Phase::Preparing, image: None });
        #[cfg(debug_assertions)]
        if self.preview_mode {
            let octets = b"Apercu Sion : ce code ne connecte rien, il montre seulement la taille d'un vrai".to_vec();
            self.preview_qr(vec![(0, SuiviEntree::Qr { octets }), (2500, SuiviEntree::QrCode)], cx);
            return;
        }
        let servers = rendezvous_servers(&self.login_address(cx));
        self.backend.dispatch(Action::EnterByQr { servers });
    }

    /// Preview: the steps of the phone, each after its delay (ms).
    #[cfg(debug_assertions)]
    fn preview_qr(&mut self, steps: Vec<(u64, SuiviEntree)>, cx: &mut Context<Self>) {
        cx.spawn(async move |view, cx| {
            for (delay, step) in steps {
                cx.background_executor().timer(Duration::from_millis(delay)).await;
                let _ = view.update(cx, |this, _| {
                    if this.login.qr.is_some() {
                        this.backend.inject(Event::EntryProgress(step));
                    }
                });
            }
        })
        .detach();
    }

    /// The engine moves on. Its return to rest does not bring the old QR code
    /// back to the screen: the arrival or the failure follows at once.
    pub(super) fn qr_progress(&mut self, progress: &SuiviEntree, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = &mut self.login.qr else { return };
        entry.phase = match progress {
            SuiviEntree::Qr { octets } => {
                let image = match crate::qr::image(octets) {
                    Ok(image) => image,
                    Err(error) => {
                        log::warn!("[Sion][connexion] QR code non dessiné : {error}");
                        return;
                    }
                };
                if let Some(old) = entry.image.replace(image) {
                    let _ = window.drop_image(old);
                }
                Phase::Scan
            }
            SuiviEntree::QrCode => {
                self.login.code.update(cx, |code, cx| {
                    code.set_value("", window, cx);
                    code.focus(window, cx);
                });
                // The person is looking at their phone: Sion waits for them in the
                // foreground.
                window.activate_window();
                Phase::Code { sent: false }
            }
            SuiviEntree::QrAutorisation { code } => Phase::Allow(code.clone()),
            SuiviEntree::QrFinalisation => Phase::Keys,
            _ => return,
        };
    }

    pub(super) fn send_qr_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let code = self.login.code.read(cx).value().to_string();
        let Some(entry) = self.login.qr.as_mut().filter(|entry| entry.phase == (Phase::Code { sent: false })) else {
            return;
        };
        if code.chars().count() != 2 {
            return;
        }
        entry.phase = Phase::Code { sent: true };
        #[cfg(debug_assertions)]
        if self.preview_mode {
            if code == "00" {
                self.backend.inject(Event::Failed { id: None, message: "M_SION_QR_CODE code incorrect".into() });
                return;
            }
            let steps = vec![(600, SuiviEntree::QrAutorisation { code: "K7PMQ2".into() }), (2500, SuiviEntree::QrFinalisation)];
            self.preview_qr(steps, cx);
            cx.spawn_in(window, async move |view, cx| {
                cx.background_executor().timer(Duration::from_millis(5000)).await;
                let _ = view.update_in(cx, |this, window, cx| {
                    if this.login.qr.is_none() {
                        return;
                    }
                    let (user, device) = ("@hugo:sion.test".to_owned(), "APERCU".to_owned());
                    this.compte = Some((user.clone(), device.clone()));
                    this.connection = EtatConnexion::Connecte { utilisateur: user, appareil: device, navigateur: true };
                    this.login.suspension_checked = true;
                    this.login_connected(None, window, cx);
                    cx.notify();
                });
            })
            .detach();
            return;
        }
        let _ = window;
        self.backend.send_qr_code(code);
    }

    /// Open session: the arrival screen replaces the QR code.
    pub(super) fn qr_arrived(&mut self, window: &mut Window) {
        if let Some(entry) = &mut self.login.qr {
            entry.phase = Phase::Arrived;
            if let Some(image) = entry.image.take() {
                let _ = window.drop_image(image);
            }
        }
    }

    /// End without a sign-in; `true` when a QR code was on its way.
    pub(super) fn qr_closed(&mut self, window: &mut Window) -> bool {
        let Some(entry) = self.login.qr.take() else { return false };
        if let Some(image) = entry.image {
            let _ = window.drop_image(image);
        }
        true
    }

    pub(super) fn leave_qr_arrival(&mut self, new_key: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.login.qr.as_ref().is_some_and(QrEntry::arrived) {
            return;
        }
        self.login.qr = None;
        if new_key {
            self.act(UiAction::Form(FormKind::RecoveryKey, String::new()), window, cx);
        } else {
            // Invitation link received during the sign-in.
            self.open_pending_link(window, cx);
        }
    }

    /// "Sign in with your phone" button, at the top of the form.
    pub(super) fn qr_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let enabled = !self.login_working();
        let base = if enabled {
            self.filled_control("login-qr", UiAction::Entry(EntryAction::Qr), cx)
        } else {
            div().id("login-qr").flex().items_center().justify_center().bg(p.highest).text_color(p.muted)
        };
        base.relative()
            .w_full()
            .h(px(50.))
            .gap(px(10.))
            .rounded_full()
            .text_size(px(16.))
            .font_weight(FontWeight::MEDIUM)
            .child(Icon::new(IconName::QrCode).size(px(20.)))
            .child(t("entry.qr.button"))
            .child(self.record_bounds("login-qr"))
            .into_any_element()
    }

    pub(super) fn qr_rows(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(entry) = &self.login.qr else { return Vec::new() };
        match entry.phase.clone() {
            Phase::Preparing | Phase::Scan => self.qr_scan_rows(entry.image.clone(), cx),
            Phase::Code { sent } => self.qr_code_rows(sent, cx),
            Phase::Allow(code) => {
                let note = (!code.is_empty()).then(|| t_args("entry.qr.allowCode", &[("code", code)]));
                self.qr_waiting_rows(IconName::Smartphone, "entry.qr.allowTitle", "entry.qr.allowText", note, true, cx)
            }
            Phase::Keys => self.qr_waiting_rows(IconName::Key, "entry.qr.keysTitle", "entry.qr.keysText", None, false, cx),
            Phase::Arrived => self.qr_arrival_rows(cx),
        }
    }

    fn qr_scan_rows(&self, image: Option<Arc<RenderImage>>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = self.palette;
        let steps = ["entry.qr.step1", "entry.qr.step2", "entry.qr.step3"];
        let code = div()
            .relative()
            .size(px(QR_SIZE))
            .flex_shrink_0()
            .p(px(10.))
            .rounded(px(16.))
            .bg(if image.is_some() { gpui::white() } else { p.high })
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(14.))
            .text_color(p.muted)
            .map(|d| match image {
                Some(image) => d.child(img(image).size_full().object_fit(ObjectFit::Contain)),
                None => d.child(t("entry.qr.preparing")),
            })
            .child(self.record_bounds("login-qr-image"));
        vec![
            self.entry_title(t("entry.qr.title"), Some(t("entry.qr.subtitle"))),
            code.into_any_element(),
            div()
                .relative()
                .flex()
                .flex_col()
                .gap(px(12.))
                .children(steps.into_iter().enumerate().map(|(index, key)| {
                    div()
                        .flex()
                        .items_start()
                        .gap(px(12.))
                        .child(
                            div()
                                .size(px(26.))
                                .flex_shrink_0()
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .bg(p.accent_container)
                                .text_color(p.on_accent_container)
                                .text_size(px(13.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child((index + 1).to_string()),
                        )
                        .child(div().flex_1().min_w_0().pt(px(2.)).child(t(key)))
                }))
                .child(self.record_bounds("login-qr-steps"))
                .into_any_element(),
            div()
                .flex()
                .child(self.entry_link("login-cancel", t("entry.qr.password"), UiAction::Entry(EntryAction::Cancel), cx))
                .into_any_element(),
        ]
    }

    fn qr_code_rows(&self, sent: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = self.palette;
        let filled = self.login.code.read(cx).value().chars().count() == 2;
        let label = if sent { t("common.checking") } else { t("common.continue") };
        let button = self.entry_button("login-qr-send", label, UiAction::Entry(EntryAction::QrCode), filled && !sent, cx);
        vec![
            self.entry_title(t("entry.qr.codeTitle"), Some(t("entry.qr.codeText"))),
            div()
                .relative()
                .flex()
                .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                    if event.keystroke.key == "enter" {
                        this.send_qr_code(window, cx);
                        cx.notify();
                    }
                }))
                .child(OtpInput::new(&self.login.code).groups(1).with_size(px(72.)).disabled(sent))
                .child(self.record_bounds("login-qr-code"))
                .into_any_element(),
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(button)
                .child(div().text_size(px(13.)).text_color(p.muted).child(t("entry.qr.codeNote")))
                .into_any_element(),
            div()
                .flex()
                .child(self.entry_link("login-cancel", t("common.cancel"), UiAction::Entry(EntryAction::Cancel), cx))
                .into_any_element(),
        ]
    }

    fn qr_waiting_rows(
        &self,
        icon: IconName,
        title: &str,
        text: &str,
        note: Option<String>,
        cancel: bool,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut rows = vec![self.waiting_head(icon, t(title), t(text))];
        rows.extend(note.map(|note| div().text_size(px(15.)).child(note).into_any_element()));
        if cancel {
            let link = self.entry_link("login-cancel", t("common.cancel"), UiAction::Entry(EntryAction::Cancel), cx);
            rows.push(div().flex().child(link).into_any_element());
        }
        rows
    }

    fn qr_arrival_rows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = self.palette;
        let subtitle = t_args("entry.qr.doneText", &[("user", self.user_id().to_owned())]);
        let checks = ["entry.qr.doneKeys", "entry.qr.doneMessages", "entry.qr.doneRecovery"];
        vec![
            self.entry_title(t("entry.qr.doneTitle"), Some(&subtitle)),
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .children(checks.into_iter().map(|key| {
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .child(Icon::new(IconName::Check).size(px(18.)).text_color(p.green))
                        .child(div().flex_1().min_w_0().child(t(key)))
                }))
                .into_any_element(),
            self.entry_button("login-qr-open", t("entry.qr.open"), UiAction::Entry(EntryAction::QrDone(false)), true, cx),
            div()
                .relative()
                .flex()
                .flex_col()
                .items_start()
                .gap(px(4.))
                .p(px(16.))
                .rounded(px(16.))
                .bg(p.high)
                .child(div().text_size(px(16.)).font_weight(FontWeight::MEDIUM).child(t("entry.qr.lostTitle")))
                .child(div().text_color(p.muted).child(t("entry.qr.lostText")))
                .child(self.entry_link("login-qr-new-key", t("entry.qr.newKey"), UiAction::Entry(EntryAction::QrDone(true)), cx))
                .child(self.record_bounds("login-qr-lost"))
                .into_any_element(),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::rendezvous_servers;

    #[test]
    fn the_typed_server_comes_first_and_sion_backs_it_up() {
        assert_eq!(rendezvous_servers("ecole.test"), ["ecole.test", "https://sionchat.fr"]);
        assert_eq!(rendezvous_servers("sionchat.fr"), ["sionchat.fr"]);
        assert_eq!(rendezvous_servers(" "), ["https://sionchat.fr"]);
    }
}
