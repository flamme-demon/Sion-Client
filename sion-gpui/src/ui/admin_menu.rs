//! Sion administration: independent sidebar, requests and modal dialogs.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum AdminRead {
    Accounts,
    Stats,
    Health,
    Rooms,
}
impl AdminRead {
    fn key(self) -> &'static str {
        match self {
            Self::Accounts => "accounts",
            Self::Stats => "stats",
            Self::Health => "health",
            Self::Rooms => "rooms",
        }
    }
    fn query(self) -> Query {
        match self {
            Self::Accounts => Query::AdminAccounts,
            Self::Stats => Query::AdminStats,
            Self::Health => Query::AdminHealth,
            Self::Rooms => Query::AdminRooms,
        }
    }
}
pub(super) enum AdminRequest {
    Read(AdminRead),
    Delete(String),
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum AdminDialog {
    Users,
    Permissions,
    Rooms,
}
#[derive(Default)]
pub(super) struct AdminState {
    pub open: bool,
    scope: String,
    owner: String,
    generation: u64,
    requests: BTreeMap<u64, AdminRequest>,
    retired: std::collections::BTreeSet<u64>,
    accounts: Vec<Value>,
    rooms: Vec<Value>,
    stats: Value,
    health: Value,
    errors: BTreeMap<&'static str, String>,
    pub dialog: Option<AdminDialog>,
    search: Option<Entity<InputState>>,
    search_subscription: Option<Subscription>,
    room_filter: String,
    confirm_room: Option<String>,
    deleting: bool,
    room_rows: Vec<RoomRow>,
    room_list: Option<ListState>,
    #[cfg(debug_assertions)]
    pub preview_count: usize,
    #[cfg(debug_assertions)]
    preview_hold: bool,
    #[cfg(debug_assertions)]
    preview_navigation: bool,
}
fn pending(a: &Value) -> bool {
    a["inactive"] != true && (a["suspended"] == true || a["isolated"] == true)
}
fn local_name(id: &str) -> &str {
    id.strip_prefix('@')
        .unwrap_or(id)
        .split(':')
        .next()
        .unwrap_or(id)
}
#[derive(Clone, PartialEq, Eq)]
struct RoomView {
    id: String,
    name: String,
    kind: &'static str,
    parents: String,
    voice: bool,
    manageable: bool,
}
#[derive(Clone, PartialEq, Eq)]
enum RoomRow {
    Header(&'static str, usize),
    Room(usize, RoomView),
}
fn kind_order(kind: &str) -> usize {
    match kind {
        "spaces" => 0,
        "channels" => 1,
        "dm" => 2,
        "libraries" => 3,
        _ => 4,
    }
}
fn kind_label(kind: &str) -> &'static str {
    t(match kind {
        "spaces" => "admin.actions.sectionSpaces",
        "libraries" => "admin.actions.sectionLibraries",
        "dm" => "admin.actions.sectionDMs",
        "channels" => "admin.actions.sectionChannels",
        _ => "admin.actions.sectionUnknown",
    })
}
fn classify_rooms(raw: &[Value], known: &[Salon], admin: Option<&str>) -> Vec<RoomView> {
    let mut out = raw
        .iter()
        .filter_map(|v| {
            let id = v["id"].as_str()?;
            if Some(id) == admin {
                return None;
            }
            let r = known.iter().find(|r| r.id == id);
            let ty = v["room_type"].as_str().unwrap_or_default();
            let parents: Vec<_> = known
                .iter()
                .filter(|r| {
                    r.is_space
                        && (r.space_children.iter().any(|c| c == id)
                            || r.board_room_id.as_deref() == Some(id))
                })
                .collect();
            let library = known.iter().any(|r| r.board_room_id.as_deref() == Some(id));
            let kind = if r.is_some_and(|r| r.is_space) || ty == "m.space" {
                "spaces"
            } else if r.is_some_and(|r| r.is_soundboard) || library || ty == "com.sion.board" {
                "libraries"
            } else if r.is_some_and(|r| r.is_dm) {
                "dm"
            } else if r.is_some()
                || !ty.is_empty()
                || v["name"].as_str().is_some_and(|n| !n.is_empty())
            {
                "channels"
            } else {
                "other"
            };
            Some(RoomView {
                id: id.into(),
                name: r
                    .map(|r| r.name.clone())
                    .filter(|n| !n.is_empty())
                    .or_else(|| v["name"].as_str().map(str::to_owned))
                    .unwrap_or_else(|| t("admin.actions.unknownRoomName").into()),
                kind,
                parents: parents
                    .iter()
                    .map(|r| r.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
                voice: r.is_some_and(|r| r.has_voice) || ty == "m.voice_channel",
                manageable: r.is_some_and(|r| r.is_space && r.membership == "join"),
            })
        })
        .collect::<Vec<_>>();
    out.sort_by(|a, b| {
        kind_order(a.kind)
            .cmp(&kind_order(b.kind))
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.id.cmp(&b.id))
    });
    out
}

impl SionApp {
    fn admin_button(
        &self,
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        action: UiAction,
        cx: &mut Context<Self>,
    ) -> Button {
        let id = id.into();
        self.button(id.clone(), label, action, cx)
            .relative()
            .h(px(34.))
            .px(px(14.))
            .rounded(px(12.))
            .text_size(px(12.))
            .when(self.preview_mode, |b| b.child(self.record_bounds(&id)))
    }
    pub(super) fn close_admin(&mut self) {
        self.admin.open = false;
        self.admin.dialog = None;
        self.admin.search = None;
        self.admin.search_subscription = None;
        self.admin.confirm_room = None;
        self.admin.generation += 1;
        for (id, r) in std::mem::take(&mut self.admin.requests) {
            if matches!(r, AdminRequest::Read(_)) {
                self.backend.dispatch(Action::CancelAdmin(id));
            }
            self.admin.retired.insert(id);
        }
        while self.admin.retired.len() > 256 {
            self.admin.retired.pop_first();
        }
    }
    pub(super) fn reset_admin(&mut self) {
        if self.admin.open
            && self.overlay.as_ref().is_some_and(|o| {
                matches!(
                    o.kind,
                    OverlayKind::Form(
                        FormKind::AdminAccount(_) | FormKind::CreateRoom | FormKind::AdminCommand
                    )
                )
            })
        {
            self.overlay = None;
        }
        self.close_admin();
        self.admin.accounts.clear();
        self.admin.rooms.clear();
        self.admin.stats = Value::Null;
        self.admin.health = Value::Null;
        self.admin.owner.clear();
        self.admin.deleting = false;
        self.admin.errors.clear();
    }
    pub(super) fn open_admin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.server_admin() {
            return;
        }
        self.close_message_preview_if_open(window);
        self.close_image_gallery(window);
        self.close_admin();
        if self.admin.owner != self.user_id() {
            self.reset_admin();
        }
        self.admin.owner = self.user_id().into();
        self.admin.open = true;
        self.overlay = None;
        self.sync_admin_scope();
        for r in [AdminRead::Stats, AdminRead::Accounts, AdminRead::Health] {
            self.admin_read(r);
        }
        let generation = self.admin.generation;
        cx.spawn_in(window, async move |view, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(60))
                    .await;
                if !view
                    .update(cx, |this, cx| {
                        if !this.admin.open || this.admin.generation != generation {
                            return false;
                        }
                        this.admin_read(AdminRead::Stats);
                        this.admin_read(AdminRead::Health);
                        cx.notify();
                        true
                    })
                    .unwrap_or(false)
                {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }
    pub(super) fn sync_admin_scope(&mut self) {
        if !self.admin.open {
            return;
        }
        let scope = self
            .preferences
            .active_space
            .clone()
            .filter(|s| s != "@dm")
            .unwrap_or_default();
        if scope == self.admin.scope {
            return;
        }
        let ids: Vec<_> = self
            .admin
            .requests
            .iter()
            .filter_map(|(id, r)| {
                matches!(r, AdminRequest::Read(AdminRead::Accounts)).then_some(*id)
            })
            .collect();
        for id in ids {
            self.admin.requests.remove(&id);
            self.admin.retired.insert(id);
            self.backend.dispatch(Action::CancelAdmin(id));
        }
        self.admin.scope = scope;
        self.admin.accounts.clear();
        self.admin_read(AdminRead::Accounts);
    }
    fn admin_loading(&self, r: AdminRead) -> bool {
        self.admin
            .requests
            .values()
            .any(|v| matches!(v,AdminRequest::Read(k) if *k==r))
    }
    fn admin_read(&mut self, r: AdminRead) {
        if !self.admin.open || self.admin_loading(r) {
            return;
        }
        let id = self.next_request();
        self.admin.requests.insert(id, AdminRequest::Read(r));
        self.admin.errors.remove(r.key());
        #[cfg(debug_assertions)]
        if self.preview_mode {
            if !self.admin.preview_hold {
                let data = self.admin_fixture(r);
                self.admin_result(id, Ok(data));
            }
            return;
        }
        self.backend.dispatch(Action::Query {
            id,
            kind: r.query(),
            room: self.admin.scope.clone(),
            term: String::new(),
        });
    }
    pub(super) fn admin_event(&mut self, event: &Event) -> bool {
        match event {
            Event::Completed { id, data } => self.admin_result(*id, Ok(data.clone())),
            Event::Failed {
                id: Some(id),
                message,
            } => self.admin_result(*id, Err(message.clone())),
            _ => false,
        }
    }
    fn admin_result(&mut self, id: u64, result: Result<Value, String>) -> bool {
        if self.admin.retired.remove(&id) {
            return true;
        }
        let Some(r) = self.admin.requests.remove(&id) else {
            return false;
        };
        if !self.admin.open {
            return true;
        }
        match r {
            AdminRequest::Read(r) => match result {
                Err(e) => {
                    self.admin.errors.insert(r.key(), e);
                }
                Ok(v) => match r {
                    AdminRead::Accounts => {
                        self.admin.accounts = v["accounts"].as_array().cloned().unwrap_or_default();
                        if let Some(e) = v["admission_error"].as_str() {
                            self.admin.errors.insert("accounts", e.into());
                        }
                    }
                    AdminRead::Stats => self.admin.stats = v,
                    AdminRead::Health => self.admin.health = v,
                    AdminRead::Rooms => {
                        self.admin.rooms = v["rooms"].as_array().cloned().unwrap_or_default()
                    }
                },
            },
            AdminRequest::Delete(room) => {
                self.admin.deleting = false;
                match result {
                    Ok(v) => {
                        self.admin.rooms.retain(|r| r["id"] != room);
                        self.admin.confirm_room = None;
                        if v["partial_failures"]
                            .as_array()
                            .is_some_and(|a| !a.is_empty())
                        {
                            self.admin
                                .errors
                                .insert("rooms", t("gpui.adminPartialLeave").into());
                        }
                        self.admin_read(AdminRead::Stats);
                    }
                    Err(e) => {
                        self.admin.errors.insert("rooms", e);
                    }
                }
            }
        }
        true
    }
    pub(super) fn admin_refresh(&mut self) {
        for r in [AdminRead::Stats, AdminRead::Accounts, AdminRead::Health] {
            self.admin_read(r);
        }
        if self.admin.dialog == Some(AdminDialog::Rooms) {
            self.admin_read(AdminRead::Rooms);
        }
    }
    pub(super) fn open_admin_dialog(
        &mut self,
        d: AdminDialog,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.admin.open || !self.server_admin() {
            return;
        }
        self.admin.dialog = Some(d);
        self.admin.room_list = None;
        self.admin.room_rows.clear();
        self.admin.confirm_room = None;
        self.admin.room_filter.clear();
        let search = cx.new(|cx| {
            InputState::new(window, cx).placeholder(if d == AdminDialog::Rooms {
                t("admin.actions.searchRooms")
            } else {
                t("members.search")
            })
        });
        self.admin.search_subscription =
            Some(cx.subscribe(&search, |this, _, _: &InputEvent, cx| {
                this.admin.confirm_room = None;
                cx.notify();
            }));
        self.admin.search = Some(search);
        self.admin_read(if d == AdminDialog::Rooms {
            AdminRead::Rooms
        } else {
            AdminRead::Accounts
        });
        cx.notify();
    }
    pub(super) fn open_admin_form(
        &mut self,
        k: FormKind,
        target: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.admin.open || !self.server_admin() {
            return;
        }
        let create = matches!(k, FormKind::CreateRoom);
        self.open_form(k, target, window, cx);
        if create {
            if let Some(o) = &mut self.overlay {
                o.room.clear();
                o.title = t("channels.createTitle").into();
                o.flags.insert("public", true);
                o.flags.insert("encrypted", false);
                o.flags.remove("library");
            }
        }
    }
    pub(super) fn admin_close_level(&mut self) -> bool {
        if !self.admin.open {
            return false;
        }
        if self.admin.deleting
            || self.overlay.as_ref().is_some_and(|o| {
                o.request.is_some()
                    && matches!(
                        o.kind,
                        OverlayKind::Form(
                            FormKind::AdminAccount(_)
                                | FormKind::CreateRoom
                                | FormKind::AdminCommand
                        )
                    )
            })
        {
            return true;
        }
        if self.overlay.is_none() {
            if self.admin.dialog.take().is_some() {
                self.admin.search = None;
                self.admin.search_subscription = None;
            } else {
                self.close_admin();
            }
            return true;
        }
        false
    }
    pub(super) fn admin_outside(&mut self, pos: Point<Pixels>, cx: &mut Context<Self>) {
        if !self.admin.open || self.admin.dialog.is_some() || self.overlay.is_some() {
            return;
        }
        let b = self.module_bounds.borrow();
        let inside = ["admin-panel", "header-admin", "rail-admin"]
            .iter()
            .any(|k| b.get(*k).is_some_and(|b| b.contains(&pos)));
        drop(b);
        if !inside {
            self.close_admin();
            cx.notify();
        }
    }
    pub(super) fn confirm_admin_room(&mut self, room: String) {
        if !self.admin.open || !self.server_admin() || self.admin.deleting {
            return;
        }
        if !classify_rooms(&self.admin.rooms, &self.rooms, self.admin_room())
            .iter()
            .any(|r| r.id == room && r.kind != "dm")
        {
            return;
        }
        let id = self.next_request();
        self.admin.deleting = true;
        self.admin.errors.remove("rooms");
        self.admin
            .requests
            .insert(id, AdminRequest::Delete(room.clone()));
        #[cfg(debug_assertions)]
        if self.preview_mode {
            self.preview_admin_action("delete-room", &room, "", json!({"confirmed":true}));
            self.admin_result(id, Ok(json!({"deleted_room":room})));
            return;
        }
        self.backend.dispatch(Action::Mutate {
            id,
            kind: Mutation::AdminDeleteRoom,
            room: String::new(),
            target: room,
            fields: json!({"confirmed":true}),
        });
    }
    #[cfg(debug_assertions)]
    fn admin_fixture(&self, r: AdminRead) -> Value {
        if let Some(v) = std::fs::read(
            self.backend
                .directory
                .join(format!("preview-admin-{}.json", r.key())),
        )
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        {
            return v;
        }
        match r {
            AdminRead::Accounts => {
                json!({"accounts":(0..self.admin.preview_count.max(8)).map(|i|json!({"id":if i==0{self.user_id().to_owned()}else{format!("@membre{i:04}:sion.test")},"admin":i<2,"inactive":false,"suspended":i==2,"isolated":i==3})).collect::<Vec<_>>()})
            }
            AdminRead::Stats => {
                json!({"version":{"name":"Continuwuity","version":"0.5.0"},"users":{"count":1512},"total_rooms":21,"errors":[]})
            }
            AdminRead::Health => json!({"uptime":"2 jours, 14 heures","ram":"128 MiB"}),
            AdminRead::Rooms => {
                json!({"rooms":self.rooms.iter().map(|r|json!({"id":r.id,"name":r.name,"room_type":if r.is_space{"m.space"}else if r.is_soundboard{"com.sion.board"}else{""}})).chain([json!({"id":"!unknown:sion.test","name":null}),json!({"id":"!library:sion.test","name":"Bibliothèque commune","room_type":"com.sion.board"})]).collect::<Vec<_>>()})
            }
        }
    }
    #[cfg(debug_assertions)]
    pub(super) fn preview_admin_action(
        &mut self,
        action: &str,
        target: &str,
        room: &str,
        fields: Value,
    ) {
        if action == "create-room" {
            if let Some(mut created) = self.rooms.first().cloned() {
                created.id = "!created:sion.test".into();
                created.name = fields["name"].as_str().unwrap_or_default().into();
                created.has_voice = fields["voice"] == true;
                created.is_dm = false;
                created.is_space = false;
                created.is_soundboard = false;
                self.rooms.push(created);
            }
        } else if let Some(a) = self.admin.accounts.iter_mut().find(|a| a["id"] == target) {
            match action {
                "promote" => a["admin"] = json!(true),
                "demote" => a["admin"] = json!(false),
                "deactivate" => a["inactive"] = json!(true),
                "approve" => {
                    a["suspended"] = json!(false);
                    a["isolated"] = json!(false);
                }
                _ => {}
            }
            let _ = crate::config::private_write(
                &self.backend.directory.join("preview-admin-accounts.json"),
                &serde_json::to_vec(&json!({"accounts":self.admin.accounts})).unwrap(),
            );
        }
        let _ = crate::config::private_write(
            &self.backend.directory.join("preview-admin-action.json"),
            &serde_json::to_vec(
                &json!({"action":action,"target":target,"room":room,"fields":fields}),
            )
            .unwrap(),
        );
    }

    fn admin_card(&self, id: &str) -> Stateful<Div> {
        div()
            .id(SharedString::from(id.to_owned()))
            .relative()
            .rounded(px(16.))
            .bg(self.palette.card)
            .px(px(16.))
            .py(px(14.))
            .flex()
            .flex_col()
            .flex_shrink_0()
            .child(self.record_bounds(id))
    }
    fn admin_label(&self, label: &str) -> Div {
        div()
            .text_size(px(11.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(self.palette.muted)
            .mb(px(10.))
            .child(label.to_uppercase())
    }
    fn admin_stat(
        &self,
        id: &str,
        label: &str,
        value: String,
        action: Option<UiAction>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut d = div()
            .id(SharedString::from(id.to_owned()))
            .relative()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(6.))
            .px(px(4.))
            .py(px(5.))
            .rounded(px(8.))
            .text_size(px(12.));
        if let Some(a) = action {
            d = d
                .cursor_pointer()
                .hover(|s| s.bg(self.palette.high))
                .on_click(cx.listener(move |this, _, window, cx| this.act(a.clone(), window, cx)));
        }
        d.child(
            div()
                .min_w_0()
                .text_color(self.palette.muted)
                .child(label.to_owned()),
        )
        .child(
            div()
                .max_w(px(138.))
                .text_ellipsis()
                .font_weight(FontWeight::SEMIBOLD)
                .child(value),
        )
        .child(self.record_bounds(id))
        .into_any_element()
    }
    pub(super) fn render_admin_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let mut actions = self
            .admin_card("admin-actions")
            .px(px(12.))
            .py(px(10.))
            .gap(px(6.));
        for (id, label, icon, a) in [
            (
                "admin-create",
                t("admin.actions.createRoom"),
                IconName::Plus,
                UiAction::AdminForm(FormKind::CreateRoom, String::new()),
            ),
            (
                "admin-rooms",
                t("admin.actions.manageRooms"),
                IconName::Server,
                UiAction::AdminDialog(AdminDialog::Rooms),
            ),
            (
                "admin-permissions",
                t("admin.actions.permissions"),
                IconName::Shield,
                UiAction::AdminDialog(AdminDialog::Permissions),
            ),
        ] {
            actions = actions.child(
                div()
                    .id(id)
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.act(a.clone(), window, cx)),
                    )
                    .relative()
                    .w_full()
                    .h(px(40.))
                    .px(px(12.))
                    .gap(px(10.))
                    .justify_start()
                    .rounded(px(12.))
                    .bg(p.high)
                    .text_color(p.muted)
                    .text_size(px(12.))
                    .hover(|s| s.bg(p.accent_container))
                    .child(Icon::new(icon).size(px(16.)))
                    .child(label)
                    .child(self.record_bounds(id)),
            );
        }
        let indices: Vec<_> = self
            .admin
            .accounts
            .iter()
            .enumerate()
            .filter_map(|(i, a)| pending(a).then_some(i))
            .collect();
        let mut approvals = self.admin_card("admin-pending").px(px(8.)).child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .px(px(8.))
                .mb(px(8.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(self.admin_label(t("admin.pending.title")).mb_0())
                        .when(!indices.is_empty(), |d| {
                            d.child(
                                div()
                                    .rounded(px(10.))
                                    .px(px(7.))
                                    .text_size(px(10.))
                                    .bg(p.error)
                                    .text_color(rgb(0xffffff))
                                    .child(indices.len().to_string()),
                            )
                        }),
                )
                .child(
                    self.icon_control(
                        "admin-refresh",
                        IconName::RefreshCw,
                        UiAction::AdminRefresh,
                        cx,
                    )
                    .relative()
                    .size(px(24.))
                    .child(self.record_bounds("admin-refresh")),
                ),
        );
        if let Some(e) = self.admin.errors.get("accounts") {
            approvals = approvals.child(
                div()
                    .px_2()
                    .text_size(px(11.))
                    .text_color(p.error)
                    .child(e.clone()),
            );
        }
        if indices.is_empty() {
            approvals = approvals.child(
                div()
                    .py(px(12.))
                    .px_2()
                    .text_size(px(12.))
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
            approvals = approvals.child(
                uniform_list("admin-pending-list", n, move |range, _, cx| {
                    entity.update(cx, |this, cx| {
                        range
                            .map(|i| this.admin_account_row(indices[i], true, false, cx))
                            .collect::<Vec<_>>()
                    })
                })
                .h(px(n.min(6) as f32 * 52.)),
            );
        }
        let stats = self.admin.stats.clone();
        let health = self.admin.health.clone();
        let loading = self.admin_loading(AdminRead::Stats);
        let count = |v: &Value| {
            v.as_u64()
                .map(|n| n.to_string())
                .unwrap_or_else(|| if loading { "…" } else { "N/A" }.into())
        };
        let users = self
            .admin_card("admin-users-card")
            .child(self.admin_label(t("admin.users.title")))
            .child(self.admin_stat(
                "admin-connected",
                t("admin.users.connected"),
                "N/A".into(),
                None,
                cx,
            ))
            .child(self.admin_stat(
                "admin-registered",
                t("admin.users.registered"),
                count(&stats["users"]["count"]),
                Some(UiAction::AdminDialog(AdminDialog::Users)),
                cx,
            ));
        let rooms = self
            .admin_card("admin-rooms-card")
            .child(self.admin_label(t("admin.rooms.title")))
            .child(
                self.admin_stat(
                    "admin-voice-count",
                    t("admin.rooms.voice"),
                    self.rooms
                        .iter()
                        .filter(|r| r.has_voice)
                        .count()
                        .to_string(),
                    None,
                    cx,
                ),
            )
            .child(
                self.admin_stat(
                    "admin-text-count",
                    t("admin.rooms.text"),
                    self.rooms
                        .iter()
                        .filter(|r| !r.has_voice)
                        .count()
                        .to_string(),
                    None,
                    cx,
                ),
            )
            .child(self.admin_stat(
                "admin-total-count",
                t("admin.rooms.total"),
                count(&stats["total_rooms"]),
                None,
                cx,
            ));
        let version = if stats["version"].is_object() {
            format!(
                "{} {}",
                stats["version"]["name"].as_str().unwrap_or_default(),
                stats["version"]["version"].as_str().unwrap_or_default()
            )
        } else {
            if loading { "…" } else { "N/A" }.into()
        };
        let mut server = self
            .admin_card("admin-server-card")
            .child(self.admin_label(t("admin.server.title")))
            .child(self.admin_stat(
                "admin-version",
                t("admin.server.version"),
                version,
                None,
                cx,
            ));
        for (id, label, key) in [
            ("admin-uptime", "admin.server.uptime", "uptime"),
            ("admin-memory", "admin.server.ram", "ram"),
        ] {
            let value = health[key]
                .as_str()
                .unwrap_or(if self.admin_loading(AdminRead::Health) {
                    "…"
                } else {
                    "N/A"
                })
                .to_owned();
            server = server.child(self.admin_stat(id, t(label), value, None, cx));
        }
        if stats["errors"].as_array().is_some_and(|a| !a.is_empty()) {
            server = server.child(
                div()
                    .mt_2()
                    .text_size(px(11.))
                    .text_color(p.outline)
                    .child(t("gpui.adminStatsPartial")),
            );
        }
        for k in ["stats", "health"] {
            if let Some(e) = self.admin.errors.get(k) {
                server = server.child(
                    div()
                        .mt_2()
                        .text_size(px(11.))
                        .text_color(p.error)
                        .child(e.clone()),
                );
            }
        }
        let mut header = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .pt(px(20.))
            .px(px(20.))
            .pb(px(16.))
            .flex_shrink_0()
            .child(Icon::new(IconName::Settings).size(px(16.)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_ellipsis()
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t("admin.title")),
            );
        if let Some(room) = self.admin_room() {
            header = header.child(
                self.icon_control(
                    "open-admin-room",
                    IconName::MessageCircle,
                    UiAction::Room(room.into()),
                    cx,
                )
                .relative()
                .size(px(20.))
                .child(self.record_bounds("open-admin-room")),
            );
        }
        header = header.child(
            self.icon_control("close-admin", IconName::X, UiAction::Close, cx)
                .relative()
                .size(px(20.))
                .child(self.record_bounds("close-admin")),
        );
        div()
            .relative()
            .w(px(if f32::from(window.viewport_size().width) < 700. {
                f32::from(window.viewport_size().width)
            } else {
                280.
            }))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(p.surface)
            .child(self.record_bounds("admin-panel"))
            .child(header)
            .child(
                div()
                    .id("admin-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(12.))
                    .pb(px(12.))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(actions)
                    .child(approvals)
                    .child(users)
                    .child(rooms)
                    .child(server)
                    .child(self.action_menu(
                        "admin-more",
                        vec![
                            (
                                t("gpui.ui.run_an_administration_command").into(),
                                UiAction::AdminForm(FormKind::AdminCommand, String::new()),
                            ),
                            (
                                t("admin.tokens.title").into(),
                                UiAction::AdminForm(
                                    FormKind::AdminCommand,
                                    "!admin token list".into(),
                                ),
                            ),
                        ],
                        cx,
                    )),
            )
            .into_any_element()
    }
    fn admin_account_row(
        &self,
        index: usize,
        admission: bool,
        permissions: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(a) = self.admin.accounts.get(index) else {
            return div()
                .h(px(if admission { 52. } else { 64. }))
                .into_any_element();
        };
        let p = self.palette;
        let id = a["id"].as_str().unwrap_or_default().to_owned();
        let mut body = div()
            .size_full()
            .rounded(px(12.))
            .bg(p.high)
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(6.))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .flex()
                            .items_center()
                            .text_ellipsis()
                            .child(local_name(&id).to_owned())
                            .when(admission, |d| {
                                d.child(
                                    div()
                                        .ml_1()
                                        .px_1()
                                        .rounded(px(6.))
                                        .text_size(px(9.))
                                        .bg(if a["suspended"] == true {
                                            p.error_container
                                        } else {
                                            p.secondary_container
                                        })
                                        .child(t(if a["suspended"] == true {
                                            "admin.pending.badgeSuspended"
                                        } else {
                                            "admin.pending.badgeToken"
                                        })),
                                )
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(10.))
                            .text_color(p.outline)
                            .text_ellipsis()
                            .child(id.clone()),
                    ),
            );
        if id != self.user_id() && a["inactive"] != true {
            if admission {
                for (action, label) in [("approve", "✓"), ("deactivate", "×")] {
                    body = body.child(
                        self.control(
                            SharedString::from(format!("admin-{action}-{index}")),
                            UiAction::AdminForm(FormKind::AdminAccount(action), id.clone()),
                            cx,
                        )
                        .relative()
                        .w(px(32.))
                        .h(px(25.))
                        .rounded(px(14.))
                        .bg(if action == "approve" {
                            p.accent
                        } else {
                            p.error_container
                        })
                        .text_color(if action == "approve" {
                            p.on_accent
                        } else {
                            p.error
                        })
                        .child(label)
                        .child(self.record_bounds(&format!("admin-{action}-{index}"))),
                    );
                }
            } else if permissions {
                let action = if a["admin"] == true {
                    "demote"
                } else {
                    "promote"
                };
                body = body.child(
                    self.admin_button(
                        SharedString::from(format!("admin-{action}-{index}")),
                        t(if action == "demote" {
                            "admin.actions.removeAdmin"
                        } else {
                            "admin.actions.makeAdmin"
                        }),
                        UiAction::AdminForm(FormKind::AdminAccount(action), id.clone()),
                        cx,
                    )
                    .small(),
                );
            }
        }
        div()
            .relative()
            .h(px(if admission { 52. } else { 64. }))
            .py(px(2.))
            .child(self.record_bounds(&format!(
                "admin-{}account-{index}",
                if admission { "pending-" } else { "" }
            )))
            .child(body)
            .into_any_element()
    }
    fn admin_shell(
        &self,
        title: String,
        width: f32,
        height: f32,
        body: AnyElement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .id("admin-dialog-backdrop")
            .absolute()
            .inset_0()
            .bg(rgba(0x00000080))
            .flex()
            .items_center()
            .justify_center()
            .on_click(cx.listener(|this, _, window, cx| this.act(UiAction::Close, window, cx)))
            .child(
                div()
                    .id("admin-dialog")
                    .relative()
                    .w(px(width))
                    .max_w(relative(0.94))
                    .when(height > 0., |d| d.h(px(height)))
                    .max_h(relative(0.90))
                    .rounded(px(24.))
                    .bg(self.palette.card)
                    .p(px(24.))
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .shadow_lg()
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(self.record_bounds("admin-dialog"))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .flex_shrink_0()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(18.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(title),
                            )
                            .child(
                                self.icon_control(
                                    "admin-dialog-close",
                                    IconName::X,
                                    UiAction::Close,
                                    cx,
                                )
                                .relative()
                                .size(px(24.))
                                .child(self.record_bounds("admin-dialog-close")),
                            ),
                    )
                    .child(body),
            )
            .into_any_element()
    }
    pub(super) fn render_admin_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(d) = self.admin.dialog else {
            return div().into_any_element();
        };
        let p = self.palette;
        let query = self
            .admin
            .search
            .as_ref()
            .map(|s| s.read(cx).value().trim().to_lowercase())
            .unwrap_or_default();
        let mut body = div().flex_1().min_h_0().flex().flex_col().gap(px(12.));
        if let Some(search) = &self.admin.search {
            body = body.child(
                div()
                    .relative()
                    .child(Input::new(search).w_full())
                    .child(self.record_bounds("admin-search")),
            );
        }
        let title = match d {
            AdminDialog::Rooms => t("admin.actions.manageRooms"),
            AdminDialog::Permissions => t("admin.actions.permissions"),
            AdminDialog::Users => t("admin.users.registered"),
        };
        if d == AdminDialog::Rooms {
            body = body.child(
                div()
                    .text_size(px(12.))
                    .text_color(p.muted)
                    .child(t("admin.actions.roomsScope")),
            );
            let rooms = classify_rooms(&self.admin.rooms, &self.rooms, self.admin_room());
            let mut filters = div().flex().flex_wrap().gap(px(6.));
            for kind in ["", "spaces", "channels", "dm", "libraries", "other"] {
                let count = rooms
                    .iter()
                    .filter(|r| kind.is_empty() || r.kind == kind)
                    .count();
                filters = filters.child(
                    self.admin_button(
                        SharedString::from(format!("admin-filter-{kind}")),
                        format!(
                            "{} · {count}",
                            if kind.is_empty() {
                                t("admin.actions.allRooms")
                            } else {
                                kind_label(kind)
                            }
                        ),
                        UiAction::AdminRoomFilter(kind.into()),
                        cx,
                    )
                    .small()
                    .selected(self.admin.room_filter == kind)
                    .when(self.admin.room_filter == kind, |b| {
                        b.bg(p.accent_container).text_color(p.on_accent_container)
                    }),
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
            body = body.child(
                list(state, move |index, _, cx| {
                    entity.update(cx, |this, cx| {
                        match this.admin.room_rows.get(index).cloned() {
                            Some(RoomRow::Header(kind, count)) => div()
                                .relative()
                                .h(px(32.))
                                .pt(px(8.))
                                .text_size(px(12.))
                                .text_color(p.muted)
                                .child(format!("{} · {count}", kind_label(kind)))
                                .child(this.record_bounds(&format!("admin-room-group-{kind}")))
                                .into_any_element(),
                            Some(RoomRow::Room(i, r)) => this.admin_room_row(&r, i, cx),
                            None => div().into_any_element(),
                        }
                    })
                })
                .with_sizing_behavior(ListSizingBehavior::Auto)
                .flex_1()
                .min_h_0(),
            );
            if n == 0 {
                body = body.child(self.caption(if self.admin_loading(AdminRead::Rooms) {
                    t("gpui.ui.loading")
                } else {
                    t("admin.actions.noMatchingRooms")
                }));
            }
            if let Some(id) = self.admin.confirm_room.clone() {
                let name = self
                    .admin
                    .rooms
                    .iter()
                    .find(|r| r["id"] == id)
                    .and_then(|r| r["name"].as_str())
                    .unwrap_or(&id)
                    .to_owned();
                body = body.child(
                    div()
                        .relative()
                        .p(px(12.))
                        .rounded(px(12.))
                        .bg(p.error_container)
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(self.record_bounds("admin-room-confirmation"))
                        .child(div().text_size(px(12.)).child(t_args(
                            "admin.actions.confirmDeleteNamed",
                            &[("name", name)],
                        )))
                        .child(
                            div()
                                .flex()
                                .justify_end()
                                .gap_2()
                                .child(
                                    self.admin_button(
                                        "admin-room-cancel",
                                        t("auth.cancel"),
                                        UiAction::AdminRoomReview(None),
                                        cx,
                                    )
                                    .small()
                                    .disabled(self.admin.deleting),
                                )
                                .child(
                                    self.admin_button(
                                        "admin-room-confirm",
                                        t("admin.actions.confirmYes"),
                                        UiAction::AdminDeleteRoom(id),
                                        cx,
                                    )
                                    .small()
                                    .bg(p.error)
                                    .text_color(p.on_error)
                                    .disabled(self.admin.deleting),
                                ),
                        ),
                );
            }
        } else {
            let permissions = d == AdminDialog::Permissions;
            let mut indices: Vec<_> = self
                .admin
                .accounts
                .iter()
                .enumerate()
                .filter(|(_, a)| {
                    a["inactive"] != true
                        && a["id"]
                            .as_str()
                            .unwrap_or_default()
                            .to_lowercase()
                            .contains(&query)
                })
                .map(|(i, _)| i)
                .collect();
            if permissions {
                indices.sort_by_key(|i| self.admin.accounts[*i]["admin"] != true);
            }
            let n = indices.len();
            let entity = cx.entity();
            body = body.child(
                uniform_list("admin-accounts-list", n, move |range, _, cx| {
                    entity.update(cx, |this, cx| {
                        range
                            .map(|i| this.admin_account_row(indices[i], false, permissions, cx))
                            .collect::<Vec<_>>()
                    })
                })
                .flex_1()
                .min_h_0(),
            );
            if n == 0 {
                body = body.child(self.caption(if self.admin_loading(AdminRead::Accounts) {
                    t("gpui.ui.loading")
                } else {
                    t("admin.activeUsers.none")
                }));
            }
            if let Some(e) = self.admin.errors.get("accounts") {
                body = body.child(
                    div()
                        .text_size(px(12.))
                        .text_color(p.error)
                        .child(e.clone()),
                );
            }
        }
        body = body.child(
            div().flex().justify_end().child(
                self.admin_button("admin-dialog-done", t("chat.close"), UiAction::Close, cx)
                    .disabled(self.admin.deleting),
            ),
        );
        self.admin_shell(
            title.into(),
            if d == AdminDialog::Rooms { 760. } else { 500. },
            (f32::from(window.viewport_size().height) * 0.8).min(700.),
            body.into_any_element(),
            cx,
        )
    }
    fn admin_room_row(&self, r: &RoomView, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let icon = match r.kind {
            "spaces" => IconName::Users,
            "libraries" => IconName::Soundboard,
            "dm" => IconName::MessageCircle,
            "other" => IconName::Server,
            _ => {
                if r.voice {
                    IconName::Volume2
                } else {
                    IconName::Hash
                }
            }
        };
        let mut line = div()
            .size_full()
            .p(px(10.))
            .rounded(px(12.))
            .bg(p.high)
            .flex()
            .items_center()
            .gap(px(10.))
            .child(Icon::new(icon).size(px(18.)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_ellipsis()
                            .child(r.name.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(p.muted)
                            .text_ellipsis()
                            .child(format!(
                                "{}{}{}",
                                kind_label(r.kind),
                                if r.parents.is_empty() { "" } else { " · " },
                                r.parents
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(10.))
                            .text_color(p.outline)
                            .text_ellipsis()
                            .child(r.id.clone()),
                    ),
            );
        if r.manageable {
            line = line.child(
                self.admin_button(
                    SharedString::from(format!("admin-space-{index}")),
                    t("spaces.manage"),
                    UiAction::AdminManageSpace(r.id.clone()),
                    cx,
                )
                .small()
                .disabled(self.admin.deleting),
            );
        }
        if r.kind != "dm" {
            line = line.child(
                self.admin_button(
                    SharedString::from(format!("admin-delete-{index}")),
                    t("admin.actions.deleteRoom"),
                    UiAction::AdminRoomReview(Some(r.id.clone())),
                    cx,
                )
                .small()
                .bg(p.error.opacity(0.09))
                .text_color(p.error)
                .disabled(self.admin.deleting),
            );
        }
        div()
            .relative()
            .h(px(88.))
            .py(px(3.))
            .child(self.record_bounds(&format!("admin-server-room-{index}")))
            .child(line)
            .into_any_element()
    }
    pub(super) fn render_admin_form(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(o) = &self.overlay else {
            return div().into_any_element();
        };
        let p = self.palette;
        let create = matches!(o.kind, OverlayKind::Form(FormKind::CreateRoom));
        let busy = o.request.is_some();
        let mut fields = div()
            .id("admin-form-fields")
            .min_h_0()
            .max_h(px(
                (f32::from(window.viewport_size().height) - 180.).max(80.)
            ))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(14.));
        if let Some(reply) = o.data["reply"].as_str() {
            fields = fields.child(
                div()
                    .text_size(px(13.))
                    .child(crate::admin::plain_reply(reply)),
            );
            if o.data["partial_failures"]
                .as_array()
                .is_some_and(|a| !a.is_empty())
            {
                fields = fields.child(self.caption(t("gpui.ui.some_channels_could_not_be_joined")));
            }
        } else {
            for f in &o.fields {
                fields = fields.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(div().text_size(px(12.)).text_color(p.muted).child(f.label))
                        .child(
                            div()
                                .relative()
                                .child(
                                    Input::new(&f.input)
                                        .w_full()
                                        .large()
                                        .h(px(44.))
                                        .rounded(px(16.))
                                        .bg(p.high)
                                        .disabled(busy),
                                )
                                .child(self.record_bounds(&format!("admin-field-{}", f.key))),
                        ),
                );
            }
            if create {
                for (key, labels) in [
                    ("voice", [t("channels.typeText"), t("channels.typeVoice")]),
                    (
                        "public",
                        [t("channels.accessInvite"), t("channels.accessPublic")],
                    ),
                    (
                        "encrypted",
                        [t("gpui.adminUnencrypted"), t("gpui.adminEncrypted")],
                    ),
                ] {
                    let mut choice = div().flex().gap(px(8.));
                    let choices = if key == "public" {
                        [(true, labels[1]), (false, labels[0])]
                    } else {
                        [(false, labels[0]), (true, labels[1])]
                    };
                    for (v, label) in choices {
                        choice = choice.child(
                            self.admin_button(
                                SharedString::from(format!("admin-choice-{key}-{v}")),
                                label,
                                UiAction::AdminChoice(key, v),
                                cx,
                            )
                            .small()
                            .flex_1()
                            .min_w_0()
                            .h(px(38.))
                            .rounded(px(20.))
                            .text_size(px(13.))
                            .bg(if o.flags.get(key) == Some(&v) {
                                p.accent
                            } else {
                                p.high
                            })
                            .text_color(if o.flags.get(key) == Some(&v) {
                                p.on_accent
                            } else {
                                p.muted
                            })
                            .selected(o.flags.get(key) == Some(&v))
                            .disabled(busy),
                        );
                    }
                    fields = fields.child(choice);
                }
                if o.flags.get("encrypted") == Some(&true) {
                    fields = fields.child(
                        div()
                            .p(px(10.))
                            .rounded(px(12.))
                            .bg(p.high)
                            .text_size(px(11.))
                            .text_color(p.muted)
                            .child(t("gpui.adminEncryptionHint")),
                    );
                }
            }
            if matches!(o.kind, OverlayKind::Form(FormKind::AdminAccount(_))) {
                fields = fields.child(self.caption(t("gpui.adminConfirmAccount")));
            }
        }
        if let Some(e) = &o.error {
            fields = fields.child(
                div()
                    .text_size(px(12.))
                    .text_color(p.error)
                    .child(e.clone()),
            );
        }
        let done = o.data["reply"].is_string();
        let footer = div()
            .flex()
            .justify_end()
            .gap(px(8.))
            .child(
                self.admin_button(
                    "admin-form-cancel",
                    t(if done { "chat.close" } else { "auth.cancel" }),
                    UiAction::Close,
                    cx,
                )
                .disabled(busy),
            )
            .children((!done).then(|| {
                self.admin_button(
                    "admin-form-submit",
                    t(if busy {
                        "gpui.ui.loading"
                    } else if create {
                        "admin.actions.createRoom"
                    } else {
                        "admin.actions.confirmYes"
                    }),
                    UiAction::Submit,
                    cx,
                )
                .primary()
                .text_color(p.on_accent)
                .disabled(busy)
            }));
        self.admin_shell(
            o.title.clone(),
            if create { 440. } else { 480. },
            0.,
            div()
                .min_h_0()
                .flex()
                .flex_col()
                .gap_4()
                .child(fields)
                .child(footer)
                .into_any_element(),
            cx,
        )
    }
    pub(super) fn admin_set_filter(&mut self, kind: String) {
        if !self.admin.deleting {
            self.admin.room_filter = kind;
            self.admin.confirm_room = None;
        }
    }
    pub(super) fn admin_review_room(&mut self, room: Option<String>) {
        if !self.admin.deleting {
            self.admin.confirm_room = room;
        }
    }
    pub(super) fn admin_status(&self) -> Value {
        json!({"open":self.admin.open,"accounts":self.admin.accounts.len(),"pending":self.admin.accounts.iter().filter(|a|pending(a)).count(),
            "scope":self.admin.scope,"dialog":self.admin.dialog.map(|d|match d{AdminDialog::Rooms=>"rooms",AdminDialog::Users=>"users",AdminDialog::Permissions=>"permissions"}),"global_error":self.error,"form":self.overlay.as_ref().map(|o|json!({"flags":o.flags,"room":o.room,"error":o.error,"busy":o.request.is_some(),"done":o.data["reply"].is_string()})),
            "errors":self.admin.errors,"requests":self.admin.requests.keys().collect::<Vec<_>>(),"deleting":self.admin.deleting,"filter":self.admin.room_filter,"confirm":self.admin.confirm_room})
    }
    pub(super) fn admin_fixture_navigation(&self) -> bool {
        #[cfg(debug_assertions)]
        {
            self.admin.preview_navigation
        }
        #[cfg(not(debug_assertions))]
        {
            false
        }
    }
    #[cfg(debug_assertions)]
    pub(super) fn preview_admin_command(
        &mut self,
        value: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match value["action"].as_str().unwrap_or_default() {
            "hold" => {
                self.admin.preview_hold = true;
                self.admin_refresh();
            }
            "release" => {
                self.admin.preview_hold = false;
                let pending: Vec<_> = self
                    .admin
                    .requests
                    .iter()
                    .filter_map(|(id, r)| {
                        if let AdminRequest::Read(k) = r {
                            Some((*id, *k))
                        } else {
                            None
                        }
                    })
                    .collect();
                for (id, k) in pending {
                    let data = self.admin_fixture(k);
                    self.admin_result(id, Ok(data));
                }
            }
            "fail-accounts" => {
                let id = self.admin.requests.iter().find_map(|(id, r)| {
                    matches!(r, AdminRequest::Read(AdminRead::Accounts)).then_some(*id)
                });
                if let Some(id) = id {
                    self.admin_result(id, Err("Erreur locale de chargement des comptes".into()));
                }
            }
            "late-error" => self.receive(
                Event::Failed {
                    id: value["request"].as_u64(),
                    message: "Réponse périmée".into(),
                },
                window,
                cx,
            ),
            "scope" => self.act(
                UiAction::Space(Some("!preview-secondary:sion.test".into())),
                window,
                cx,
            ),
            "revoke" => {
                self.admin.preview_navigation = true;
                self.receive(Event::ServerNavigation(None), window, cx);
                self.admin.preview_navigation = false;
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{classify_rooms, pending};
    use serde_json::json;
    #[test]
    fn unknown_status_does_not_make_every_account_pending() {
        assert!(!pending(&json!({"suspended":null,"isolated":null})));
        assert!(pending(&json!({"suspended":true})));
        assert!(pending(&json!({"isolated":true})));
        assert!(!pending(&json!({"inactive":true,"suspended":true})));
    }
    #[test]
    fn metadata_classifies_rooms_without_guessing_dms_or_exposing_the_admin_room() {
        let rooms = classify_rooms(
            &[
                json!({"id":"!space","room_type":"m.space"}),
                json!({"id":"!board","room_type":"com.sion.board"}),
                json!({"id":"!unknown"}),
                json!({"id":"!named","name":"Deux personnes"}),
                json!({"id":"!admin"}),
            ],
            &[],
            Some("!admin"),
        );
        assert_eq!(rooms.len(), 4);
        for (id, kind) in [
            ("!space", "spaces"),
            ("!board", "libraries"),
            ("!unknown", "other"),
            ("!named", "channels"),
        ] {
            assert_eq!(rooms.iter().find(|r| r.id == id).unwrap().kind, kind);
        }
    }
}
