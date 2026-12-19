//! Fenêtre Administration, d'après la maquette A : navigation à gauche comme
//! les Paramètres (quatre rubriques du serveur, trois outils) et contenu de la
//! rubrique à droite. Elle remplace le panneau latéral de 280 px et ses
//! fenêtres « Gérer les permissions » et « Espaces, salons et MP ».
//!
//! Les requêtes, les tokens et le classement des salons restent dans
//! `admin_menu` : ce module ne fait que les présenter.
use super::*;
use crate::ui::settings_kit::{KitButton, Segment};

/// Rubriques de la navigation, dans l'ordre d'affichage.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(in crate::ui) enum AdminSection {
    #[default]
    Overview,
    Registrations,
    Accounts,
    Rooms,
}

impl AdminSection {
    pub(in crate::ui) const ALL: [AdminSection; 4] = [
        AdminSection::Overview,
        AdminSection::Registrations,
        AdminSection::Accounts,
        AdminSection::Rooms,
    ];

    /// Suffixe des clés de disposition et valeur publiée au harnais.
    pub(in crate::ui) fn id(self) -> &'static str {
        match self {
            Self::Overview => "overview",
            Self::Registrations => "registrations",
            Self::Accounts => "accounts",
            Self::Rooms => "rooms",
        }
    }

    fn title(self) -> &'static str {
        t(match self {
            Self::Overview => "gpui.adminWindow.sections.overview",
            Self::Registrations => "gpui.adminWindow.sections.registrations",
            Self::Accounts => "gpui.adminWindow.sections.accounts",
            Self::Rooms => "gpui.adminWindow.sections.rooms",
        })
    }

    fn icon(self) -> IconName {
        match self {
            Self::Overview => IconName::Activity,
            Self::Registrations => IconName::UserPlus,
            Self::Accounts => IconName::Users,
            Self::Rooms => IconName::Hash,
        }
    }
}

/// Filtre de la liste des comptes.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(in crate::ui) enum AccountFilter {
    #[default]
    All,
    Admins,
    Suspended,
}

impl AccountFilter {
    pub(in crate::ui) fn id(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Admins => "admins",
            Self::Suspended => "suspended",
        }
    }

    fn keeps(self, account: &Value) -> bool {
        match self {
            Self::All => true,
            Self::Admins => account["admin"] == true,
            Self::Suspended => account["suspended"] == true,
        }
    }
}

/// Nombre groupé par milliers (« 1 512 », « 1,512 »), espace insécable.
fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let separator = if crate::i18n::language() == "en" { ',' } else { '\u{a0}' };
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(separator);
        }
        out.push(c);
    }
    out
}

/// Initiale de la partie locale d'un identifiant Matrix.
fn initial(id: &str) -> String {
    local_name(id)
        .chars()
        .find(|c| c.is_alphanumeric())
        .map(|c| c.to_uppercase().collect())
        .unwrap_or_else(|| "?".into())
}

impl SionApp {
    /// Change de rubrique et charge ce qu'elle montre. Les recherches et les
    /// confirmations en ligne ne survivent pas au changement.
    pub(in crate::ui) fn open_admin_section(
        &mut self,
        section: AdminSection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.admin.open || !self.server_admin() || self.admin.deleting {
            return;
        }
        self.admin.section = section;
        self.admin.confirm_room = None;
        self.admin.search = None;
        self.admin.search_subscription = None;
        if matches!(section, AdminSection::Accounts | AdminSection::Rooms) {
            let rooms = section == AdminSection::Rooms;
            if rooms {
                self.admin.room_list = None;
                self.admin.room_rows.clear();
                self.admin.room_filter.clear();
            }
            let search = cx.new(|cx| {
                InputState::new(window, cx).placeholder(if rooms {
                    t("admin.actions.searchRooms")
                } else {
                    t("gpui.adminWindow.accounts.search")
                })
            });
            self.admin.search_subscription =
                Some(cx.subscribe(&search, |this, _, _: &InputEvent, cx| {
                    this.admin.confirm_room = None;
                    cx.notify();
                }));
            self.admin.search = Some(search);
            self.admin_read(if rooms {
                AdminRead::Rooms
            } else {
                AdminRead::Accounts
            });
            if rooms {
                self.admin_read_hierarchy();
            }
        }
        cx.notify();
    }

    pub(in crate::ui) fn render_admin_window(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        // Un champ détruit (recherche d'une rubrique quittée, formulaire de
        // token refermé, y compris après un envoi réussi) laisse le focus sur
        // un élément qui n'est plus rendu : Échap part alors de la racine de
        // la fenêtre, hors du contexte « Sion », et ne ferme plus rien. La
        // racine de l'application reprend le focus.
        if !self.focus.contains_focused(window, cx) {
            self.focus.focus(window, cx);
        }
        let viewport = window.viewport_size();
        let width = (viewport.width - px(48.)).min(px(880.)).max(px(320.));
        let height = (viewport.height - px(48.)).min(px(720.)).max(px(320.));
        let section = self.admin.section;
        let nav = self.render_admin_nav(section, cx);
        let header = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .pt(px(18.))
            .pb(px(10.))
            .pl(px(28.))
            .pr(px(16.))
            .flex_shrink_0()
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .font_family("Sion Heading")
                    .text_size(px(18.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_ellipsis()
                    .child(section.title())
                    .child(self.record_bounds("admin-title")),
            )
            .child(
                self.icon_control("close-admin", IconName::X, UiAction::Close, cx)
                    .relative()
                    .tooltip(|window, cx| {
                        gpui_component::tooltip::Tooltip::new(t("chat.close")).build(window, cx)
                    })
                    .child(self.record_bounds("close-admin")),
            );
        let body = match section {
            AdminSection::Overview | AdminSection::Registrations => {
                let content = if section == AdminSection::Overview {
                    self.admin_overview(cx)
                } else {
                    self.admin_registrations(cx)
                };
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(
                        self.with_scrollbar(
                            "admin",
                            ScrollbarAxis::Vertical,
                            div()
                                .id("admin-scroll")
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .px(px(28.))
                                .pt(px(4.))
                                .pb(px(24.))
                                .child(
                                    div()
                                        .relative()
                                        .w_full()
                                        .max_w(px(600.))
                                        .flex()
                                        .flex_col()
                                        .gap(px(18.))
                                        .child(content)
                                        .child(self.record_bounds("admin-content")),
                                ),
                        ),
                    )
                    .child(self.record_bounds("admin-scroll-area"))
            }
            AdminSection::Accounts => div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .gap(px(12.))
                .px(px(28.))
                .pt(px(4.))
                .pb(px(20.))
                .child(self.admin_accounts_body(cx)),
            AdminSection::Rooms => div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .gap(px(12.))
                .px(px(28.))
                .pt(px(4.))
                .pb(px(20.))
                .child(self.admin_rooms_body(cx)),
        };
        let pane = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .rounded_r(px(15.))
            .bg(p.card)
            .child(header)
            .child(body);
        let card = div()
            .id("admin-window")
            .relative()
            .w(width)
            .h(height)
            .flex()
            .rounded(px(16.))
            .overflow_hidden()
            .bg(p.card)
            .border_1()
            .border_color(p.outline_variant)
            .shadow_lg()
            .text_color(p.text)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(nav)
            .child(pane)
            .child(self.record_bounds("admin-panel"));
        self.modal_backdrop(
            "admin-backdrop",
            rgba(0x00000066),
            Some(|this, window, cx| this.act(UiAction::Close, window, cx)),
            cx,
        )
        .flex()
        .items_center()
        .justify_center()
        .child(card)
        .into_any_element()
    }

    fn admin_nav_item(
        &self,
        id: &str,
        icon: IconName,
        label: &str,
        action: UiAction,
        selected: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        self.control(SharedString::from(id.to_owned()), action, cx)
            .relative()
            .w_full()
            .h(px(30.))
            .flex_shrink_0()
            .justify_start()
            .gap(px(10.))
            .px(px(8.))
            .rounded(px(9.))
            .text_size(px(13.))
            .text_color(if selected { p.text } else { p.muted })
            .when(selected, |d| d.bg(p.highest))
            .child(
                Icon::new(icon)
                    .size(px(15.))
                    .text_color(if selected { p.accent } else { p.outline }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(label.to_owned()),
            )
    }

    fn render_admin_nav(&self, current: AdminSection, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let caption = |key: &str| {
            div()
                .px(px(8.))
                .py(px(4.))
                .text_size(px(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.outline)
                .child(t(key).to_uppercase())
        };
        let pending = self.admin.accounts.iter().filter(|a| pending(a)).count();
        let mut server = div()
            .flex()
            .flex_col()
            .gap(px(1.))
            .child(caption("gpui.adminWindow.groups.server"));
        for section in AdminSection::ALL {
            let id = format!("admin-nav-{}", section.id());
            let mut item = self.admin_nav_item(
                &id,
                section.icon(),
                section.title(),
                UiAction::AdminSection(section),
                section == current,
                cx,
            );
            if section == AdminSection::Registrations && pending > 0 {
                item = item.child(
                    div()
                        .relative()
                        .flex_shrink_0()
                        .min_w(px(18.))
                        .h(px(18.))
                        .px(px(6.))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(p.error)
                        .text_color(p.on_error)
                        .text_size(px(11.))
                        .font_weight(FontWeight::BOLD)
                        .child(pending.to_string())
                        .child(self.record_bounds("admin-nav-badge")),
                );
            }
            server = server.child(item.child(self.record_bounds(&id)));
        }
        let mut tools = div()
            .flex()
            .flex_col()
            .gap(px(1.))
            .child(caption("gpui.adminWindow.groups.tools"));
        tools = tools.child(
            self.admin_nav_item(
                "admin-create",
                IconName::Plus,
                t("admin.actions.createRoom"),
                UiAction::AdminForm(FormKind::CreateRoom, String::new()),
                false,
                cx,
            )
            .child(self.record_bounds("admin-create")),
        );
        if let Some(room) = self.admin_room() {
            tools = tools.child(
                self.admin_nav_item(
                    "open-admin-room",
                    IconName::MessageCircle,
                    t("gpui.adminWindow.tools.adminRoom"),
                    UiAction::AdminOpenRoom(room.into()),
                    false,
                    cx,
                )
                .child(self.record_bounds("open-admin-room")),
            );
        }
        tools = tools.child(
            self.admin_nav_item(
                "admin-command",
                IconName::Terminal,
                t("gpui.adminWindow.tools.command"),
                UiAction::AdminForm(FormKind::AdminCommand, String::new()),
                false,
                cx,
            )
            .child(self.record_bounds("admin-command")),
        );
        let brand = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(6.))
            .flex_shrink_0()
            .child(
                div()
                    .flex_shrink_0()
                    .size(px(32.))
                    .rounded(px(9.))
                    .bg(p.accent)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Icon::new(IconName::Shield).size(px(16.)).text_color(p.on_accent)),
            )
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .font_family("Sion Heading")
                            .text_size(px(15.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(t("gpui.adminWindow.title")),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(p.outline)
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(t_args(
                                "gpui.adminWindow.subtitle",
                                &[("server", self.admin_local_server())],
                            )),
                    ),
            );
        div()
            .w(px(228.))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(14.))
            .pt(px(18.))
            .px(px(12.))
            // GPUI ne découpe les enfants qu'en rectangle, même sous
            // `overflow_hidden` : un fond carré déborderait dans les coins
            // arrondis de la carte (16 px moins sa bordure de 1 px).
            .rounded_l(px(15.))
            .bg(p.surface)
            .child(brand)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(
                        self.with_scrollbar(
                            "admin-nav",
                            ScrollbarAxis::Vertical,
                            div()
                                .id("admin-nav-scroll")
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .pb(px(14.))
                                .flex()
                                .flex_col()
                                .gap(px(14.))
                                .child(server)
                                .child(tools),
                        ),
                    )
                    .child(self.record_bounds("admin-nav")),
            )
            .into_any_element()
    }

    /// Légende en capitales avec des contrôles à droite (actualiser, créer).
    pub(super) fn admin_caption_row(&self, caption: String, right: Vec<AnyElement>) -> Div {
        let p = self.palette;
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .pl(px(4.))
            .min_h(px(28.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(11.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.outline)
                    .text_ellipsis()
                    .child(caption.to_uppercase()),
            )
            .children(right)
    }

    fn admin_tile(
        &self,
        id: &str,
        label: &str,
        value: String,
        hint: String,
        dim: bool,
        action: Option<UiAction>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let mut tile = div()
            .id(SharedString::from(id.to_owned()))
            .relative()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(2.))
            .px(px(14.))
            .py(px(12.))
            .rounded(px(12.))
            .bg(p.high)
            .child(
                div()
                    .text_size(px(11.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.outline)
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(label.to_uppercase()),
            )
            .child(
                div()
                    .mt(px(4.))
                    .text_size(px(22.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(if dim { p.outline } else { p.text })
                    .text_ellipsis()
                    .child(value),
            )
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(p.outline)
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(hint),
            );
        if let Some(action) = action {
            tile = tile
                .cursor_pointer()
                .hover(move |style| style.bg(p.highest))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.act(action.clone(), window, cx)
                }));
        }
        tile.child(self.record_bounds(id)).into_any_element()
    }

    /// Régime d'inscription en une phrase, pour la vue d'ensemble.
    fn admin_regime_label(&self) -> &'static str {
        if self.admin.tokens_error.is_some() || self.admin.tokens_unknown {
            t("gpui.adminWindow.overview.tokensUnknown")
        } else if !self.admin.tokens.is_empty() {
            t("gpui.adminWindow.overview.tokensLimited")
        } else if self.admin.tokens_reply.is_some() {
            t("gpui.adminWindow.overview.tokensOpen")
        } else if self.admin.tokens_loading {
            t("gpui.ui.loading")
        } else {
            t("gpui.adminWindow.overview.tokensUnknown")
        }
    }

    fn admin_overview(&mut self, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let stats = self.admin.stats.clone();
        let health = self.admin.health.clone();
        let loading = self.admin_loading(AdminRead::Stats);
        let missing = || if loading { "…" } else { "—" }.to_owned();
        let version = if stats["version"].is_object() {
            format!(
                "{} {}",
                stats["version"]["name"].as_str().unwrap_or_default(),
                stats["version"]["version"].as_str().unwrap_or_default()
            )
        } else {
            missing()
        };
        let online = stats["version"].is_object() && !self.admin.errors.contains_key("stats");
        let mut detail = self.admin_local_server();
        if let Some(uptime) = health["uptime"].as_str() {
            detail.push_str(" · ");
            detail.push_str(&t_args(
                "gpui.adminWindow.overview.uptime",
                &[("uptime", uptime.to_owned())],
            ));
        }
        if let Some(ram) = health["ram"].as_str() {
            detail.push_str(" · ");
            detail.push_str(&t_args(
                "gpui.adminWindow.overview.memory",
                &[("ram", ram.to_owned())],
            ));
        }
        let server = div()
            .relative()
            .flex()
            .items_center()
            .gap(px(14.))
            .px(px(16.))
            .py(px(14.))
            .rounded(px(14.))
            .bg(p.high)
            .child(
                div()
                    .flex_shrink_0()
                    .size(px(40.))
                    .rounded(px(11.))
                    .bg(p.highest)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Icon::new(IconName::Server).size(px(20.)).text_color(p.accent)),
            )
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
                            .gap(px(8.))
                            .child(
                                div()
                                    .relative()
                                    .min_w_0()
                                    .text_size(px(15.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_ellipsis()
                                    .child(version)
                                    .child(self.record_bounds("admin-version")),
                            )
                            .when(online, |d| {
                                d.child(
                                    div()
                                        .flex_shrink_0()
                                        .flex()
                                        .items_center()
                                        .gap(px(5.))
                                        .px(px(7.))
                                        .py(px(2.))
                                        .rounded(px(6.))
                                        .bg(p.card)
                                        .text_size(px(11.))
                                        .text_color(p.muted)
                                        .child(div().size(px(7.)).rounded_full().bg(p.green))
                                        .child(t("gpui.adminWindow.overview.online")),
                                )
                            }),
                    )
                    .child(
                        div()
                            .relative()
                            .text_size(px(12.))
                            .text_color(p.outline)
                            .text_ellipsis()
                            .child(detail)
                            .child(self.record_bounds("admin-uptime")),
                    ),
            )
            .child(self.kit_icon_button(
                "admin-refresh",
                IconName::RefreshCw,
                UiAction::AdminRefresh,
                Some("admin.pending.refresh"),
                cx,
            ))
            .child(self.record_bounds("admin-server-card"));

        let pending_count = self.admin.accounts.iter().filter(|a| pending(a)).count();
        let voice = self.rooms.iter().filter(|r| r.has_voice).count();
        let text = self.rooms.iter().filter(|r| !r.has_voice).count();
        let accounts_value = stats["users"]["count"]
            .as_u64()
            .map(grouped)
            .unwrap_or_else(missing);
        let total_value = stats["total_rooms"]
            .as_u64()
            .map(grouped)
            .unwrap_or_else(missing);
        let tiles = div()
            .relative()
            .flex()
            .gap(px(10.))
            .child(self.admin_tile(
                "admin-stat-accounts",
                t("gpui.adminWindow.overview.accounts"),
                accounts_value,
                t_args(
                    "gpui.adminWindow.overview.accountsHint",
                    &[("count", pending_count.to_string())],
                ),
                false,
                Some(UiAction::AdminSection(AdminSection::Accounts)),
                cx,
            ))
            .child(self.admin_tile(
                "admin-stat-connected",
                t("gpui.adminWindow.overview.connected"),
                "—".into(),
                t("gpui.adminWindow.overview.connectedHint").into(),
                true,
                None,
                cx,
            ))
            .child(self.admin_tile(
                "admin-stat-rooms",
                t("gpui.adminWindow.overview.rooms"),
                grouped((voice + text) as u64),
                t_args(
                    "gpui.adminWindow.overview.roomsHint",
                    &[("voice", voice.to_string()), ("text", text.to_string())],
                ),
                false,
                Some(UiAction::AdminSection(AdminSection::Rooms)),
                cx,
            ))
            .child(self.admin_tile(
                "admin-stat-matrix",
                t("gpui.adminWindow.overview.matrixRooms"),
                total_value,
                t("gpui.adminWindow.overview.matrixRoomsHint").into(),
                false,
                Some(UiAction::AdminSection(AdminSection::Rooms)),
                cx,
            ))
            .child(self.record_bounds("admin-stats"));

        let pending_label = if pending_count == 0 {
            t("admin.pending.none").to_owned()
        } else {
            t_args(
                "gpui.adminWindow.overview.pending",
                &[("count", pending_count.to_string())],
            )
        };
        let tokens_hint = if self.admin.tokens.is_empty() {
            t("gpui.adminWindow.overview.noTokens").to_owned()
        } else {
            t_args(
                "gpui.adminWindow.overview.tokens",
                &[("count", self.admin.tokens.len().to_string())],
            )
        };
        let todo = self
            .kit_section(Some(t("gpui.adminWindow.overview.todo")))
            .child(self.kit_group(
                "admin-todo",
                vec![
                    self.kit_row(
                        IconName::UserPlus,
                        pending_label,
                        self.admin_scope_hint(),
                        Some(
                            self.kit_button(
                                "admin-review-pending",
                                t("gpui.adminWindow.overview.review"),
                                UiAction::AdminSection(AdminSection::Registrations),
                                if pending_count > 0 {
                                    KitButton::Accent
                                } else {
                                    KitButton::Ghost
                                },
                                true,
                                cx,
                            )
                            .into_any_element(),
                        ),
                    )
                    .into_any_element(),
                    self.kit_row(
                        IconName::Key,
                        self.admin_regime_label(),
                        Some(tokens_hint.into()),
                        Some(
                            self.kit_button(
                                "admin-review-tokens",
                                t("gpui.adminWindow.overview.manage"),
                                UiAction::AdminSection(AdminSection::Registrations),
                                KitButton::Ghost,
                                true,
                                cx,
                            )
                            .into_any_element(),
                        ),
                    )
                    .into_any_element(),
                ],
            ));

        let mut tool_rows = vec![self
            .kit_row(
                IconName::Plus,
                t("admin.actions.createRoom"),
                Some(t("gpui.adminWindow.overview.createHint").into()),
                Some(
                    self.kit_button(
                        "admin-tool-create",
                        t("gpui.adminWindow.overview.create"),
                        UiAction::AdminForm(FormKind::CreateRoom, String::new()),
                        KitButton::Ghost,
                        true,
                        cx,
                    )
                    .into_any_element(),
                ),
            )
            .into_any_element()];
        if let Some(room) = self.admin_room() {
            tool_rows.push(
                self.kit_row(
                    IconName::MessageCircle,
                    t("gpui.adminWindow.tools.adminRoom"),
                    Some(t("gpui.adminWindow.overview.adminRoomHint").into()),
                    Some(
                        self.kit_button(
                            "admin-tool-room",
                            t("gpui.adminWindow.overview.open"),
                            UiAction::AdminOpenRoom(room.into()),
                            KitButton::Ghost,
                            true,
                            cx,
                        )
                        .into_any_element(),
                    ),
                )
                .into_any_element(),
            );
        }
        tool_rows.push(
            self.kit_row(
                IconName::Terminal,
                t("gpui.adminWindow.tools.command"),
                Some(t("gpui.adminWindow.overview.commandHint").into()),
                Some(
                    self.kit_button(
                        "admin-tool-command",
                        t("gpui.adminWindow.overview.run"),
                        UiAction::AdminForm(FormKind::AdminCommand, String::new()),
                        KitButton::Ghost,
                        true,
                        cx,
                    )
                    .into_any_element(),
                ),
            )
            .into_any_element(),
        );
        let mut tools = self
            .kit_section(Some(t("gpui.adminWindow.groups.tools")))
            .child(self.kit_group("admin-tools", tool_rows));
        if stats["errors"].as_array().is_some_and(|a| !a.is_empty()) {
            tools = tools.child(self.kit_note(t("gpui.adminStatsPartial")));
        }
        let mut column = div()
            .flex()
            .flex_col()
            .gap(px(18.))
            .child(server)
            .child(tiles);
        for key in ["stats", "health"] {
            if let Some(e) = self.admin.errors.get(key) {
                column = column.child(
                    div()
                        .px(px(4.))
                        .text_size(px(12.))
                        .text_color(p.error)
                        .child(e.clone()),
                );
            }
        }
        column.child(todo).child(tools)
    }

    /// Périmètre de la validation : l'Espace actif, ou l'avertissement quand
    /// des Espaces existent sans qu'aucun soit actif.
    fn admin_scope_hint(&self) -> Option<SharedString> {
        let scope = &self.admin.scope;
        if let Some(name) = self
            .rooms
            .iter()
            .find(|room| &room.id == scope)
            .map(|room| room.name.clone())
        {
            return Some(t_args("spaces.approvalScope", &[("name", name)]).into());
        }
        if self.rooms.iter().any(|room| room.is_space) {
            return Some(t("gpui.adminNoActiveSpace").into());
        }
        None
    }

    pub(super) fn admin_avatar(&self, id: &str, faded: bool) -> Div {
        let p = self.palette;
        div()
            .flex_shrink_0()
            .size(px(32.))
            .rounded_full()
            .bg(p.highest)
            .text_color(p.muted)
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .flex()
            .items_center()
            .justify_center()
            .when(faded, |d| d.opacity(0.55))
            .child(initial(id))
    }

    pub(super) fn admin_chip(&self, label: &str, bg: Hsla, fg: Hsla) -> Div {
        div()
            .flex_shrink_0()
            .px(px(6.))
            .py(px(1.))
            .rounded(px(5.))
            .bg(bg)
            .text_color(fg)
            .text_size(px(10.))
            .font_weight(FontWeight::BOLD)
            .child(label.to_owned())
    }

    /// Ligne d'une inscription en attente, dans le groupe de la rubrique.
    fn admin_pending_row(&self, index: usize, first: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let Some(a) = self.admin.accounts.get(index) else {
            return div().h(px(56.)).into_any_element();
        };
        let id = a["id"].as_str().unwrap_or_default().to_owned();
        let suspended = a["suspended"] == true;
        let mut row = div()
            .relative()
            .h(px(56.))
            .w_full()
            .flex()
            .items_center()
            .gap(px(12.))
            .px(px(14.))
            .when(!first, |d| d.border_t_1().border_color(p.highest))
            .child(self.record_bounds(&format!("admin-pending-account-{index}")))
            .child(self.admin_avatar(&id, false))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .text_size(px(13.))
                            .child(div().min_w_0().text_ellipsis().child(local_name(&id).to_owned()))
                            .child(if suspended {
                                self.admin_chip(
                                    t("admin.pending.badgeSuspended"),
                                    p.error_container,
                                    p.error,
                                )
                            } else {
                                self.admin_chip(
                                    t("admin.pending.badgeToken"),
                                    p.accent_container,
                                    p.on_accent_container,
                                )
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(p.outline)
                            .text_ellipsis()
                            .child(id.clone()),
                    ),
            );
        if id != self.user_id() && a["inactive"] != true {
            row = row
                .child(self.kit_button(
                    format!("admin-deactivate-{index}"),
                    t("admin.pending.reject"),
                    UiAction::AdminForm(FormKind::AdminAccount("deactivate"), id.clone()),
                    KitButton::Danger,
                    true,
                    cx,
                ))
                .child(self.kit_button(
                    format!("admin-approve-{index}"),
                    t("admin.pending.approve"),
                    UiAction::AdminForm(FormKind::AdminAccount("approve"), id),
                    KitButton::Accent,
                    true,
                    cx,
                ));
        }
        row.into_any_element()
    }

    /// Bandeau du régime d'inscription : « ouverte » seulement si la liste a
    /// été lue et qu'elle est explicitement vide ; une réponse illisible reste
    /// « inconnue » et ne prétend jamais que l'inscription est ouverte.
    fn admin_regime_banner(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.palette;
        let banner = |key: &str, icon: IconName, bg: Hsla, fg: Hsla, text: &str| {
            div()
                .relative()
                .flex()
                .items_start()
                .gap(px(12.))
                .px(px(14.))
                .py(px(12.))
                .rounded(px(14.))
                .bg(bg)
                .text_color(fg)
                .text_size(px(12.))
                .line_height(relative(1.45))
                .child(div().pt(px(1.)).child(Icon::new(icon).size(px(16.))))
                .child(div().flex_1().min_w_0().child(text.to_owned()))
                .child(self.record_bounds(key))
        };
        if let Some(error) = &self.admin.tokens_error {
            return Some(
                div()
                    .px(px(4.))
                    .text_size(px(12.))
                    .text_color(p.error)
                    .child(format!("{} — {error}", t("admin.tokens.error")))
                    .into_any_element(),
            );
        }
        if self.admin.tokens_loading && self.admin.tokens_reply.is_none() {
            return Some(
                div()
                    .px(px(4.))
                    .text_size(px(12.))
                    .text_color(p.outline)
                    .child(t("gpui.ui.loading"))
                    .into_any_element(),
            );
        }
        if !self.admin.tokens.is_empty() {
            return Some(
                banner(
                    "admin-tokens-limit",
                    IconName::Key,
                    p.accent_container,
                    p.on_accent_container,
                    t("admin.tokens.limitedBanner"),
                )
                .into_any_element(),
            );
        }
        if self.admin.tokens_unknown {
            let mut unknown = banner(
                "admin-tokens-unknown",
                IconName::Shield,
                p.error_container,
                p.error,
                t("admin.tokens.unknownBanner"),
            )
            .flex_wrap()
            .child(
                div()
                    .id("admin-tokens-raw-toggle")
                    .relative()
                    .w_full()
                    .pl(px(28.))
                    .cursor_pointer()
                    .text_size(px(11.))
                    .text_color(p.muted)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.admin.tokens_raw = !this.admin.tokens_raw;
                        cx.notify();
                    }))
                    .child(t("admin.tokens.showRaw"))
                    .child(self.record_bounds("admin-tokens-raw-toggle")),
            );
            if self.admin.tokens_raw {
                unknown = unknown.child(
                    div()
                        .relative()
                        .w_full()
                        .p(px(8.))
                        .rounded(px(8.))
                        .bg(p.card)
                        .text_color(p.text)
                        .font_family("monospace")
                        .text_size(px(11.))
                        .child(self.admin.tokens_reply.clone().unwrap_or_default())
                        .child(self.record_bounds("admin-tokens-raw-reply")),
                );
            }
            return Some(unknown.into_any_element());
        }
        if self.admin.tokens_reply.is_some() {
            return Some(
                banner(
                    "admin-tokens-open",
                    IconName::Users,
                    p.high,
                    p.muted,
                    t("admin.tokens.openBanner"),
                )
                .into_any_element(),
            );
        }
        None
    }

    fn admin_registrations(&mut self, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let mut column = div().flex().flex_col().gap(px(18.));
        if let Some(banner) = self.admin_regime_banner(cx) {
            column = column.child(banner);
        }
        column = column.child(self.admin_invite_section(cx));
        column = column.child(self.admin_asks_section(cx));

        // Inscriptions en attente : liste virtualisée, six lignes visibles.
        let indices: Vec<_> = self
            .admin
            .accounts
            .iter()
            .enumerate()
            .filter_map(|(i, a)| pending(a).then_some(i))
            .collect();
        let pending_count = indices.len();
        let mut group = div()
            .relative()
            .w_full()
            .flex()
            .flex_col()
            .rounded(px(14.))
            .bg(p.high)
            .overflow_hidden()
            .child(self.record_bounds("admin-pending"));
        if let Some(e) = self.admin.errors.get("accounts") {
            group = group.child(
                div()
                    .px(px(14.))
                    .py(px(10.))
                    .text_size(px(12.))
                    .text_color(p.error)
                    .child(e.clone()),
            );
        }
        if indices.is_empty() {
            group = group.child(
                div()
                    .px(px(14.))
                    .py(px(16.))
                    .text_size(px(13.))
                    .text_color(p.outline)
                    .child(if self.admin_loading(AdminRead::Accounts) {
                        t("gpui.ui.loading")
                    } else {
                        t("admin.pending.none")
                    }),
            );
        } else {
            let n = indices.len();
            let entity = cx.entity();
            group = group.child(
                uniform_list("admin-pending-list", n, move |range, _, cx| {
                    entity.update(cx, |this, cx| {
                        range
                            .map(|i| this.admin_pending_row(indices[i], i == 0, cx))
                            .collect::<Vec<_>>()
                    })
                })
                .h(px(n.min(6) as f32 * 56.)),
            );
        }
        let mut pending_section = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(self.admin_caption_row(
                format!("{} · {pending_count}", t("gpui.adminWindow.registrations.pending")),
                vec![self
                    .kit_icon_button(
                        "admin-pending-refresh",
                        IconName::RefreshCw,
                        UiAction::AdminRefresh,
                        Some("admin.pending.refresh"),
                        cx,
                    )
                    .into_any_element()],
            ))
            .child(group);
        if let Some(hint) = self.admin_scope_hint() {
            pending_section = pending_section.child(self.kit_note(hint));
        }
        column = column.child(pending_section);

        // Tokens d'inscription : formulaire en ligne, puis la liste.
        let mut tokens = div().flex().flex_col().gap(px(6.)).child(self.admin_caption_row(
            format!("{} · {}", t("admin.tokens.title"), self.admin.tokens.len()),
            vec![
                self.kit_icon_button(
                    "admin-tokens-refresh",
                    IconName::RefreshCw,
                    UiAction::AdminRefresh,
                    Some("admin.tokens.refresh"),
                    cx,
                )
                .into_any_element(),
                self.kit_button(
                    "admin-token-create",
                    t("gpui.adminWindow.registrations.newToken"),
                    UiAction::AdminTokenForm,
                    KitButton::Ghost,
                    true,
                    cx,
                )
                .into_any_element(),
            ],
        ));
        // Explication toujours visible : le régime d'inscription dépend de la
        // présence d'au moins un token actif.
        tokens = tokens.child(
            self.kit_note(t("admin.tokens.explanation"))
                .relative()
                .child(self.record_bounds("admin-token-explanation")),
        );
        if let Some(form) = self.admin_token_form_panel(cx) {
            tokens = tokens.child(form);
        }
        if let Some(notice) = &self.admin.token_notice {
            tokens = tokens.child(
                div()
                    .px(px(4.))
                    .text_size(px(12.))
                    .text_color(p.accent)
                    .child(notice.clone()),
            );
        }
        if !self.admin.tokens.is_empty() {
            tokens = tokens.child(self.admin_token_rows(cx));
        }
        column.child(tokens)
    }

    fn admin_token_form_panel(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.palette;
        let (uses, expiry) = {
            let form = self.admin.token_form.as_ref()?;
            (form.uses.clone(), form.expiry.clone())
        };
        let uses_value = uses.read(cx).value().to_string();
        let expiry_value = expiry.read(cx).value().to_string();
        let summary = token_form_summary_in(
            crate::i18n::language(),
            self.admin.token_mode,
            &uses_value,
            &expiry_value,
        );
        self.admin.token_summary = summary.clone();
        let help = |text: &str| {
            div()
                .text_size(px(11.))
                .line_height(relative(1.4))
                .text_color(p.outline)
                .child(text.to_owned())
        };
        let mut panel = div()
            .relative()
            .flex()
            .flex_col()
            .gap(px(10.))
            .p(px(14.))
            .rounded(px(14.))
            .bg(p.high)
            .child(
                div()
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t("admin.tokens.createTitle")),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(p.muted)
                    .child(t("admin.tokens.expiryMode")),
            );
        // Quatre modes exclusifs : le serveur n'en accepte qu'un
        // (`TokenExpires`, groupe clap `required` + `multiple = false`).
        let accent_hover = self.hover_fill(p.accent);
        let mut segments = div()
            .flex()
            .gap(px(3.))
            .p(px(3.))
            .rounded(px(11.))
            .bg(p.card);
        for (mode, label) in [
            (TokenMode::Uses, t("admin.tokens.modeUses")),
            (TokenMode::SingleUse, t("admin.tokens.modeOnce")),
            (TokenMode::Duration, t("admin.tokens.modeDuration")),
            (TokenMode::Immortal, t("admin.tokens.modeImmortal")),
        ] {
            let selected = self.admin.token_mode == mode;
            let key = format!("admin-token-mode-{}", mode.key());
            segments = segments.child(
                div()
                    .id(SharedString::from(key.clone()))
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h(px(30.))
                    .px(px(6.))
                    .rounded(px(8.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .whitespace_nowrap()
                    .when(selected, |d| {
                        d.bg(p.accent)
                            .text_color(p.on_accent)
                            .hover(move |s| s.bg(accent_hover))
                    })
                    .when(!selected, |d| {
                        d.text_color(p.muted).hover(move |s| s.bg(p.highest))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.admin.token_mode = mode;
                        this.admin.token_form_error = None;
                        this.admin.token_summary = String::new();
                        cx.notify();
                    }))
                    .child(label)
                    .child(self.record_bounds(&key)),
            );
        }
        panel = panel
            .child(segments)
            .child(help(t("admin.tokens.oneLimitHelp")));
        panel = match self.admin.token_mode {
            TokenMode::Uses => panel
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(p.muted)
                        .child(t("admin.tokens.uses")),
                )
                .child(
                    div()
                        .relative()
                        .child(Input::new(&uses).w_full())
                        .child(self.record_bounds("admin-token-uses")),
                ),
            TokenMode::Duration => panel
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(p.muted)
                        .child(t("admin.tokens.maxAge")),
                )
                .child(
                    div()
                        .relative()
                        .child(Input::new(&expiry).w_full())
                        .child(self.record_bounds("admin-token-expiry")),
                )
                .child(help(t("admin.tokens.durationHelp"))),
            TokenMode::SingleUse => panel.child(help(t("admin.tokens.modeOnceHelp"))),
            TokenMode::Immortal => panel.child(help(t("admin.tokens.modeImmortalHelp"))),
        };
        if !summary.is_empty() {
            panel = panel.child(
                div()
                    .relative()
                    .text_size(px(12.))
                    .text_color(p.accent)
                    .child(summary)
                    .child(self.record_bounds("admin-token-summary")),
            );
        }
        if let Some(error) = &self.admin.token_form_error {
            panel = panel.child(
                div()
                    .text_size(px(12.))
                    .text_color(p.error)
                    .child(error.clone()),
            );
        }
        Some(
            panel
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(8.))
                        .child(self.kit_button(
                            "admin-token-cancel",
                            t("auth.cancel"),
                            UiAction::AdminTokenForm,
                            KitButton::Ghost,
                            true,
                            cx,
                        ))
                        .child(self.kit_button(
                            "admin-token-submit",
                            t("admin.tokens.issue"),
                            UiAction::AdminTokenSubmit,
                            KitButton::Accent,
                            !self.admin.token_busy,
                            cx,
                        )),
                )
                .child(self.record_bounds("admin-token-form"))
                .into_any_element(),
        )
    }

    fn admin_token_rows(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let square = |id: String, danger: bool| {
            div()
                .id(SharedString::from(id))
                .relative()
                .flex_shrink_0()
                .size(px(28.))
                .rounded(px(8.))
                .border_1()
                .border_color(if danger {
                    p.error.opacity(0.45)
                } else {
                    p.outline_variant
                })
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .text_color(if danger { p.error } else { p.muted })
                .hover(move |s| s.bg(if danger { p.error_container } else { p.highest }))
        };
        let mut group = div()
            .relative()
            .w_full()
            .flex()
            .flex_col()
            .rounded(px(14.))
            .bg(p.high)
            .overflow_hidden()
            .child(self.record_bounds("admin-tokens"));
        for (index, token) in self.admin.tokens.iter().enumerate() {
            if index > 0 {
                group = group.child(div().flex_shrink_0().ml(px(40.)).h(px(1.)).bg(p.highest));
            }
            let parts = token_detail_parts(token);
            group = group.child(
                div()
                    .relative()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .px(px(12.))
                    .py(px(10.))
                    .child(Icon::new(IconName::Key).size(px(16.)).text_color(p.muted))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(
                                div()
                                    .font_family("monospace")
                                    .text_size(px(12.))
                                    .text_ellipsis()
                                    .child(token.token.clone()),
                            )
                            .when(!parts.is_empty(), |d| {
                                d.child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .gap_x(px(6.))
                                        .gap_y(px(2.))
                                        .text_size(px(11.))
                                        .text_color(p.outline)
                                        .children(parts.iter().enumerate().map(
                                            |(part_index, part)| {
                                                div()
                                                    .relative()
                                                    .whitespace_nowrap()
                                                    .child(part.clone())
                                                    .child(self.record_bounds(&format!(
                                                        "admin-token-{index}-detail-{part_index}"
                                                    )))
                                            },
                                        )),
                                )
                            }),
                    )
                    .child(
                        square(format!("admin-token-copy-{index}"), false)
                            .on_click(cx.listener(move |this, _, _, cx| this.copy_token(index, cx)))
                            .tooltip(|window, cx| {
                                gpui_component::tooltip::Tooltip::new(t("admin.tokens.copy"))
                                    .build(window, cx)
                            })
                            .child(Icon::new(IconName::Copy).size(px(14.)))
                            .child(self.record_bounds(&format!("admin-token-copy-{index}"))),
                    )
                    .child(
                        square(format!("admin-token-revoke-{index}"), true)
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.ask_revoke_token(index, cx)),
                            )
                            .tooltip(|window, cx| {
                                gpui_component::tooltip::Tooltip::new(t("admin.tokens.revoke"))
                                    .build(window, cx)
                            })
                            .child(Icon::new(IconName::Trash).size(px(14.)))
                            .child(self.record_bounds(&format!("admin-token-revoke-{index}"))),
                    )
                    .child(self.record_bounds(&format!("admin-token-{index}"))),
            );
            if self.admin.token_confirm.as_deref() == Some(token.token.as_str()) {
                group = group.child(
                    div()
                        .relative()
                        .mx(px(10.))
                        .mb(px(10.))
                        .p(px(12.))
                        .rounded(px(12.))
                        .bg(p.error_container)
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(
                            div()
                                .text_size(px(12.))
                                .child(t("admin.tokens.confirmRevoke")),
                        )
                        .child(
                            div()
                                .flex()
                                .justify_end()
                                .gap(px(8.))
                                .child(
                                    div()
                                        .id("admin-token-revoke-cancel")
                                        .relative()
                                        .h(px(30.))
                                        .px(px(12.))
                                        .rounded(px(9.))
                                        .bg(p.card)
                                        .flex()
                                        .items_center()
                                        .cursor_pointer()
                                        .text_size(px(12.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.admin.token_confirm = None;
                                            cx.notify();
                                        }))
                                        .child(t("auth.cancel"))
                                        .child(self.record_bounds("admin-token-revoke-cancel")),
                                )
                                .child(
                                    div()
                                        .id("admin-token-revoke-confirm")
                                        .relative()
                                        .h(px(30.))
                                        .px(px(12.))
                                        .rounded(px(9.))
                                        .bg(p.error)
                                        .text_color(p.on_error)
                                        .flex()
                                        .items_center()
                                        .cursor_pointer()
                                        .text_size(px(12.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.revoke_confirmed_token(cx)
                                        }))
                                        .child(t("admin.tokens.revoke"))
                                        .child(self.record_bounds("admin-token-revoke-confirm")),
                                ),
                        )
                        .child(self.record_bounds("admin-token-confirmation")),
                );
            }
        }
        group.into_any_element()
    }

    /// Champ de recherche à la manière de la navigation des Paramètres.
    fn admin_search_box(&self) -> Option<Div> {
        let p = self.palette;
        let search = self.admin.search.as_ref()?;
        Some(
            div()
                .relative()
                .flex()
                .items_center()
                .gap(px(8.))
                .h(px(34.))
                .px(px(10.))
                .rounded(px(10.))
                .bg(p.high)
                .child(Icon::new(IconName::Search).size(px(14.)).text_color(p.outline))
                .child(
                    div().flex_1().min_w_0().child(
                        Input::new(search)
                            .appearance(false)
                            .bordered(false)
                            .text_size(px(13.)),
                    ),
                )
                .child(self.record_bounds("admin-search")),
        )
    }

    fn admin_search_query(&self, cx: &Context<Self>) -> String {
        self.admin
            .search
            .as_ref()
            .map(|s| s.read(cx).value().trim().to_lowercase())
            .unwrap_or_default()
    }

    /// Ligne d'un compte (rubrique Comptes et rôles).
    fn admin_account_row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let Some(a) = self.admin.accounts.get(index) else {
            return div().h(px(64.)).into_any_element();
        };
        let id = a["id"].as_str().unwrap_or_default().to_owned();
        let admin = a["admin"] == true;
        let suspended = a["suspended"] == true;
        let mut name = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .text_size(px(13.))
            .font_weight(FontWeight::MEDIUM)
            .child(div().min_w_0().text_ellipsis().child(local_name(&id).to_owned()));
        if admin {
            name = name.child(
                self.admin_chip("ADMIN", p.accent, p.on_accent)
                    .relative()
                    .child(self.record_bounds(&format!("admin-admin-badge-{index}"))),
            );
        }
        if suspended {
            name = name.child(self.admin_chip(
                t("admin.pending.badgeSuspended"),
                p.error_container,
                p.error,
            ));
        }
        let mut body = div()
            .size_full()
            .rounded(px(12.))
            .bg(p.high)
            .px(px(12.))
            .flex()
            .items_center()
            .gap(px(12.))
            .child(self.admin_avatar(&id, suspended))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(name)
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(p.outline)
                            .text_ellipsis()
                            .child(id.clone()),
                    ),
            );
        if id == self.user_id() {
            body = body.child(
                div()
                    .text_size(px(12.))
                    .text_color(p.outline)
                    .child(t("gpui.adminWindow.accounts.you")),
            );
        } else {
            let role = if admin { "demote" } else { "promote" };
            let pause = if suspended { "resume" } else { "suspend" };
            body = body
                .child(
                    self.kit_button(
                        format!("admin-{role}-{index}"),
                        t(if admin {
                            "admin.actions.removeAdmin"
                        } else {
                            "admin.actions.makeAdmin"
                        }),
                        UiAction::AdminForm(FormKind::AdminAccount(role), id.clone()),
                        KitButton::Ghost,
                        true,
                        cx,
                    )
                    .min_w(px(112.)),
                )
                .child(self.kit_icon_button(
                    format!("admin-{pause}-{index}"),
                    IconName::PauseCircle,
                    UiAction::AdminForm(FormKind::AdminAccount(pause), id),
                    Some(if suspended {
                        "gpui.adminWindow.accounts.resume"
                    } else {
                        "gpui.adminWindow.accounts.suspend"
                    }),
                    cx,
                ));
        }
        div()
            .relative()
            .h(px(64.))
            .py(px(2.))
            .child(self.record_bounds(&format!("admin-account-{index}")))
            .child(body)
            .into_any_element()
    }

    fn admin_accounts_body(&mut self, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let query = self.admin_search_query(cx);
        let active: Vec<usize> = self
            .admin
            .accounts
            .iter()
            .enumerate()
            .filter(|(_, a)| a["inactive"] != true)
            .map(|(i, _)| i)
            .collect();
        let count = |filter: AccountFilter| {
            active
                .iter()
                .filter(|i| filter.keeps(&self.admin.accounts[**i]))
                .count()
        };
        let filter = self.admin.account_filter;
        let segments = [
            (AccountFilter::All, "gpui.adminWindow.accounts.all"),
            (AccountFilter::Admins, "gpui.adminWindow.accounts.admins"),
            (AccountFilter::Suspended, "gpui.adminWindow.accounts.suspended"),
        ]
        .into_iter()
        .map(|(f, key)| {
            Segment::new(
                format!("admin-accounts-filter-{}", f.id()),
                format!("{} · {}", t(key), grouped(count(f) as u64)),
                UiAction::AdminAccountFilter(f),
                f == filter,
            )
        })
        .collect();
        let mut toolbar = div().flex().items_center().gap(px(10.)).flex_shrink_0();
        if let Some(search) = self.admin_search_box() {
            toolbar = toolbar.child(search.flex_1().min_w_0());
        }
        toolbar = toolbar.child(self.kit_segmented("admin-accounts-filter", segments, false, cx));
        let mut indices: Vec<usize> = active
            .into_iter()
            .filter(|i| {
                let a = &self.admin.accounts[*i];
                filter.keeps(a)
                    && a["id"]
                        .as_str()
                        .unwrap_or_default()
                        .to_lowercase()
                        .contains(&query)
            })
            .collect();
        // Les admins d'abord, comme l'ancienne fenêtre des permissions.
        indices.sort_by_key(|i| self.admin.accounts[*i]["admin"] != true);
        let n = indices.len();
        let entity = cx.entity();
        let accounts = uniform_list("admin-accounts-list", n, move |range, _, cx| {
            entity.update(cx, |this, cx| {
                range
                    .map(|i| this.admin_account_row(indices[i], cx))
                    .collect::<Vec<_>>()
            })
        })
        .track_scroll(&self.admin.account_scroll)
        .flex_1()
        .min_h_0();
        let mut body = div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(toolbar);
        if let Some(e) = self.admin.errors.get("accounts") {
            body = body.child(
                div()
                    .text_size(px(12.))
                    .text_color(p.error)
                    .child(e.clone()),
            );
        }
        body = body.child(
            div()
                .relative()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .child(self.record_bounds("admin-accounts-list"))
                .child(accounts)
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .right_0()
                        .bottom_0()
                        .w(px(8.))
                        .child(self.record_bounds("admin-accounts-scrollbar"))
                        .child(self.scrollbar_over(
                            "admin-accounts",
                            ScrollbarAxis::Vertical,
                            &self.admin.account_scroll,
                        )),
                ),
        );
        if n == 0 {
            body = body.child(self.caption(if self.admin_loading(AdminRead::Accounts) {
                t("gpui.ui.loading")
            } else {
                t("admin.activeUsers.none")
            }));
        }
        body.child(
            self.kit_note(t("gpui.adminWindow.accounts.note"))
                .flex_shrink_0(),
        )
    }

    fn admin_rooms_body(&mut self, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let query = self.admin_search_query(cx);
        let local_server = self.admin_local_server();
        let mut body = div().flex_1().min_h_0().flex().flex_col().gap(px(12.));
        // Sous-titre : nom du serveur puis description, comme
        // `GestionSalonsServeur` (le nom d'hôte vient du compte).
        body = body.child(
            div()
                .flex_shrink_0()
                .px(px(4.))
                .text_size(px(12.))
                .text_color(p.outline)
                .child(if local_server.is_empty() {
                    t("admin.actions.roomsScope").to_owned()
                } else {
                    format!("{local_server} · {}", t("admin.actions.roomsScope"))
                }),
        );
        if let Some(search) = self.admin_search_box() {
            body = body.child(search.flex_shrink_0());
        }
        let rooms = classify_rooms(
            &self.admin.rooms,
            &self.rooms,
            self.admin_room(),
            &self.admin.hierarchy,
            &local_server,
        );
        let mut filters = div().flex().flex_wrap().gap(px(6.)).flex_shrink_0();
        for kind in [
            "",
            "spaces",
            "channels",
            "dm",
            "libraries",
            "other",
            "federated",
        ] {
            let count = rooms
                .iter()
                .filter(|r| kind.is_empty() || r.kind == kind)
                .count();
            let selected = self.admin.room_filter == kind;
            let key = format!("admin-filter-{kind}");
            let accent_hover = self.hover_fill(p.accent);
            filters = filters.child(
                self.bare_control(
                    SharedString::from(key.clone()),
                    UiAction::AdminRoomFilter(kind.into()),
                    cx,
                )
                .relative()
                .h(px(28.))
                .px(px(11.))
                .rounded(px(14.))
                .border_1()
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .whitespace_nowrap()
                .when(selected, |d| {
                    d.border_color(p.accent)
                        .bg(p.accent)
                        .text_color(p.on_accent)
                        .hover(move |s| s.bg(accent_hover))
                })
                .when(!selected, |d| {
                    d.border_color(p.outline_variant)
                        .text_color(p.muted)
                        .hover(move |s| s.bg(p.highest))
                })
                .child(format!(
                    "{} · {count}",
                    if kind.is_empty() {
                        t("admin.actions.allRooms")
                    } else {
                        kind_label(kind)
                    }
                ))
                .child(self.record_bounds(&key)),
            );
        }
        body = body.child(filters);
        if let Some(e) = self.admin.errors.get("rooms") {
            body = body.child(
                div()
                    .text_size(px(12.))
                    .text_color(p.error)
                    .child(e.clone()),
            );
        }
        let rooms: Vec<_> = rooms
            .into_iter()
            .filter(|r| {
                (self.admin.room_filter.is_empty() || r.kind == self.admin.room_filter)
                    && format!("{} {} {}", r.id, r.name, r.parents)
                        .to_lowercase()
                        .contains(&query)
            })
            .collect();
        let n = rooms.len();
        let mut rows = Vec::new();
        let mut previous = None;
        for (i, r) in rooms.iter().enumerate() {
            if previous != Some(r.kind) {
                rows.push(RoomRow::Header(
                    r.kind,
                    rooms.iter().filter(|v| v.kind == r.kind).count(),
                ));
                previous = Some(r.kind);
            }
            rows.push(RoomRow::Room(i, r.clone()));
            // La confirmation est une ligne à part : les lignes de salon
            // gardent toutes la même hauteur.
            if self.admin.confirm_room.as_deref() == Some(r.id.as_str()) {
                rows.push(RoomRow::Confirm(r.clone()));
            }
        }
        let state = self
            .admin
            .room_list
            .get_or_insert_with(|| ListState::new(0, ListAlignment::Top, px(200.)))
            .clone();
        if rows != self.admin.room_rows {
            let scroll = state.logical_scroll_top();
            let anchor = self.admin.room_rows.get(scroll.item_ix);
            let index = anchor.and_then(|anchor| {
                rows.iter().position(|r| match (anchor, r) {
                    (RoomRow::Room(_, a), RoomRow::Room(_, b)) => a.id == b.id,
                    (RoomRow::Header(a, _), RoomRow::Header(b, _)) => a == b,
                    _ => false,
                })
            });
            state.reset(rows.len());
            if !self.admin.room_rows.is_empty() {
                state.scroll_to(ListOffset {
                    item_ix: index.unwrap_or(scroll.item_ix).min(rows.len()),
                    offset_in_item: scroll.offset_in_item,
                });
            }
            self.admin.room_rows = rows;
        }
        let entity = cx.entity();
        let scroll_state = state.clone();
        let rooms_list = list(state, move |index, _, cx| {
            entity.update(cx, |this, cx| match this.admin.room_rows.get(index).cloned() {
                Some(RoomRow::Header(kind, count)) => {
                    let icon = match kind {
                        "spaces" => IconName::Users,
                        "libraries" => IconName::Soundboard,
                        "dm" => IconName::MessageCircle,
                        "federated" | "other" => IconName::Server,
                        _ => IconName::Hash,
                    };
                    div()
                        .relative()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .h(px(32.))
                        .pt(px(8.))
                        .pl(px(4.))
                        .text_size(px(11.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.outline)
                        .child(Icon::new(icon).size(px(14.)))
                        .child(format!("{} · {count}", kind_label(kind)).to_uppercase())
                        .child(this.record_bounds(&format!("admin-room-group-{kind}")))
                        .into_any_element()
                }
                Some(RoomRow::Room(i, r)) => this.admin_room_row(&r, i, cx),
                Some(RoomRow::Confirm(r)) => this.admin_room_confirm(&r, cx),
                None => div().into_any_element(),
            })
        })
        .with_sizing_behavior(ListSizingBehavior::Auto)
        .flex_1()
        .min_h_0();
        body = body.child(
            div()
                .relative()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .child(self.record_bounds("admin-rooms-list"))
                .child(rooms_list)
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .right_0()
                        .bottom_0()
                        .w(px(8.))
                        .child(self.record_bounds("admin-rooms-scrollbar"))
                        .child(self.scrollbar_over(
                            "admin-rooms",
                            ScrollbarAxis::Vertical,
                            &scroll_state,
                        )),
                ),
        );
        if n == 0 {
            body = body.child(self.caption(if self.admin_loading(AdminRead::Rooms) {
                t("gpui.ui.loading")
            } else if query.is_empty() {
                t("admin.actions.noRooms")
            } else {
                t("admin.actions.noMatchingRooms")
            }));
        }
        body
    }
}

#[cfg(test)]
mod tests {
    use super::{AccountFilter, AdminSection, grouped};
    use serde_json::json;

    #[test]
    fn sections_have_distinct_ids() {
        let ids: std::collections::BTreeSet<_> =
            AdminSection::ALL.iter().map(|s| s.id()).collect();
        assert_eq!(ids.len(), AdminSection::ALL.len());
    }

    #[test]
    fn account_filters_keep_admins_or_suspended_accounts() {
        let admin = json!({"admin": true, "suspended": false});
        let suspended = json!({"admin": false, "suspended": true});
        assert!(AccountFilter::All.keeps(&admin) && AccountFilter::All.keeps(&suspended));
        assert!(AccountFilter::Admins.keeps(&admin) && !AccountFilter::Admins.keeps(&suspended));
        assert!(AccountFilter::Suspended.keeps(&suspended) && !AccountFilter::Suspended.keeps(&admin));
    }

    #[test]
    fn counts_are_grouped_by_thousands() {
        assert_eq!(grouped(7), "7");
        assert_eq!(grouped(1512), "1\u{a0}512");
        assert_eq!(grouped(1_234_567), "1\u{a0}234\u{a0}567");
    }
}
