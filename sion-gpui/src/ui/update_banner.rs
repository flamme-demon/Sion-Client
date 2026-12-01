//! Mise à jour du client (`updater.rs`) : bannière en haut de la fenêtre,
//! comme UpdateBanner.tsx, et carte « Mises à jour » de Paramètres → Avancé.
//!
//! La recherche part 20 s après le démarrage puis toutes les heures ; elle ne
//! se montre que si une version est proposée. « Plus tard » masque la bannière
//! pour cette version seulement ; la carte d'Avancé la garde accessible.
use super::*;
use crate::updater::UpdateInfo;

const CHECK_DELAY: Duration = Duration::from_secs(20);
const CHECK_INTERVAL: Duration = Duration::from_secs(60 * 60);

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) enum UpdatePhase {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Downloading {
        downloaded: u64,
        total: Option<u64>,
    },
    Installing,
    Failed(String),
}

#[derive(Default)]
pub(super) struct UpdateState {
    pub(super) info: Option<UpdateInfo>,
    pub(super) phase: UpdatePhase,
    /// Version dont la bannière a été écartée (« Plus tard »).
    pub(super) dismissed: Option<String>,
    /// Lancé depuis son AppImage ou son installation Windows : mise à jour en
    /// place possible. Sinon, « Télécharger » ouvre la release.
    pub(super) installable: bool,
}

impl UpdateState {
    pub(super) fn detect() -> Self {
        Self {
            installable: crate::updater::installation().is_some(),
            ..Self::default()
        }
    }

    fn busy(&self) -> bool {
        matches!(
            self.phase,
            UpdatePhase::Checking | UpdatePhase::Downloading { .. } | UpdatePhase::Installing
        )
    }

    fn installing(&self) -> bool {
        matches!(self.phase, UpdatePhase::Downloading { .. } | UpdatePhase::Installing)
    }
}

fn megabytes(bytes: u64) -> String {
    t_args(
        "gpui.update.megabytes",
        &[("value", format!("{:.1}", bytes as f64 / 1_000_000.))],
    )
}

impl SionApp {
    /// Recherche automatique : au démarrage puis toutes les heures. Les
    /// contrôles isolés (Xvfb) ne touchent pas au réseau.
    pub(super) fn start_update_checks(cx: &mut Context<Self>) {
        let testing = crate::updater::testing();
        if std::env::var_os("SION_GPUI_HEADLESS").is_some() && !testing {
            return;
        }
        cx.spawn(async move |view, cx| {
            let delay = if testing { Duration::from_secs(1) } else { CHECK_DELAY };
            cx.background_executor().timer(delay).await;
            loop {
                if view.update(cx, |app, _| app.check_updates(false)).is_err() {
                    break;
                }
                cx.background_executor().timer(CHECK_INTERVAL).await;
            }
        })
        .detach();
    }

    pub(super) fn check_updates(&mut self, manual: bool) {
        if self.update.busy() {
            return;
        }
        if manual {
            self.update.phase = UpdatePhase::Checking;
        }
        self.backend.dispatch(Action::UpdateCheck {
            beta: self.preferences.beta_updates,
            manual,
        });
    }

    pub(super) fn install_update(&mut self) {
        let Some(info) = self.update.info.clone() else {
            return;
        };
        if self.update.busy() {
            return;
        }
        if !self.update.installable {
            let _ = open::that_detached(&info.release_url);
            return;
        }
        self.update.phase = UpdatePhase::Downloading {
            downloaded: 0,
            total: (info.package_size > 0).then_some(info.package_size),
        };
        self.backend.dispatch(Action::UpdateInstall(info));
    }

    pub(super) fn dismiss_update(&mut self) {
        self.update.dismissed = self.update.info.as_ref().map(|info| info.version.clone());
        if matches!(self.update.phase, UpdatePhase::Failed(_)) {
            self.update.phase = UpdatePhase::Idle;
        }
    }

    pub(super) fn open_update_notes(&self) {
        if let Some(info) = &self.update.info {
            let _ = open::that_detached(&info.release_url);
        }
    }

    pub(super) fn set_beta_updates(&mut self, enabled: bool) {
        self.preferences.beta_updates = enabled;
        self.persist();
        // Désactiver n'impose pas de rétrograder : seule la proposition change.
        if !enabled && self.update.info.as_ref().is_some_and(|i| i.channel != "stable") {
            self.update.info = None;
        }
        self.check_updates(true);
    }

    /// Événements de mise à jour ; `true` s'ils sont traités ici.
    pub(super) fn receive_update(&mut self, event: &Event, cx: &mut Context<Self>) -> bool {
        match event {
            Event::UpdateChecked { manual, result } => {
                // Une recherche ne remplace jamais une installation en cours.
                if self.update.installing() {
                    return true;
                }
                match result {
                    Ok(info) => {
                        self.update.phase = if info.is_none() && *manual {
                            UpdatePhase::UpToDate
                        } else {
                            UpdatePhase::Idle
                        };
                        self.update.info = info.clone();
                        if info.is_some() && crate::updater::test_autoinstall() {
                            self.install_update();
                        }
                    }
                    Err(error) if *manual => self.update.phase = UpdatePhase::Failed(error.clone()),
                    Err(_) => {}
                }
            }
            Event::UpdateProgress { downloaded, total } => {
                self.update.phase = UpdatePhase::Downloading {
                    downloaded: *downloaded,
                    total: *total,
                };
            }
            Event::UpdateInstalled(Ok(())) => {
                // La nouvelle version est lancée et attend notre sortie.
                self.update.phase = UpdatePhase::Installing;
                cx.spawn(async move |_, cx| {
                    let _ = cx.update(|cx| cx.quit());
                })
                .detach();
            }
            Event::UpdateInstalled(Err(error)) => {
                self.update.phase = UpdatePhase::Failed(error.clone());
                self.update.dismissed = None;
            }
            _ => return false,
        }
        cx.notify();
        true
    }

    fn update_message(&self) -> Option<String> {
        let version = || {
            self.update
                .info
                .as_ref()
                .map(|info| info.version.clone())
                .unwrap_or_default()
        };
        Some(match &self.update.phase {
            UpdatePhase::Checking => t("update.checking").into(),
            UpdatePhase::UpToDate => t("update.upToDate").into(),
            UpdatePhase::Downloading { .. } => t_args("update.downloading", &[("version", version())]),
            UpdatePhase::Installing => t("update.installing").into(),
            UpdatePhase::Failed(error) => format!("{} {error}", t("update.failed")),
            UpdatePhase::Idle if self.update.info.is_some() => {
                t_args("update.available", &[("version", version())])
            }
            UpdatePhase::Idle => return None,
        })
    }

    fn update_secondary(
        &self,
        id: &'static str,
        label: impl Into<SharedString>,
        action: UiAction,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        self.bare_control(id, action, cx)
            .px(px(12.))
            .py(px(6.))
            .rounded(px(10.))
            .border_1()
            .border_color(p.outline)
            .text_color(p.text)
            .text_size(px(13.))
            .hover(move |style| style.bg(p.high))
            .child(label.into())
            .child(self.record_bounds(id))
    }

    /// Ligne de progression : « 12,3 Mo / 140,0 Mo » et barre.
    fn update_progress(&self) -> Option<Div> {
        let UpdatePhase::Downloading { downloaded, total } = self.update.phase else {
            return None;
        };
        let p = self.palette;
        let transfer = match total {
            Some(total) if total > 0 => t_args(
                "update.transfer",
                &[("downloaded", megabytes(downloaded)), ("total", megabytes(total))],
            ),
            _ => t_args("update.received", &[("downloaded", megabytes(downloaded))]),
        };
        let fraction = total
            .filter(|total| *total > 0)
            .map(|total| (downloaded as f32 / total as f32).clamp(0., 1.))
            .unwrap_or(0.3);
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(div().text_size(px(12.)).text_color(p.muted).child(transfer))
                .child(
                    div()
                        .h(px(4.))
                        .w_full()
                        .rounded_full()
                        .bg(p.high)
                        .child(div().h_full().w(relative(fraction)).rounded_full().bg(p.accent)),
                ),
        )
    }

    /// Boutons communs à la bannière et à la carte d'Avancé.
    fn update_buttons(&self, banner: bool, cx: &mut Context<Self>) -> Div {
        let mut row = div().flex().flex_wrap().items_center().gap(px(8.));
        let Some(_) = &self.update.info else {
            return row;
        };
        if self.update.busy() {
            return row;
        }
        let primary = if self.update.installable {
            t("update.installRelaunch")
        } else {
            t("update.download")
        };
        let id = if banner { "update-banner-install" } else { "update-card-install" };
        row = row.child(
            self.filled_button(id, primary.to_owned(), UiAction::UpdateInstall, cx)
                .child(self.record_bounds(id)),
        );
        row = row.child(self.update_secondary(
            if banner { "update-banner-notes" } else { "update-card-notes" },
            t("update.notes").to_owned(),
            UiAction::UpdateNotes,
            cx,
        ));
        if banner {
            row = row.child(self.update_secondary(
                "update-banner-later",
                t("update.later").to_owned(),
                UiAction::UpdateLater,
                cx,
            ));
        }
        row
    }

    pub(super) fn render_update_banner(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(info) = self.update.info.clone() else {
            return div().into_any_element();
        };
        let active = self.update.installing() || matches!(self.update.phase, UpdatePhase::Failed(_));
        if !active && self.update.dismissed.as_deref() == Some(info.version.as_str()) {
            return div().into_any_element();
        }
        let Some(message) = self.update_message() else {
            return div().into_any_element();
        };
        let p = self.palette;
        // Même place que le bandeau d'erreur (centre de la zone de contenu,
        // sous l'en-tête du salon), et juste sous lui quand il est affiché.
        let (left, mut top, width) = self.error_banner_geometry(window);
        if self.error.is_some() {
            if let Some(error) = self.module_bounds.borrow().get("global-error") {
                top = top.max(f32::from(error.bottom()) + 8.);
            }
        }
        let mut card = div()
            .id("update-banner")
            .absolute()
            .top(px(top))
            .left(px(left))
            .w(px(width))
            .rounded(px(14.))
            .bg(p.accent_container)
            .text_color(p.on_accent_container)
            .shadow_lg()
            .occlude()
            .px(px(14.))
            .py(px(10.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .text_size(px(13.));
        if info.channel != "stable" {
            card = card.child(
                div()
                    .text_size(px(11.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t(&format!("update.channel.{}", info.channel)).to_owned()),
            );
        }
        card = card.child(div().child(message));
        if let Some(progress) = self.update_progress() {
            card = card.child(progress);
        }
        if matches!(self.update.phase, UpdatePhase::Failed(_)) {
            card = card.child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(self.update_secondary(
                        "update-banner-manual",
                        t("update.manual").to_owned(),
                        UiAction::UpdateNotes,
                        cx,
                    ))
                    .child(self.update_secondary(
                        "update-banner-later",
                        t("update.later").to_owned(),
                        UiAction::UpdateLater,
                        cx,
                    )),
            );
        } else {
            card = card.child(self.update_buttons(true, cx));
        }
        card.child(self.record_bounds("update-banner")).into_any_element()
    }

    /// Contenu de la carte « Mises à jour » de Paramètres → Avancé.
    pub(super) fn render_update_card_body(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let beta = self.preferences.beta_updates;
        let toggle_hover = if beta { self.hover_fill(p.accent) } else { p.highest };
        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(div().text_size(px(14.)).child(t("update.experimental").to_owned()))
                            .child(
                                div()
                                    .pt(px(4.))
                                    .text_size(px(12.))
                                    .line_height(relative(1.5))
                                    .text_color(p.muted)
                                    .child(t("update.experimentalHint").to_owned()),
                            ),
                    )
                    .child(
                        self.bare_control("update-beta", UiAction::UpdateBeta(!beta), cx)
                            .relative()
                            .w(px(44.))
                            .h(px(24.))
                            .rounded_full()
                            .bg(if beta { p.accent } else { p.high })
                            .hover(move |style| style.bg(toggle_hover))
                            .child(
                                div()
                                    .absolute()
                                    .top(px(3.))
                                    .left(px(if beta { 23. } else { 3. }))
                                    .size(px(18.))
                                    .rounded_full()
                                    .bg(if beta { p.on_accent } else { p.muted }),
                            )
                            .child(self.record_bounds("update-beta")),
                    ),
            );
        if let Some(message) = self.update_message() {
            let failed = matches!(self.update.phase, UpdatePhase::Failed(_));
            body = body.child(
                div()
                    .text_size(px(13.))
                    .text_color(if failed { p.error } else { p.text })
                    .child(message),
            );
        }
        if let Some(progress) = self.update_progress() {
            body = body.child(progress);
        }
        if self.update.info.is_some() && !self.update.installable {
            body = body.child(self.caption(t("gpui.update.notPackaged").to_owned()));
        }
        let mut buttons = self.update_buttons(false, cx);
        if !self.update.busy() {
            buttons = buttons.child(self.update_secondary(
                "update-check",
                t("update.check").to_owned(),
                UiAction::UpdateCheck,
                cx,
            ));
        }
        body.child(buttons)
    }
}
