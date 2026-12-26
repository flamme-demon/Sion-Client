use super::*;

impl SionApp {
    /// Line of a list of the Account panel: icon, label (and its help
    /// sentence), possible value, chevron. The caller rounds the first and last
    /// lines of the card: GPUI clips as a rectangle, the hover would overflow
    /// the corners of the card.
    #[allow(clippy::too_many_arguments)]
    fn account_row(
        &self,
        id: &'static str,
        icon: IconName,
        label: impl Into<SharedString>,
        hint: Option<&'static str>,
        value: Option<String>,
        chevron: bool,
        action: UiAction,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let mut text = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(div().text_size(px(13.)).text_color(p.text).child(label.into()));
        if let Some(hint) = hint {
            text = text.child(div().text_size(px(11.)).text_color(p.outline).child(t(hint)));
        }
        let mut row = self
            .bare_control(id, action, cx)
            .relative()
            .w_full()
            .min_h(px(44.))
            .px(px(12.))
            .py(px(8.))
            .justify_start()
            .gap(px(12.))
            .rounded(px(0.))
            .line_height(relative(1.3))
            .hover(move |style| style.bg(p.highest))
            .child(div().flex().text_color(p.muted).child(Icon::new(icon).size(px(16.))))
            .child(text);
        if let Some(value) = value {
            row = row.child(div().text_size(px(12.)).text_color(p.outline).child(value));
        }
        if chevron {
            row = row.child(
                div()
                    .flex()
                    .text_color(p.outline)
                    .child(Icon::new(IconName::ChevronRight).size(px(14.))),
            );
        }
        row.child(self.record_bounds(id))
    }

    /// Pill of the veil of the banner (Change, Remove). The click stops there:
    /// it must not also open the picker of the banner below.
    fn account_banner_pill(
        &self,
        id: &'static str,
        label: &'static str,
        action: UiAction,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        // Fixed and equal width: the centre of the banner falls between the two
        // pills, on the banner itself (change).
        self.bare_control(id, action, cx)
            .relative()
            .w(px(84.))
            .h(px(28.))
            .rounded(px(14.))
            .bg(hsla(0., 0., 1., 0.16))
            .hover(|style| style.bg(hsla(0., 0., 1., 0.28)))
            .text_color(rgb(0xffffff))
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(t(label))
            .child(self.record_bounds(id))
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
            self.render_account_profile(window, cx)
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
                    // The crop editor is modal: a click in its window must not
                    // close the panel that opened it.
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
                        // Bottom margin in the scrolling content: without it
                        // the last card ("Current session" badge) would touch
                        // the edge of the panel and look cropped.
                        .child(div().pb(px(12.)).child(content)),
                ),
            )
            .child(self.record_bounds("account-popover"))
            .into_any_element()
    }

    /// Account panel: the profile card as the others see it (banner, avatar
    /// over it, name edited in place, identifier), the phone in one line, the
    /// Security list, then the sign-out and, discreet, the deletion of the
    /// account.
    pub(super) fn render_account_profile(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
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
        let user_id = self.user_id().to_owned();
        let avatar_url = self.profile_avatar.clone();
        let avatar_busy = self.avatar_uploading;

        // 3:1 banner at the top of the card. Set: a veil on hover offers Change
        // and Remove; a click elsewhere on the banner changes it. Empty: an
        // "Add a banner" slot.
        let mut banner = self
            .bare_control("account-banner", UiAction::ProfileBanner(false), cx)
            .relative()
            .w_full()
            .overflow_hidden()
            .rounded(px(0.))
            .rounded_t(px(14.))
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
                        .rounded_t(px(14.))
                        .object_fit(ObjectFit::Cover),
                );
            }
            let change = self.account_banner_pill(
                "account-change-banner",
                "common.change",
                UiAction::ProfileBanner(false),
                cx,
            );
            let remove = self.account_banner_pill(
                "account-remove-banner",
                "common.remove",
                UiAction::ProfileBanner(true),
                cx,
            );
            banner = banner.group("account-banner").child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded_t(px(14.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(8.))
                    .bg(hsla(0., 0., 0., 0.5))
                    .opacity(0.)
                    .group_hover("account-banner", |style| style.opacity(1.))
                    .child(change)
                    .child(remove)
                    .child(self.record_bounds("account-banner-hover")),
            );
        } else {
            // The text goes up a little: the avatar takes the bottom of the
            // slot.
            banner = banner
                .gap(px(6.))
                .pb(px(20.))
                .bg(p.card.opacity(0.6))
                .border_b_1()
                .border_dashed()
                .border_color(p.outline_variant)
                .text_size(px(12.))
                .text_color(p.outline)
                .hover(move |style| style.bg(p.card).text_color(p.text))
                .child(Icon::new(IconName::Plus).size(px(14.)))
                .child(
                    div()
                        .relative()
                        .child(t("account.addBanner"))
                        .child(self.record_bounds("account-banner-hint")),
                );
        }

        // 60 px avatar in a ring of the colour of the card, over the bottom of
        // the banner, with its pencil badge.
        let avatar = self
            .bare_control("account-avatar", UiAction::Avatar, cx)
            .absolute()
            .left(px(10.))
            .top(px(-34.))
            .size(px(68.))
            .rounded_full()
            .bg(p.high)
            .when(avatar_busy, |control| control.opacity(0.5))
            .tooltip(|window, cx| {
                gpui_component::tooltip::Tooltip::new(t("settings.changeAvatar")).build(window, cx)
            })
            .child(self.avatar_tile(avatar_url.as_deref(), &name, 60., true))
            .child(
                div()
                    .absolute()
                    .right(px(0.))
                    .bottom(px(0.))
                    .size(px(22.))
                    .rounded_full()
                    .border_2()
                    .border_color(p.high)
                    .bg(p.accent)
                    .text_color(p.on_accent)
                    .text_size(px(10.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(if avatar_busy {
                        div().child("…").into_any_element()
                    } else {
                        Icon::new(IconName::Pencil).size(px(11.)).into_any_element()
                    }),
            )
            .child(self.record_bounds("account-avatar"));
        let mut identity = div()
            .relative()
            .px(px(14.))
            .pb(px(14.))
            .flex()
            .flex_col()
            .child(avatar)
            .child(div().h(px(40.)));
        if let Some(input) = field {
            let changed = input.read(cx).value().as_ref() != name;
            let focused = input.read(cx).focus_handle(cx).is_focused(window);
            let mut row = div().flex().items_center().gap(px(6.)).child(
                // The name reads like a title and is edited in place: a
                // background on hover, an accent outline once the field is
                // active.
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .ml(px(-7.))
                    .px(px(6.))
                    .h(px(32.))
                    .flex()
                    .items_center()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(if focused { p.accent } else { hsla(0., 0., 0., 0.) })
                    .when(focused, |field| field.bg(p.highest))
                    .hover(move |style| style.bg(p.highest))
                    .font_family("Sion Heading")
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(
                        Input::new(&input)
                            .appearance(false)
                            .bordered(false)
                            .p_0()
                            .text_size(px(16.)),
                    )
                    .child(self.record_bounds("account-name")),
            );
            row = if changed {
                row.child(
                    self.bare_control("account-save-name", UiAction::SaveAccountName, cx)
                        .relative()
                        .h(px(28.))
                        .px(px(10.))
                        .rounded(px(8.))
                        .bg(p.accent)
                        .hover(|style| style.bg(self.hover_fill(p.accent)))
                        .text_color(p.on_accent)
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .when(self.name_saving, |button| button.opacity(0.6))
                        .child(if self.name_saving {
                            t("settings.saving")
                        } else {
                            t("common.save")
                        })
                        .child(self.record_bounds("account-save-name")),
                )
            } else {
                row.child(
                    div()
                        .flex()
                        .text_color(p.outline)
                        .child(Icon::new(IconName::Pencil).size(px(14.))),
                )
            };
            identity = identity.child(row);
        } else {
            identity = identity.child(
                div()
                    .font_family("Sion Heading")
                    .text_size(px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(name.clone()),
            );
        }
        identity = identity.child(
            div()
                .mt(px(2.))
                .flex()
                .items_center()
                .gap(px(2.))
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_size(px(12.))
                        .text_color(p.outline)
                        .child(user_id.clone()),
                )
                .child(
                    self.bare_control("account-copy-id", UiAction::Copy(user_id), cx)
                        .relative()
                        .size(px(24.))
                        .rounded(px(6.))
                        .text_color(p.outline)
                        .hover(move |style| style.bg(p.highest).text_color(p.text))
                        .tooltip(|window, cx| {
                            gpui_component::tooltip::Tooltip::new(t("gpui.account.copyId"))
                                .build(window, cx)
                        })
                        .child(Icon::new(IconName::Copy).size(px(13.)))
                        .child(self.record_bounds("account-copy-id")),
                ),
        );
        if avatar_busy {
            identity = identity.child(self.caption(t("settings.saving")));
        }
        if let Some((success, message)) = self.account_notice.clone() {
            identity = identity.child(
                div()
                    .relative()
                    .mt(px(4.))
                    .text_size(px(11.))
                    .text_color(if success { p.green } else { p.error })
                    .child(message)
                    .child(self.record_bounds("account-notice")),
            );
        }
        let profile = div()
            .relative()
            .w_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .rounded(px(14.))
            .bg(p.high)
            .child(banner)
            .child(identity)
            .child(self.record_bounds("account-profile-card"));

        // Phone: one line, the action is the line itself.
        let phone = self
            .bare_control(
                "account-phone",
                UiAction::Form(FormKind::LoginQr, String::new()),
                cx,
            )
            .relative()
            .w_full()
            .min_h(px(54.))
            .py(px(8.))
            .px(px(10.))
            .justify_start()
            .gap(px(10.))
            .rounded(px(14.))
            .border_1()
            .border_color(p.accent.opacity(0.3))
            .bg(p.accent.opacity(0.08))
            .hover(move |style| style.bg(p.accent.opacity(0.14)))
            .child(
                div()
                    .size(px(30.))
                    .flex_shrink_0()
                    .rounded(px(10.))
                    .bg(p.accent.opacity(0.14))
                    .text_color(p.accent)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Icon::new(IconName::Smartphone).size(px(18.))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .line_height(relative(1.3))
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .child(t("qr.phoneCardTitle")),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(p.muted)
                            .child(t("gpui.account.phoneHint")),
                    ),
            )
            .child(
                div()
                    .flex()
                    .text_color(p.outline)
                    .child(Icon::new(IconName::ChevronRight).size(px(14.))),
            )
            .child(self.record_bounds("account-phone"));

        // Security: one card, lines separated by a thin rule shifted under the
        // text.
        let divider = || div().h(px(1.)).ml(px(40.)).bg(p.highest);
        let ignored = data["ignored_count"].as_u64().unwrap_or(0).to_string();
        let security = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .pl(px(4.))
                    .text_size(px(11.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.outline)
                    .child(t("bienvenue.stepSecurity").to_uppercase()),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .rounded(px(14.))
                    .bg(p.high)
                    .child(
                        self.account_row(
                            "account-password",
                            IconName::Lock,
                            t("common.password"),
                            None,
                            None,
                            true,
                            UiAction::Form(FormKind::Password, String::new()),
                            cx,
                        )
                        .rounded_t(px(14.)),
                    )
                    .child(divider())
                    .child(self.account_row(
                        "account-security",
                        IconName::Key,
                        t("account.recoveryKey"),
                        Some("account.recoveryShort"),
                        None,
                        true,
                        UiAction::Page(Page::Security),
                        cx,
                    ))
                    .child(divider())
                    .child(self.account_row(
                        "account-devices",
                        IconName::Monitor,
                        t("account.devicesRow"),
                        None,
                        None,
                        true,
                        UiAction::Page(Page::Devices),
                        cx,
                    ))
                    .child(divider())
                    .child(
                        self.account_row(
                            "account-ignored",
                            IconName::Ban,
                            t("account.ignoredRow"),
                            None,
                            Some(ignored),
                            true,
                            UiAction::Page(Page::Ignored),
                            cx,
                        )
                        .rounded_b(px(14.)),
                    ),
            );

        // Neither "Administration" (the server has its own button in the
        // header, only visible to an administrator) nor "Layout": the layout
        // settings live in Settings → General.
        let logout = self
            .account_row(
                "account-logout",
                IconName::LogOut,
                t("gpui.ui.sign_out_of_this_client"),
                None,
                None,
                false,
                UiAction::Logout,
                cx,
            )
            .rounded(px(14.))
            .bg(p.high);
        // Deleting the account stays reachable but discreet: a red link under
        // the sign-out, which opens the confirmation.
        let delete = self
            .bare_control(
                "account-delete",
                UiAction::Form(FormKind::DeleteAccount, String::new()),
                cx,
            )
            .relative()
            .h(px(28.))
            .px(px(8.))
            .rounded(px(8.))
            .text_size(px(12.))
            .text_color(p.error)
            .hover(move |style| style.bg(p.error.opacity(0.1)))
            .child(t("gpui.account.deleteAccount"))
            .child(self.record_bounds("account-delete"));
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(profile)
            .child(phone)
            .child(security)
            .child(logout)
            .child(div().mt(px(-6.)).flex().child(delete))
            .into_any_element()
    }
}
