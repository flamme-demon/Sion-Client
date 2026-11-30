//! Bannière de vérification persistante (VerificationBanner.tsx).
//!
//! Elle vit dans la barre, au-dessus de la carte de profil, et signale une
//! demande venue d'un autre appareil sans qu'il faille ouvrir Compte →
//! Sécurité. En rail, une pastille la remplace et un clic déploie la barre.
use super::*;

impl SionApp {
    pub(super) fn render_verification_banner(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(trust) = self.trust.clone() else {
            return div().into_any_element();
        };
        if !account_devices::verification_active(trust.etape) || self.verification_dismissed {
            return div().into_any_element();
        }
        let p = self.palette;
        let compact = self.preferences.layout.sidebar_mode != crate::layout::SidebarMode::Full;
        let viewport = window.viewport_size();
        let anchor = self
            .module_bounds
            .borrow()
            .get("profile")
            .copied()
            .unwrap_or(Bounds::new(
                point(px(12.), viewport.height - px(60.)),
                size(px(240.), px(48.)),
            ));
        // Le panneau Compte peut être ouvert : la bannière se pose alors en
        // haut de la barre, jamais par-dessus le bas de son contenu.
        let panel_open = self.overlay.as_ref().is_some_and(
            |overlay| matches!(&overlay.kind, OverlayKind::Page(page) if page.account_panel()),
        );
        let label = t("auth.incomingVerification");
        if compact {
            let width = 40.;
            let left = f32::from(anchor.left()) + (f32::from(anchor.size.width) - width) / 2.;
            let mut pill = div()
                .id("verification-banner-compact")
                .absolute()
                .left(px(left.max(4.)))
                .size(px(width))
                .rounded(px(12.))
                .bg(p.accent_container)
                .cursor_pointer()
                .flex()
                .items_center()
                .justify_center()
                .tooltip(|window, cx| {
                    gpui_component::tooltip::Tooltip::new(label.to_owned()).build(window, cx)
                })
                .on_click(cx.listener(|this, _, _window, cx| {
                    this.preferences.layout.sidebar_mode = crate::layout::SidebarMode::Full;
                    this.persist();
                    cx.notify();
                }))
                .child(div().size(px(10.)).rounded_full().bg(p.accent))
                .child(self.record_bounds("verification-banner-pill"));
            pill = if panel_open {
                pill.top(px(8.))
            } else {
                pill.bottom(px((f32::from(viewport.height - anchor.top()) + 8.).max(8.)))
            };
            return pill.into_any_element();
        }
        let width = f32::from(anchor.size.width).max(240.);
        let left =
            f32::from(anchor.left()).clamp(8., (f32::from(viewport.width) - width - 8.).max(8.));
        let mut body = div()
            .id("verification-banner")
            .absolute()
            .left(px(left))
            .w(px(width))
            .rounded(px(16.))
            .bg(p.accent_container)
            .text_color(p.on_accent_container)
            .occlude()
            .flex()
            .flex_col();
        body = if panel_open {
            body.top(px(8.))
        } else {
            body.bottom(px((f32::from(viewport.height - anchor.top()) + 8.).max(8.)))
        };
        let mut header = div()
            .id("verification-banner-toggle")
            .px(px(12.))
            .py(px(10.))
            .cursor_pointer()
            .flex()
            .items_center()
            .gap(px(8.))
            .on_click(cx.listener(|this, _, _window, cx| {
                this.verification_expanded = !this.verification_expanded;
                cx.notify();
            }))
            .child(
                div()
                    .flex_shrink_0()
                    .size(px(8.))
                    .rounded_full()
                    .bg(p.accent),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .line_height(relative(1.3))
                    .child(label.to_owned()),
            )
            .child(self.record_bounds("verification-banner-toggle"));
        header = header.child(
            self.bare_control("verification-dismiss", UiAction::DismissVerification, cx)
                .relative()
                .p(px(3.))
                .text_color(p.on_accent_container.opacity(0.7))
                .child(Icon::new(IconName::X).size(px(12.)))
                .child(self.record_bounds("verification-dismiss")),
        );
        body = body.child(header);
        if self.verification_expanded {
            let mut content = div().px(px(12.)).pb(px(12.)).flex().flex_col().gap(px(6.));
            match trust.etape {
                "requesting" | "waiting" => {
                    content = content
                        .child(self.caption(t("auth.crossDeviceWaiting")))
                        .child(self.button(
                            "verification-cancel",
                            t("auth.cancel"),
                            UiAction::Mutate(Mutation::CancelVerify, String::new(), Value::Null),
                            cx,
                        ));
                }
                "pret" => {
                    if let Some(image) = &self.verification_qr {
                        content = content.child(
                            div().flex().justify_center().child(
                                img(image.clone())
                                    .w(px(200.))
                                    .h(px(200.))
                                    .object_fit(ObjectFit::Contain),
                            ),
                        );
                    }
                    content = content
                        .child(self.caption(t("qr.verifyShowHint")))
                        .child(
                            self.button(
                                "verification-open",
                                t("auth.crossDeviceButton"),
                                UiAction::Page(Page::Security),
                                cx,
                            )
                            .primary()
                            .child(self.record_bounds("verification-open")),
                        )
                        .child(self.button(
                            "verification-emojis",
                            t("qr.verifyEmojis"),
                            UiAction::Mutate(Mutation::PreferEmojis, String::new(), Value::Null),
                            cx,
                        ))
                        .child(self.button(
                            "verification-cancel",
                            t("auth.cancel"),
                            UiAction::Mutate(Mutation::CancelVerify, String::new(), Value::Null),
                            cx,
                        ));
                }
                "qr-scanne" => {
                    content = content
                        .child(self.caption(t("qr.verifyScannedQuestion")))
                        .child(
                            self.button(
                                "verification-confirm",
                                t("qr.yes"),
                                UiAction::Mutate(Mutation::ConfirmQr, String::new(), Value::Null),
                                cx,
                            )
                            .primary(),
                        )
                        .child(self.button(
                            "verification-cancel",
                            t("qr.no"),
                            UiAction::Mutate(Mutation::CancelVerify, String::new(), Value::Null),
                            cx,
                        ));
                }
                "comparing" => {
                    content = content.child(self.caption(t("auth.crossDeviceCompare")));
                    let mut emojis = div().flex().flex_wrap().gap(px(6.)).justify_center();
                    for emoji in &trust.emojis {
                        emojis = emojis.child(
                            div()
                                .min_w(px(48.))
                                .p(px(4.))
                                .rounded(px(12.))
                                .bg(p.card)
                                .flex()
                                .flex_col()
                                .items_center()
                                .child(div().text_size(px(22.)).child(emoji.emoji.clone()))
                                .child(
                                    div()
                                        .text_size(px(9.))
                                        .text_color(p.muted)
                                        .child(emoji.name.clone()),
                                ),
                        );
                    }
                    content = content
                        .child(emojis)
                        .child(
                            self.button(
                                "verification-confirm",
                                t("auth.crossDeviceMatch"),
                                UiAction::Mutate(Mutation::ConfirmSas, String::new(), Value::Null),
                                cx,
                            )
                            .primary()
                            .child(self.record_bounds("verification-confirm")),
                        )
                        .child(
                            self.button(
                                "verification-reject",
                                t("auth.crossDeviceNoMatch"),
                                UiAction::Mutate(Mutation::RejectSas, String::new(), Value::Null),
                                cx,
                            )
                            .child(self.record_bounds("verification-reject")),
                        );
                }
                "confirmed" | "qr-attente" => {
                    content = content.child(self.caption(t("auth.crossDeviceConfirmed")));
                }
                "done" => {
                    content = content.child(self.caption(t("auth.crossDeviceDone")));
                }
                _ => {
                    if let Some(error) = &trust.erreur {
                        content = content.child(self.caption(error.clone()));
                    }
                    content = content.child(self.caption(t("auth.crossDeviceCancelled")));
                }
            }
            body = body.child(content.child(self.record_bounds("verification-banner-content")));
        }
        body = body.child(self.record_bounds("verification-banner"));
        body.into_any_element()
    }
}
