use super::*;

impl SionApp {
    /// Ligne de liste du panneau Compte : texte à gauche, 13 px, graisse
    /// normale, rayon 12 et contour 1 px comme AccountPopover.tsx — les
    /// pastilles centrées de `settings_small_button` restent aux réglages.
    pub(super) fn account_line_button(
        &self,
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        action: UiAction,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let id = id.into();
        let p = self.palette;
        self.bare_control(id.clone(), action, cx)
            .relative()
            .w_full()
            .min_w_0()
            .justify_start()
            .px(px(12.))
            .py(px(8.))
            .min_h(px(34.))
            .rounded(px(12.))
            .border_1()
            .border_color(p.outline_variant)
            .bg(p.high)
            .text_color(p.text)
            .text_size(px(13.))
            .font_weight(FontWeight::NORMAL)
            .child(
                div()
                    .relative()
                    .w_full()
                    .min_w_0()
                    .line_height(relative(1.3))
                    .child(label.into()),
            )
            .child(self.record_bounds(&id))
    }

    pub(super) fn render_account_popup(
        &mut self,
        page: Page,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let viewport = window.viewport_size();
        let anchor = self
            .module_bounds
            .borrow()
            .get("profile")
            .copied()
            .unwrap_or(Bounds::new(
                point(px(12.), viewport.height - px(60.)),
                size(px(56.), px(48.)),
            ));
        let compact = self.preferences.layout.sidebar_mode != crate::layout::SidebarMode::Full;
        let width = (if compact {
            320_f32
        } else {
            f32::from(anchor.size.width).max(240.)
        })
        .min(f32::from(viewport.width) - 16.);
        let left = (if compact {
            if self.preferences.layout.sidebar_side == "right" {
                f32::from(anchor.left()) - width - 8.
            } else {
                f32::from(anchor.right()) + 8.
            }
        } else {
            f32::from(anchor.left())
        })
        .clamp(8., (f32::from(viewport.width) - width - 8.).max(8.));
        let bottom = (if compact {
            16.
        } else {
            f32::from(viewport.height - anchor.top()) + 8.
        })
        .clamp(8., f32::from(viewport.height) - 120.);
        let height =
            (f32::from(viewport.height) - bottom - if compact { 64. } else { 8. }).max(100.);
        let mut content = div().flex().flex_col().gap(px(12.));
        if page != Page::Profile {
            content = content.child(self.settings_small_button(
                "account-back",
                t("gpui.ui.back_to_account"),
                UiAction::Page(Page::Profile),
                cx,
            ));
        }
        if let Some(error) = self
            .overlay
            .as_ref()
            .filter(|overlay| matches!(overlay.kind, OverlayKind::Page(_)))
            .and_then(|overlay| overlay.error.clone())
        {
            content = content.child(
                div()
                    .text_size(px(11.))
                    .text_color(p.error)
                    .child(error)
                    .child(self.record_bounds("account-error")),
            );
        }
        content = content.child(if page == Page::Profile {
            self.render_account_profile(cx)
        } else {
            self.render_settings(page, window, cx)
        });
        div()
            .id("account-popover")
            .absolute()
            .left(px(left))
            .bottom(px(bottom))
            .w(px(width))
            .max_h(px(height))
            .p(px(16.))
            .rounded(px(16.))
            .shadow_lg()
            .bg(p.card)
            .text_color(p.text)
            .occlude()
            .on_mouse_down_out(
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    // L'éditeur de recadrage est modal : un clic dans sa
                    // fenêtre ne doit pas refermer le panneau qui l'a ouvert.
                    if this.crop.is_some() {
                        return;
                    }
                    if !anchor.contains(&event.position) {
                        this.act(UiAction::Close, window, cx);
                    }
                }),
            )
            .child(
                self.with_scrollbar(
                    "account-scroll",
                    ScrollbarAxis::Vertical,
                    div()
                        .id("account-scroll")
                        .max_h(px((height - 32.).max(68.)))
                        .overflow_y_scroll()
                        .child(
                            div()
                                .mb(px(12.))
                                .text_size(px(12.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(t("settings.account").to_uppercase()),
                        )
                        // Marge basse dans le contenu défilant : sans elle la
                        // dernière carte (badge « Session actuelle ») arrivait
                        // collée au bord du panneau et paraissait rognée.
                        .child(div().pb(px(12.)).child(content)),
                ),
            )
            .child(self.record_bounds("account-popover"))
            .into_any_element()
    }

    pub(super) fn render_account_profile(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let data = self
            .overlay
            .as_ref()
            .map(|o| o.data.clone())
            .unwrap_or_default();
        let field = self
            .overlay
            .as_ref()
            .and_then(|o| o.fields.iter().find(|f| f.key == "name"))
            .map(|f| f.input.line_state().clone());
        let name = self
            .profile_name
            .clone()
            .unwrap_or_else(|| self.user_id().into());
        let avatar_url = self.profile_avatar.clone();
        let avatar = self.avatar_tile(avatar_url.as_deref(), &name, 36., true);
        let section = |key: &'static str| {
            div()
                .w_full()
                .flex_shrink_0()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(10.))
                .border_t_1()
                .border_color(p.outline_variant)
                .pt(px(14.))
                .child(
                    div()
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(t(key)),
                )
        };
        let phone = self
            .bare_control(
                "account-phone",
                UiAction::Form(FormKind::LoginQr, String::new()),
                cx,
            )
            .relative()
            .w_full()
            .flex_shrink_0()
            .justify_start()
            .gap(px(12.))
            .p(px(14.))
            .rounded(px(16.))
            .border_1()
            .border_color(p.accent.opacity(0.3))
            .bg(p.accent.opacity(0.08))
            .hover(|style| style.bg(p.accent.opacity(0.14)))
            .child(
                div()
                    .w(px(42.))
                    .h(px(48.))
                    .flex_shrink_0()
                    .rounded(px(12.))
                    .bg(p.accent.opacity(0.12))
                    .text_color(p.accent)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Icon::new(IconName::Smartphone).size(px(26.))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(t("qr.phoneCardTitle")),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(p.muted)
                            .line_height(relative(1.45))
                            .child(t("qr.phoneCardHint")),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.accent)
                            .child(t("qr.phoneCardAction")),
                    ),
            )
            .child(Icon::new(IconName::ChevronRight).size(px(14.)))
            .child(self.record_bounds("account-phone"));
        let mut profile = section("account.profileSection").border_t_0().pt_0();
        let avatar_busy = self.avatar_uploading;
        let avatar = div().relative().child(
            self.control("account-avatar", UiAction::Avatar, cx)
                .relative()
                .size(px(36.))
                .when(avatar_busy, |control| control.opacity(0.5))
                .tooltip(|window, cx| {
                    gpui_component::tooltip::Tooltip::new(t("settings.changeAvatar"))
                        .build(window, cx)
                })
                .child(avatar)
                // Badge crayon de AccountPopover.tsx : rien n'indiquait que
                // l'avatar s'édite.
                .child(
                    div()
                        .absolute()
                        .right(px(-2.))
                        .bottom(px(-2.))
                        .size(px(16.))
                        .rounded_full()
                        .bg(p.accent)
                        .text_color(p.on_accent)
                        .text_size(px(9.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(if avatar_busy { "…" } else { "✎" }),
                )
                .child(self.record_bounds("account-avatar")),
        );
        let mut row = div().flex().items_center().gap(px(12.)).child(avatar);
        if let Some(input) = field {
            let changed = input.read(cx).value().as_ref() != name;
            row = row.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(self.caption(t("settings.displayName")))
                    .child(
                        div()
                            .relative()
                            .px(px(10.))
                            .py(px(4.))
                            .rounded(px(10.))
                            .border_1()
                            .border_color(p.outline_variant)
                            .bg(p.high)
                            .child(
                                Input::new(&input)
                                    .appearance(false)
                                    .bordered(false)
                                    .text_size(px(13.)),
                            )
                            .child(self.record_bounds("account-name")),
                    ),
            );
            profile = profile.child(row);
            if avatar_busy {
                profile = profile.child(self.caption(t("settings.saving")));
            }
            if changed {
                profile = profile.child(
                    self.settings_small_button(
                        "account-save-name",
                        if self.name_saving {
                            t("settings.saving")
                        } else {
                            t("settings.saveProfile")
                        },
                        UiAction::SaveAccountName,
                        cx,
                    )
                    .opacity(if self.name_saving { 0.6 } else { 1. }),
                );
            }
        } else {
            profile = profile.child(row);
        }
        if let Some((success, message)) = self.account_notice.clone() {
            profile = profile.child(
                div()
                    .text_size(px(11.))
                    .text_color(if success { p.green } else { p.error })
                    .child(message)
                    .child(self.record_bounds("account-notice")),
            );
        }
        profile = profile
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(self.caption(t("account.matrixId")))
                    .child(div().text_size(px(12.)).child(self.user_id().to_owned())),
            )
            .child(self.caption(t("account.banner")));
        let mut banner = self
            .control("account-banner", UiAction::ProfileBanner(false), cx)
            .relative()
            .w_full()
            .flex_shrink_0()
            .rounded(px(10.))
            .overflow_hidden()
            .border_1()
            .border_color(p.outline_variant)
            .bg(p.high)
            .text_size(px(11.))
            .text_color(p.muted)
            .when(self.banner_uploading, |banner| banner.opacity(0.5))
            .child(self.record_bounds("account-banner"));
        banner.style().aspect_ratio = Some(3.);
        if let Some(url) = data["banner"].as_str() {
            banner = banner.child(self.watch_image(url, 1024));
            if let Some(image) = self.images.get(url).cloned() {
                banner = banner.child(
                    img(image)
                        .absolute()
                        .inset_0()
                        .size_full()
                        .object_fit(ObjectFit::Cover),
                );
            }
            // Une bannière transparente laisserait voir le texte d'invite :
            // il ne revient qu'au survol, sur un voile qui masque l'image.
            banner = banner.group("account-banner").child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .p(px(8.))
                    .text_center()
                    .bg(hsla(0., 0., 0., 0.55))
                    .text_color(rgb(0xffffff))
                    .opacity(0.)
                    .group_hover("account-banner", |style| style.opacity(1.))
                    .child(t("account.bannerChange"))
                    .child(self.record_bounds("account-banner-hover")),
            );
        } else {
            banner = banner.child(
                div()
                    .p(px(8.))
                    .text_center()
                    .child(t("account.bannerChange"))
                    .child(self.record_bounds("account-banner-hint")),
            );
        }
        profile = profile.child(banner);
        if data["banner"].is_string() {
            profile = profile.child(self.settings_small_button(
                "account-remove-banner",
                t("account.bannerRemove"),
                UiAction::ProfileBanner(true),
                cx,
            ));
        }
        let security = section("account.securitySection")
            .child(self.account_line_button(
                "account-password",
                t("settings.changePassword"),
                UiAction::Form(FormKind::Password, String::new()),
                cx,
            ))
            .child(
                div()
                    .text_size(px(11.))
                    .line_height(relative(1.5))
                    .text_color(p.muted)
                    .child(t("account.recoveryHint")),
            )
            .child(self.account_line_button(
                "account-security",
                t("gpui.ui.renew_my_recovery_key"),
                UiAction::Page(Page::Security),
                cx,
            ))
            .child(self.account_line_button(
                "account-devices",
                t("account.devices"),
                UiAction::Page(Page::Devices),
                cx,
            ))
            .child(self.account_line_button(
                "account-ignored",
                t_args(
                    "account.ignoredUsers",
                    &[(
                        "count",
                        data["ignored_count"].as_u64().unwrap_or(0).to_string(),
                    )],
                ),
                UiAction::Page(Page::Ignored),
                cx,
            ));
        let deletion = section("account.deleteSection").child(
            self.account_line_button(
                "account-delete",
                t("account.deleteAccount"),
                UiAction::Form(FormKind::DeleteAccount, String::new()),
                cx,
            )
            .text_color(p.error),
        );
        let extra = div()
            .border_t_1()
            .border_color(p.outline_variant)
            .pt(px(14.))
            .flex()
            .flex_col()
            .gap(px(8.))
            // Ni « Administration » (le serveur a son bouton dédié dans
            // l'en-tête, visible seulement pour un administrateur) ni
            // « Disposition » (Tauri ne l'a pas dans le compte) : les réglages
            // de disposition vivent dans Paramètres → Général.
            .child(self.account_line_button(
                "account-logout",
                t("gpui.ui.sign_out_of_this_client"),
                UiAction::Logout,
                cx,
            ));
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(phone)
            .child(profile)
            .child(security)
            .child(deletion)
            .child(extra)
            .into_any_element()
    }
}
