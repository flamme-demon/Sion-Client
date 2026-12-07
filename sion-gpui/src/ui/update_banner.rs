//! Mise à jour du client (`updater.rs`) : carte épinglée en haut du centre
//! de téléchargements (downloads.rs), dont la pastille porte un point tant
//! qu'une version attend, et carte « Mises à jour » des Paramètres.
//!
//! La recherche part 20 s après le démarrage puis toutes les heures ; elle ne
//! se montre que si une version est proposée. « Plus tard » éteint le point
//! pour cette version seulement ; la carte reste dans le panneau et dans les
//! Paramètres.
//!
//! « Voir les nouveautés » ouvre les notes de la release dans une modale,
//! comme Tauri (Markdown GitHub) ; la page de la release reste à un clic.
use super::*;
use crate::updater::UpdateInfo;

const CHECK_DELAY: Duration = Duration::from_secs(20);
const CHECK_INTERVAL: Duration = Duration::from_secs(60 * 60);
/// Largeur de lecture des notes, comme la modale Tauri (650 px de contenu).
const NOTES_WIDTH: f32 = 700.;
/// Hauteur réellement allouée (son défilement en dépend), bornée par la fenêtre.
const NOTES_MAX_HEIGHT: f32 = 760.;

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
    /// Modale « Voir les nouveautés » ouverte.
    pub(super) notes_open: bool,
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

    pub(super) fn installing(&self) -> bool {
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

    /// Version proposée que l'utilisateur n'a pas écartée, ou installation
    /// en cours ou en échec : la pastille des téléchargements porte un point.
    pub(super) fn update_pending(&self) -> bool {
        let Some(info) = &self.update.info else {
            return false;
        };
        self.update.installing()
            || matches!(self.update.phase, UpdatePhase::Failed(_))
            || self.update.dismissed.as_deref() != Some(info.version.as_str())
    }

    pub(super) fn open_update_notes(&mut self) {
        self.update.notes_open = self.update.info.is_some();
    }

    pub(super) fn update_notes_open(&self) -> bool {
        self.update.notes_open && self.update.info.is_some()
    }

    pub(super) fn close_update_notes(&mut self) {
        self.update.notes_open = false;
    }

    /// Page GitHub de la release : depuis les notes, ou pour télécharger à la
    /// main après un échec.
    pub(super) fn open_update_release_page(&self) {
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
        let id = if banner { "downloads-update-install" } else { "update-card-install" };
        row = row.child(
            self.filled_button(id, primary.to_owned(), UiAction::UpdateInstall, cx)
                .child(self.record_bounds(id)),
        );
        row = row.child(self.update_secondary(
            if banner { "downloads-update-notes" } else { "update-card-notes" },
            t("update.notes").to_owned(),
            UiAction::UpdateNotes,
            cx,
        ));
        // « Plus tard » une seule fois : écartée, la version reste dans le
        // panneau sans point sur la pastille.
        if banner && self.update_pending() {
            row = row.child(self.update_secondary(
                "downloads-update-later",
                t("update.later").to_owned(),
                UiAction::UpdateLater,
                cx,
            ));
        }
        row
    }

    /// Carte de la version proposée, en tête du centre de téléchargements :
    /// canal, état, progression et actions (`Plus tard` éteint le point de
    /// la pastille sans retirer la carte).
    pub(super) fn render_update_card(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let info = self.update.info.clone()?;
        let message = self.update_message()?;
        let p = self.palette;
        let failed = matches!(self.update.phase, UpdatePhase::Failed(_));
        let mut card = div()
            .id("downloads-update")
            .relative()
            .rounded(px(14.))
            .bg(p.accent_container)
            .text_color(p.on_accent_container)
            .px(px(14.))
            .py(px(12.))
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
        card = card.child(div().font_weight(FontWeight::MEDIUM).child(message));
        if let Some(progress) = self.update_progress() {
            card = card.child(progress);
        }
        if failed {
            card = card.child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(self.update_secondary(
                        "downloads-update-manual",
                        t("update.manual").to_owned(),
                        UiAction::UpdateReleasePage,
                        cx,
                    ))
                    .child(self.update_secondary(
                        "downloads-update-later",
                        t("update.later").to_owned(),
                        UiAction::UpdateLater,
                        cx,
                    )),
            );
        } else {
            card = card.child(self.update_buttons(true, cx));
        }
        Some(card.child(self.record_bounds("downloads-update")).into_any_element())
    }

    /// Notes de la version proposée, au-dessus de tout le reste : titre,
    /// Markdown défilant, « Ouvrir la release » et « Fermer ». Échap, la
    /// croix et un clic sur le voile la referment.
    pub(super) fn render_update_notes(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(info) = self.update.info.clone().filter(|_| self.update.notes_open) else {
            self.forget_preview_bounds("update-notes-");
            return div().into_any_element();
        };
        let p = self.palette;
        let viewport = window.viewport_size();
        let view_width = f32::from(viewport.width);
        let view_height = f32::from(viewport.height);
        let width = NOTES_WIDTH.min((view_width - 32.).max(240.));
        let max_height = (view_height - 32.).max(240.);
        let height = (view_height * 0.8).min(NOTES_MAX_HEIGHT).clamp(240_f32.min(max_height), max_height);

        let mut title = div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_baseline()
            .gap(px(8.))
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.text)
                    .child(t("update.notes").to_owned()),
            )
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .text_size(px(12.))
                    .text_color(p.muted)
                    .child(format!("Sion {}", info.version)),
            );
        if info.channel != "stable" {
            title = title.child(
                div()
                    .flex_shrink_0()
                    .rounded(px(6.))
                    .px(px(6.))
                    .py(px(1.))
                    .bg(p.accent_container)
                    .text_color(p.on_accent_container)
                    .text_size(px(10.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t(&format!("update.channel.{}", info.channel)).to_owned()),
            );
        }
        let close_tip = t("update.close");
        let header = div()
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(20.))
            .py(px(14.))
            .border_b_1()
            .border_color(p.outline_variant)
            .child(title)
            .child(
                self.bare_control("update-notes-close", UiAction::UpdateNotesClose, cx)
                    .w(px(28.))
                    .h(px(28.))
                    .rounded(px(7.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(p.muted)
                    .hover(|style| style.bg(p.highest))
                    .tooltip(move |window, cx| {
                        gpui_component::tooltip::Tooltip::new(close_tip).build(window, cx)
                    })
                    .child(Icon::new(IconName::X).size(px(15.)))
                    .child(self.record_bounds("update-notes-close")),
            );

        // `flex_1` + `min_h_0` : la zone reçoit la hauteur de la carte et
        // défile ; les notes GitHub sont du Markdown (titres, listes, liens).
        let content = if info.notes.is_empty() {
            div()
                .text_size(px(14.))
                .text_color(p.muted)
                .child(t("update.noNotes").to_owned())
                .into_any_element()
        } else {
            TextView::markdown("update-notes-markdown", info.notes.clone())
                .selectable(true)
                .into_any_element()
        };
        let body = self.with_scrollbar(
            "update-notes-scroll",
            ScrollbarAxis::Vertical,
            div()
                .id("update-notes-scroll")
                .flex_1()
                .min_h_0()
                .w_full()
                .min_w_0()
                .overflow_y_scroll()
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .px(px(24.))
                        .py(px(18.))
                        .text_size(px(14.))
                        .line_height(relative(1.5))
                        .text_color(p.text)
                        .child(content)
                        .child(self.record_bounds("update-notes-markdown")),
                ),
        );

        let footer_button = |id: &'static str, label: &'static str, action: UiAction, cx: &mut Context<Self>| {
            self.bare_control(id, action, cx)
                .px(px(12.))
                .py(px(7.))
                .rounded(px(8.))
                .bg(p.highest)
                .text_color(p.text)
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .hover(|style| style.bg(p.high))
                .child(label)
                .child(self.record_bounds(id))
        };
        let footer = div()
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(8.))
            .px(px(20.))
            .py(px(12.))
            .border_t_1()
            .border_color(p.outline_variant)
            .child(footer_button(
                "update-notes-release",
                t("update.releasePage"),
                UiAction::UpdateReleasePage,
                cx,
            ))
            .child(footer_button(
                "update-notes-dismiss",
                t("update.close"),
                UiAction::UpdateNotesClose,
                cx,
            ));

        // Position absolue calculée plutôt qu'un centrage flex, comme le
        // compte-rendu : centrées en flex, les puces Markdown restaient vides.
        let left = ((view_width - width) / 2.).max(8.);
        let top = ((view_height - height) / 2.).max(8.);
        self.modal_backdrop(
            "update-notes-backdrop",
            rgba(0x00000099),
            Some(|this, _, _| this.close_update_notes()),
            cx,
        )
        .child(
            div()
                .id("update-notes-card")
                .absolute()
                .left(px(left))
                .top(px(top))
                .w(px(width))
                .h(px(height))
                .flex()
                .flex_col()
                .rounded(px(18.))
                .border_1()
                .border_color(p.border)
                .bg(p.card)
                .text_color(p.text)
                .shadow_lg()
                .overflow_hidden()
                // Un clic dans la modale ne doit pas atteindre le voile qui ferme.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(self.record_bounds("update-notes-card"))
                .child(header)
                .child(body)
                .child(footer),
        )
        .into_any_element()
    }

    /// Contenu de la carte « Mises à jour » de Paramètres → Avancé.
    /// Rubrique « Mises à jour » de la fenêtre Paramètres : la version, son
    /// état et la vérification sur une carte, puis les versions
    /// expérimentales.
    pub(super) fn render_update_card_body(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let beta = self.preferences.beta_updates;
        let failed = matches!(self.update.phase, UpdatePhase::Failed(_));
        let status = self.update_message().unwrap_or_else(|| {
            t_args("update.current", &[("version", env!("CARGO_PKG_VERSION").into())])
        });
        let mut card = self
            .kit_panel("advanced-update-card")
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex_shrink_0()
                            .size(px(36.))
                            .rounded(px(11.))
                            .bg(p.accent)
                            .text_color(p.on_accent)
                            .font_family("Sion Heading")
                            .text_size(px(18.))
                            .font_weight(FontWeight::BOLD)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child("S"),
                    )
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
                                    .child(t_args(
                                        "gpui.settingsWindow.updateTitle",
                                        &[("version", env!("CARGO_PKG_VERSION").into())],
                                    )),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .line_height(relative(1.3))
                                    .text_color(if failed { p.error } else { p.outline })
                                    .child(status),
                            ),
                    )
                    .when(!self.update.busy(), |d| {
                        d.child(self.kit_icon_button(
                            "update-check",
                            IconName::RefreshCw,
                            UiAction::UpdateCheck,
                            Some("update.check"),
                            cx,
                        ))
                    }),
            );
        if let Some(progress) = self.update_progress() {
            card = card.child(progress);
        }
        if self.update.info.is_some() && !self.update.installable {
            card = card.child(self.caption(t("gpui.update.notPackaged").to_owned()));
        }
        if self.update.info.is_some() && !self.update.busy() {
            card = card.child(self.update_buttons(false, cx));
        }
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(self.kit_section(None).child(card))
            .child(self.kit_section(None).child(self.kit_group(
                "settings-update-beta-card",
                vec![self
                    .kit_switch_row(
                        "update-beta",
                        UiAction::UpdateBeta(!beta),
                        IconName::Zap,
                        t("update.experimental"),
                        Some(t("update.experimentalHint").into()),
                        beta,
                        true,
                        cx,
                    )
                    .into_any_element()],
            )))
    }
}
