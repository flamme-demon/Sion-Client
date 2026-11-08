use super::*;

impl SionApp {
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
                    if !anchor.contains(&event.position) {
                        this.act(UiAction::Close, window, cx);
                    }
                }),
            )
            .child(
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
                    .child(content),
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
            .map(|f| f.input.clone());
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
            .control(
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
            );
        let mut profile = section("account.profileSection").border_t_0().pt_0();
        let mut row = div().flex().items_center().gap(px(12.)).child(
            self.control("account-avatar", UiAction::Avatar, cx)
                .size(px(36.))
                .child(avatar),
        );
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
                            .h(px(36.))
                            .px(px(10.))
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
            if changed {
                profile = profile.child(self.settings_small_button(
                    "account-save-name",
                    t("settings.saveProfile"),
                    UiAction::SaveAccountName,
                    cx,
                ));
            }
        } else {
            profile = profile.child(row);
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
            .child(
                div()
                    .p(px(8.))
                    .text_center()
                    .child(t("account.bannerChange")),
            )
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
            .child(self.settings_small_button(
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
            .child(self.settings_small_button(
                "account-security",
                t("gpui.ui.renew_my_recovery_key"),
                UiAction::Page(Page::Security),
                cx,
            ))
            .child(self.settings_small_button(
                "account-devices",
                t("account.devices"),
                UiAction::Page(Page::Devices),
                cx,
            ))
            .child(self.settings_small_button(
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
            self.settings_small_button(
                "account-delete",
                t("account.deleteAccount"),
                UiAction::Form(FormKind::DeleteAccount, String::new()),
                cx,
            )
            .text_color(p.error),
        );
        let mut extra = div()
            .border_t_1()
            .border_color(p.outline_variant)
            .pt(px(14.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(self.settings_small_button(
                "profile-layout",
                t("profile.section.disposition"),
                UiAction::Page(Page::Layout),
                cx,
            ));
        if data["server_admin"].as_bool() == Some(true) {
            extra = extra.child(self.settings_small_button(
                "account-admin",
                t("gpui.ui.server_administration"),
                UiAction::Page(Page::Admin),
                cx,
            ));
        }
        extra = extra.child(self.settings_small_button(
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
