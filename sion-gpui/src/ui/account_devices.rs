//! Appareils et sessions du compte, et logique pure du parcours QR.
//!
//! Le moteur sérialise `Appareil` en snake_case (`device_id`, `display_name`,
//! `last_seen_ts`) : c'est cette forme que la page doit lire, jamais le
//! camelCase de l'ancien client JS. Les décisions (appareil courant, ligne
//! supprimable, compte à rebours du QR) sont isolées ici pour être testées
//! sans interface.
use super::*;

/// Un appareil prêt à peindre.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct DeviceRow {
    pub id: String,
    pub name: String,
    pub last_seen_ts: Option<u64>,
    pub last_seen_ip: Option<String>,
    pub current: bool,
}

impl DeviceRow {
    /// Le bouton de suppression n'est proposé que sur un autre appareil
    /// identifié : Tauri documente la régression « on pouvait le supprimer
    /// soi-même » corrigée en 2.0 beta 2.
    pub(super) fn removable(&self) -> bool {
        !self.current && !self.id.is_empty()
    }
}

/// Lit la réponse de `Query::Devices` (tableau d'`Appareil` snake_case).
pub(super) fn parse_devices(data: &Value, current: &str) -> Vec<DeviceRow> {
    let Some(devices) = data.as_array() else {
        return Vec::new();
    };
    devices
        .iter()
        .filter_map(|device| {
            let id = device["device_id"].as_str().unwrap_or_default();
            if id.is_empty() {
                return None;
            }
            let display = device["display_name"]
                .as_str()
                .map(str::trim)
                .filter(|name| !name.is_empty());
            Some(DeviceRow {
                id: id.to_owned(),
                name: display.unwrap_or(id).to_owned(),
                last_seen_ts: device["last_seen_ts"].as_u64(),
                last_seen_ip: device["last_seen_ip"].as_str().map(str::to_owned),
                current: !current.is_empty() && id == current,
            })
        })
        .collect()
}

/// Tauri n'affiche « Aucune autre session active » que si la liste ne contient
/// rien d'autre que l'appareil courant.
pub(super) fn only_current_device(rows: &[DeviceRow]) -> bool {
    rows.iter().all(|row| row.current)
}

/// Libellé « Dernière activité : date » ; vide si le serveur ne l'a pas fourni.
pub(super) fn last_seen_label(timestamp: Option<u64>) -> String {
    timestamp
        .and_then(|timestamp| chrono::DateTime::from_timestamp_millis(timestamp as i64))
        .map(|date| {
            date.with_timezone(&chrono::Local)
                .format(t("gpui.fullDateTimeFormat"))
                .to_string()
        })
        .unwrap_or_default()
}

/// Les trois étapes numérotées de `ConnexionTelephoneModal.tsx`.
pub(super) const QR_STEPS: [&'static str; 3] =
    ["gpui.loginQr.step1", "gpui.loginQr.step2", "gpui.loginQr.step3"];

/// Secondes restantes avant expiration, arrondies au supérieur comme Tauri
/// (`Math.ceil`) ; jamais négatives.
pub(super) fn qr_remaining_seconds(expires_at: Option<i64>, now_ms: i64) -> u64 {
    match expires_at {
        Some(expires_at) if expires_at > now_ms => ((expires_at - now_ms) as u64).div_ceil(1000),
        _ => 0,
    }
}

/// Part de validité restante du QR (1 = tout neuf, 0 = expiré), pour la
/// barre sous le code. Sans date d'émission connue : pleine tant qu'il vaut.
pub(super) fn qr_progress(issued_at: Option<i64>, expires_at: Option<i64>, now_ms: i64) -> f32 {
    let Some(expires_at) = expires_at.filter(|&expires| expires > now_ms) else {
        return 0.;
    };
    match issued_at.filter(|&issued| issued < expires_at) {
        Some(issued) => ((expires_at - now_ms) as f32 / (expires_at - issued) as f32).clamp(0., 1.),
        None => 1.,
    }
}

/// « 2:05 » — minutes puis secondes sur deux chiffres.
pub(super) fn qr_time_label(seconds: u64) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// Une vérification est en cours (demande entrante ou flux lancé).
pub(super) fn verification_active(step: &str) -> bool {
    !matches!(
        step,
        "idle" | "done" | "cancelled" | "error" | "repos" | "termine" | "annule"
    )
}

impl SionApp {
    /// Page « Mes appareils et sessions » du panneau Compte.
    pub(super) fn render_account_devices(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let data = self
            .overlay
            .as_ref()
            .map(|overlay| overlay.data.clone())
            .unwrap_or_default();
        let current = self.compte().map_or("", |(_, appareil)| appareil);
        let rows = parse_devices(&data, current);
        let loading = self
            .overlay
            .as_ref()
            .is_some_and(|overlay| overlay.request.is_some());
        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(self.heading(t("gpui.ui.connected_devices")));
        if let Some((success, message)) = self.account_notice.clone() {
            body = body.child(
                div()
                    .text_size(px(11.))
                    .text_color(if success { p.green } else { p.error })
                    .child(message)
                    .child(self.record_bounds("account-notice")),
            );
        }
        if loading {
            body = body.child(self.caption(t("settings.loadingSessions")));
        } else if only_current_device(&rows) {
            body = body.child(self.caption(t("settings.noOtherSessions")));
        } else {
            for row in &rows {
                let mut card =
                    div()
                        .p(px(10.))
                        .rounded(px(12.))
                        .bg(p.high)
                        .border_1()
                        .border_color(if row.current { p.accent } else { p.high })
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(3.))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.))
                                        .min_w_0()
                                        .child(
                                            div()
                                                .text_size(px(12.))
                                                .font_weight(FontWeight::MEDIUM)
                                                .child(row.name.clone()),
                                        )
                                        .when(row.current, |line| {
                                            line.child(
                                                div()
                                                    .relative()
                                                    .flex_shrink_0()
                                                    .px(px(6.))
                                                    .py(px(1.))
                                                    .rounded(px(8.))
                                                    .bg(p.accent)
                                                    .text_color(p.on_accent)
                                                    .text_size(px(9.))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .child(t("settings.currentSession"))
                                                    .child(self.record_bounds(&format!(
                                                        "device-current-{}",
                                                        row.id
                                                    ))),
                                            )
                                        }),
                                )
                                .child(div().text_size(px(10.)).text_color(p.muted).child(
                                    format!("{} · {}", row.id, last_seen_label(row.last_seen_ts)),
                                )),
                        );
                if row.removable() {
                    let id = row.id.clone();
                    card = card.child(
                        self.bare_control(
                            SharedString::from(format!("device-remove-{id}")),
                            UiAction::Form(FormKind::RemoveDevice, id.clone()),
                            cx,
                        )
                        .relative()
                        .p(px(4.))
                        .text_color(p.error)
                        .hover(|style| style.bg(p.error.opacity(0.12)))
                        .tooltip(|window, cx| {
                            gpui_component::tooltip::Tooltip::new(t("settings.deleteSession"))
                                .build(window, cx)
                        })
                        .child(Icon::new(IconName::Trash).size(px(14.)))
                        .child(self.record_bounds(&format!("device-remove-{id}"))),
                    );
                }
                body = body.child(
                    card.relative()
                        .child(self.record_bounds(&format!("device-row-{}", row.id))),
                );
            }
        }
        body.into_any_element()
    }

    /// Ferme la modale QR et oublie le mot de passe conservé.
    pub(super) fn close_login_qr(&mut self, window: &mut Window) {
        if let Some(image) = self.login_qr.take() {
            let _ = window.drop_image(image);
        }
        self.login_qr_password = None;
        self.login_qr_baseline = None;
        self.login_qr_connected = None;
        if self
            .overlay
            .as_ref()
            .is_some_and(|overlay| matches!(overlay.kind, OverlayKind::Form(FormKind::LoginQr)))
        {
            self.overlay = self.previous_overlay.take();
        }
    }

    /// QR factice de l'aperçu : même rendu que le vrai, aucun serveur.
    pub(super) fn preview_login_qr(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(debug_assertions)]
        {
            let payload =
                b"sion://connexion?v=1&s=https%3A%2F%2Fsion.test&u=%40apercu%3Asion.test&t=apercu";
            match crate::qr::image(payload) {
                Ok(image) => {
                    if let Some(old) = self.login_qr.take() {
                        let _ = window.drop_image(old);
                    }
                    let expires_at = chrono::Utc::now().timestamp_millis() + 210_000;
                    if let Some(overlay) = &mut self.overlay {
                        overlay.request = None;
                        overlay.error = None;
                        overlay.fields.clear();
                        overlay.data = json!({
                            "qr": true,
                            "expires_at": expires_at,
                            "issued_at": expires_at - 210_000,
                        });
                    }
                    self.login_qr = Some(image);
                    self.login_qr_baseline = Some(Vec::new());
                    self.login_qr_connected = None;
                    self.preview_settings_action("account-qr", "");
                    cx.notify();
                }
                Err(error) => self.set_error(error.to_string()),
            }
        }
        #[cfg(not(debug_assertions))]
        {
            let _ = (window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        DeviceRow, QR_STEPS, only_current_device, parse_devices, qr_remaining_seconds,
        qr_time_label, verification_active,
    };
    use serde_json::Value;

    #[test]
    fn les_appareils_lisent_les_cles_snake_case_du_moteur() {
        let data: Value = serde_json::from_str(
            r#"[
                {
                    "device_id": "APERCU",
                    "display_name": "Sion de bureau",
                    "last_seen_ts": 1700000000000,
                    "last_seen_ip": "192.0.2.10"
                },
                {
                    "device_id": "PHONE",
                    "last_seen_ts": 0
                }
            ]"#,
        )
        .unwrap();
        let rows = parse_devices(&data, "APERCU");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].id, "APERCU");
        assert_eq!(rows[0].name, "Sion de bureau");
        assert_eq!(rows[0].last_seen_ts, Some(1_700_000_000_000));
        assert_eq!(rows[0].last_seen_ip.as_deref(), Some("192.0.2.10"));
        assert!(rows[0].current);
        assert!(!rows[0].removable());
        assert_eq!(rows[1].name, "PHONE", "sans nom, l'identifiant fait foi");
        assert!(!rows[1].current);
        assert!(rows[1].removable());
    }

    #[test]
    fn un_appareil_courant_inconnu_ne_supprime_rien_et_ne_marque_rien() {
        let data: Value =
            serde_json::from_str(r#"[{"device_id": "A"}, {"nope": true}, {"device_id": ""}]"#)
                .unwrap();
        let rows = parse_devices(&data, "");
        assert_eq!(rows.len(), 1, "les entrées sans identifiant sont ignorées");
        assert!(!rows[0].current, "sans session connue, aucun badge");
        assert!(rows[0].removable());
        assert!(parse_devices(&Value::Array(Vec::new()), "A").is_empty());
        assert!(parse_devices(&Value::Null, "A").is_empty());
    }

    #[test]
    fn la_liste_ne_contient_que_l_appareil_courant() {
        let current = DeviceRow {
            id: "A".into(),
            name: "A".into(),
            last_seen_ts: None,
            last_seen_ip: None,
            current: true,
        };
        let other = DeviceRow {
            id: "B".into(),
            current: false,
            ..current.clone()
        };
        assert!(only_current_device(&[]));
        assert!(only_current_device(std::slice::from_ref(&current)));
        assert!(!only_current_device(&[current, other]));
    }

    #[test]
    fn le_compte_a_rebours_arrondit_et_s_arrete_a_zero() {
        let now = 1_000_000i64;
        assert_eq!(qr_remaining_seconds(Some(now + 90_000), now), 90);
        assert_eq!(qr_remaining_seconds(Some(now + 1), now), 1);
        assert_eq!(qr_remaining_seconds(Some(now), now), 0);
        assert_eq!(qr_remaining_seconds(Some(now - 5_000), now), 0);
        assert_eq!(qr_remaining_seconds(None, now), 0);
        assert_eq!(qr_time_label(125), "2:05");
        assert_eq!(qr_time_label(9), "0:09");
        assert_eq!(qr_time_label(0), "0:00");
    }

    #[test]
    fn la_barre_du_qr_suit_le_temps_restant() {
        assert_eq!(super::qr_progress(Some(0), Some(200_000), 100_000), 0.5);
        assert_eq!(super::qr_progress(Some(0), Some(200_000), 0), 1.);
        assert_eq!(super::qr_progress(Some(0), Some(200_000), 250_000), 0.);
        assert_eq!(super::qr_progress(None, Some(200_000), 100_000), 1.);
        assert_eq!(super::qr_progress(Some(0), None, 0), 0.);
    }

    #[test]
    fn les_trois_etapes_du_qr_sont_numerotees() {
        assert_eq!(QR_STEPS.len(), 3);
        assert_eq!(QR_STEPS[0], "gpui.loginQr.step1");
        assert_eq!(QR_STEPS[1], "gpui.loginQr.step2");
        assert_eq!(QR_STEPS[2], "gpui.loginQr.step3");
    }

    #[test]
    fn une_demande_entrante_est_active_jusqu_a_son_terme() {
        assert!(verification_active("requesting"));
        assert!(verification_active("waiting"));
        assert!(verification_active("pret"));
        assert!(verification_active("comparing"));
        assert!(verification_active("qr-scanne"));
        assert!(!verification_active("idle"));
        assert!(!verification_active("done"));
        assert!(!verification_active("cancelled"));
        assert!(!verification_active("error"));
    }
}
