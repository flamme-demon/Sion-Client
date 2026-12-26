//! Approval of an account (Administration › Registrations › Approve).
//!
//! The form shows the account, the invitation that has just been used, then the
//! spaces to admit it to: one or several are ticked. Under each ticked space,
//! its rooms open to the members fold into one line ("3 rooms out of 25") and
//! unfold into a list of boxes, with a search when there are many. The common
//! rooms of the space are ticked by default.
//!
//! The backend reads the offered rooms again at the time of the approval
//! (`Backend::admin_account_action`): a ticked room that is no longer offered
//! is ignored.
use super::*;
use std::collections::BTreeSet;

/// Beyond this, the list of the rooms of a space is filtered by a search.
const SEARCH_FROM: usize = 8;
/// Space name cut in the "Admit to …" button.
const BUTTON_NAME: usize = 24;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct AdmissionRoom {
    pub id: String,
    pub name: String,
    pub default: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct AdmissionSpace {
    pub id: String,
    pub name: String,
    /// Reason why one cannot admit there (insufficient rights).
    pub error: Option<String>,
    pub rooms: Vec<AdmissionRoom>,
}

#[derive(Default)]
pub(in crate::ui) struct AdmissionState {
    /// Approval form open.
    active: bool,
    /// Lecture en cours (`Query::AdminAdmission`).
    pub(super) request: Option<u64>,
    loaded: bool,
    error: Option<String>,
    spaces: Vec<AdmissionSpace>,
    /// Ticked spaces.
    checked: BTreeSet<String>,
    /// Ticked rooms, all spaces together (a room shared by two spaces is only
    /// ticked once).
    rooms: BTreeSet<String>,
    /// Space whose room list is unfolded.
    open: Option<String>,
    search: Option<Entity<InputState>>,
    search_subscription: Option<Subscription>,
    /// Invitation that has just been used: its space and the time (unix s) when
    /// Sion saw it used.
    suggested: Option<(String, i64)>,
}

/// Answer of `Query::AdminAdmission`, reduced to the `visible` spaces.
fn parse_spaces(value: &Value, visible: impl Fn(&str) -> bool) -> Vec<AdmissionSpace> {
    let text = |v: &Value, key: &str| v[key].as_str().unwrap_or_default().to_owned();
    let mut spaces: Vec<AdmissionSpace> = value["spaces"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|space| space["id"].as_str().is_some_and(&visible))
        .map(|space| {
            let mut rooms: Vec<AdmissionRoom> = space["rooms"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|room| room["id"].is_string())
                .map(|room| AdmissionRoom {
                    id: text(room, "id"),
                    name: Some(text(room, "name"))
                        .filter(|name| !name.trim().is_empty())
                        .unwrap_or_else(|| text(room, "id")),
                    default: room["default"] == true,
                })
                .collect();
            rooms.sort_by_key(|room| room.name.to_lowercase());
            AdmissionSpace {
                id: text(space, "id"),
                name: Some(text(space, "name"))
                    .filter(|name| !name.trim().is_empty())
                    .unwrap_or_else(|| text(space, "id")),
                error: space["error"].as_str().map(str::to_owned),
                rooms,
            }
        })
        .collect();
    spaces.sort_by_key(|space| space.name.to_lowercase());
    spaces
}

/// Spaces ticked at the opening: that of the invitation that has just been
/// used, otherwise the only possible space. Without a hint, nothing is ticked:
/// the admin chooses.
fn initial_checked(spaces: &[AdmissionSpace], suggested: Option<&str>) -> BTreeSet<String> {
    let usable: Vec<&AdmissionSpace> = spaces.iter().filter(|s| s.error.is_none()).collect();
    if let Some(space) = suggested.and_then(|id| usable.iter().find(|s| s.id == id)) {
        return BTreeSet::from([space.id.clone()]);
    }
    match usable.as_slice() {
        [only] => BTreeSet::from([only.id.clone()]),
        _ => BTreeSet::new(),
    }
}

/// Two letters for the tile of a space: initials of the first two words.
fn space_initials(name: &str) -> String {
    let mut words = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty());
    let first = words.next().and_then(|w| w.chars().next());
    let second = words.next().and_then(|w| w.chars().next());
    first
        .into_iter()
        .chain(second)
        .flat_map(char::to_uppercase)
        .collect()
}

/// « A », « A et B », « A, B et C ».
fn join_list(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [only] => only.clone(),
        [rest @ .., last] => format!("{}{}{last}", rest.join(", "), t("gpui.admission.and")),
    }
}

fn shorten(name: &str) -> String {
    if name.chars().count() > BUTTON_NAME {
        format!("{}…", name.chars().take(BUTTON_NAME - 2).collect::<String>())
    } else {
        name.to_owned()
    }
}

impl AdmissionState {
    fn space(&self, id: &str) -> Option<&AdmissionSpace> {
        self.spaces.iter().find(|space| space.id == id)
    }

    /// Ticked rooms of a space.
    fn chosen_rooms<'a>(&'a self, space: &'a AdmissionSpace) -> impl Iterator<Item = &'a AdmissionRoom> {
        space.rooms.iter().filter(|room| self.rooms.contains(&room.id))
    }

    /// Ticked spaces, in the displayed order.
    fn chosen_spaces(&self) -> Vec<&AdmissionSpace> {
        self.spaces
            .iter()
            .filter(|space| space.error.is_none() && self.checked.contains(&space.id))
            .collect()
    }

    /// Main space of the approval: that of the invitation when it is ticked,
    /// otherwise the first ticked one.
    fn primary(&self) -> Option<String> {
        let chosen = self.chosen_spaces();
        self.suggested
            .as_ref()
            .and_then(|(id, _)| chosen.iter().find(|space| &space.id == id))
            .or(chosen.first())
            .map(|space| space.id.clone())
    }

    /// The form chooses the spaces: without a joined space, the approval keeps
    /// its older path (joined public rooms).
    fn in_use(&self) -> bool {
        self.active && self.loaded && !self.spaces.is_empty()
    }
}

impl SionApp {
    /// The approval form opens: reads the spaces and their rooms, and remembers
    /// the invitation that has just been used.
    pub(super) fn admission_open(&mut self) {
        let suggested = self.invite_suggestion();
        self.admin.admission = AdmissionState {
            active: true,
            suggested,
            ..Default::default()
        };
        let id = self.next_request();
        self.admin.admission.request = Some(id);
        self.admin.requests.insert(id, AdminRequest::Admission);
        #[cfg(debug_assertions)]
        if self.preview_mode {
            let data = self.admission_fixture();
            self.admin_result(id, Ok(data));
            return;
        }
        self.backend.dispatch(Action::Query {
            id,
            kind: Query::AdminAdmission,
            room: String::new(),
            term: String::new(),
        });
    }

    /// The form closes: nothing left to follow.
    pub(super) fn admission_close(&mut self) {
        self.admin.admission = AdmissionState::default();
    }

    pub(super) fn admission_loaded(&mut self, result: Result<Value, String>) {
        let state = &mut self.admin.admission;
        state.request = None;
        if !state.active {
            return;
        }
        match result {
            Err(error) => state.error = Some(error),
            Ok(value) => {
                let rooms = &self.rooms;
                let spaces = parse_spaces(&value, |id| {
                    rooms.iter().any(|room| {
                        room.id == id
                            && room.is_space
                            && room.membership == "join"
                            && !crate::ui::salon_masque(room)
                    })
                });
                let suggested = state.suggested.as_ref().map(|(id, _)| id.as_str());
                state.checked = initial_checked(&spaces, suggested);
                state.rooms = spaces
                    .iter()
                    .flat_map(|space| space.rooms.iter())
                    .filter(|room| room.default)
                    .map(|room| room.id.clone())
                    .collect();
                // The invitation leads to no listed space: no misleading
                // mention.
                if !spaces.iter().any(|space| Some(space.id.as_str()) == suggested) {
                    state.suggested = None;
                }
                state.spaces = spaces;
                state.loaded = true;
            }
        }
        self.admission_sync();
    }

    /// Copies the main space into the form: it is the `room` of the approval
    /// that is sent.
    fn admission_sync(&mut self) {
        if !self.admin.admission.in_use() {
            return;
        }
        let primary = self.admin.admission.primary().unwrap_or_default();
        if let Some(o) = self.overlay.as_mut()
            && matches!(o.kind, OverlayKind::Form(FormKind::AdminAccount("approve"))) {
                o.room = primary;
                o.error = None;
            }
    }

    fn admission_editable(&self) -> bool {
        self.admin.admission.in_use()
            && self.overlay.as_ref().is_some_and(|o| {
                matches!(o.kind, OverlayKind::Form(FormKind::AdminAccount("approve")))
                    && o.request.is_none()
                    && o.data["reply"].is_null()
            })
    }

    /// Ticks or unticks a space.
    pub(in crate::ui) fn admission_toggle_space(&mut self, space: String, cx: &mut Context<Self>) {
        if !self.admission_editable() {
            return;
        }
        let state = &mut self.admin.admission;
        if state.space(&space).is_none_or(|s| s.error.is_some()) {
            return;
        }
        if !state.checked.remove(&space) {
            state.checked.insert(space);
        } else if state.open.as_deref() == Some(space.as_str()) {
            state.open = None;
            state.search = None;
            state.search_subscription = None;
        }
        self.admission_sync();
        cx.notify();
    }

    /// Unfolds (or folds) the room list of a space; a single one at a time.
    pub(in crate::ui) fn admission_unfold(
        &mut self,
        space: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.admission_editable() {
            return;
        }
        let state = &mut self.admin.admission;
        state.search = None;
        state.search_subscription = None;
        if state.open.as_deref() == Some(space.as_str()) {
            state.open = None;
            cx.notify();
            return;
        }
        let Some(count) = state.space(&space).map(|s| s.rooms.len()) else {
            return;
        };
        if count > SEARCH_FROM {
            let search = cx.new(|cx| {
                InputState::new(window, cx).placeholder(t_args(
                    "gpui.admission.search",
                    &[("count", count.to_string())],
                ))
            });
            self.admin.admission.search_subscription =
                Some(cx.subscribe(&search, |_, _, _: &InputEvent, cx| cx.notify()));
            self.admin.admission.search = Some(search);
        }
        self.admin.admission.open = Some(space);
        cx.notify();
    }

    /// Ticks or unticks a room.
    pub(in crate::ui) fn admission_toggle_room(&mut self, room: String, cx: &mut Context<Self>) {
        if !self.admission_editable() {
            return;
        }
        let rooms = &mut self.admin.admission.rooms;
        if !rooms.remove(&room) {
            rooms.insert(room);
        }
        cx.notify();
    }

    /// "Tick all" / "Untick all": the displayed rooms of the space (those that
    /// the search keeps).
    pub(in crate::ui) fn admission_mark(&mut self, space: String, on: bool, cx: &mut Context<Self>) {
        if !self.admission_editable() {
            return;
        }
        let visible: Vec<String> = self
            .admission_visible_rooms(&space, cx)
            .into_iter()
            .map(|room| room.id)
            .collect();
        let rooms = &mut self.admin.admission.rooms;
        for id in visible {
            if on {
                rooms.insert(id);
            } else {
                rooms.remove(&id);
            }
        }
        cx.notify();
    }

    fn admission_query(&self, cx: &Context<Self>) -> String {
        self.admin
            .admission
            .search
            .as_ref()
            .map(|s| fold_search(s.read(cx).value().trim()))
            .unwrap_or_default()
    }

    fn admission_visible_rooms(&self, space: &str, cx: &Context<Self>) -> Vec<AdmissionRoom> {
        let state = &self.admin.admission;
        let Some(space) = state.space(space) else {
            return Vec::new();
        };
        let query = if state.open.as_deref() == Some(space.id.as_str()) {
            self.admission_query(cx)
        } else {
            String::new()
        };
        space
            .rooms
            .iter()
            .filter(|room| query.is_empty() || fold_search(&room.name).contains(&query))
            .cloned()
            .collect()
    }

    /// Fields added to the approval that is sent. `Err`: nothing is ticked.
    pub(in crate::ui) fn admission_fields(&self) -> Option<Result<Value, &'static str>> {
        let state = &self.admin.admission;
        // Enter before the reading is over: nothing leaves for a space that the
        // admin has not seen.
        if state.active && !state.loaded {
            return Some(Err(t(if state.request.is_some() {
                "common.loading"
            } else {
                "gpui.admission.submitNone"
            })));
        }
        if !state.in_use() {
            return None;
        }
        let spaces = state.chosen_spaces();
        if spaces.is_empty() {
            return Some(Err(t("gpui.admission.pickSpace")));
        }
        let rooms: Vec<&str> = spaces
            .iter()
            .flat_map(|space| state.chosen_rooms(space))
            .map(|room| room.id.as_str())
            .collect();
        Some(Ok(json!({
            "spaces": spaces.iter().map(|space| space.id.as_str()).collect::<Vec<_>>(),
            "rooms": rooms,
        })))
    }

    /// Space of the invitation consumed by the successful approval: that of the
    /// offered invitation, when it was ticked. Without a list of spaces, the
    /// space of the form.
    pub(in crate::ui) fn admission_consumed_invite(&self, room: &str) -> Option<String> {
        let state = &self.admin.admission;
        if !state.in_use() {
            return (!room.is_empty()).then(|| room.to_owned());
        }
        state
            .suggested
            .as_ref()
            .map(|(id, _)| id.clone())
            .filter(|id| state.chosen_spaces().iter().any(|space| &space.id == id))
    }

    /// Label and availability of the approval button, when the form chooses the
    /// spaces.
    pub(super) fn admission_submit(&self) -> Option<(String, bool)> {
        let state = &self.admin.admission;
        if !state.active {
            return None;
        }
        if !state.loaded {
            // Reading in progress, or failed (its error is shown): nothing to
            // approve until the spaces are known.
            return Some((
                t(if state.request.is_some() { "common.loading" } else { "gpui.admission.submitNone" })
                    .to_owned(),
                false,
            ));
        }
        if state.spaces.is_empty() {
            return None;
        }
        let spaces = state.chosen_spaces();
        Some(match spaces.as_slice() {
            [] => (t("gpui.admission.submitNone").to_owned(), false),
            [only] => (
                t_args("gpui.admission.submitOne", &[("space", shorten(&only.name))]),
                true,
            ),
            many => (
                t_args("gpui.admission.submitMany", &[("count", many.len().to_string())]),
                true,
            ),
        })
    }

    /// Body of the approval form: account, invitation, spaces, consequences.
    pub(super) fn render_admission(
        &self,
        user: &str,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let state = &self.admin.admission;
        let mut body = div().flex().flex_col().gap(px(16.));

        // The account.
        body = body.child(
            div()
                .relative()
                .flex()
                .items_center()
                .gap(px(12.))
                .p(px(12.))
                .rounded(px(14.))
                .bg(p.high)
                .child(self.admin_avatar(user, false).size(px(40.)).text_size(px(15.)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            div()
                                .text_size(px(14.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_ellipsis()
                                .child(local_name(user).to_owned()),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(p.muted)
                                .text_ellipsis()
                                .child(user.to_owned()),
                        ),
                )
                .child(self.record_bounds("admin-approve-account")),
        );

        // The invitation that has just been used.
        if let Some((space, used)) = &state.suggested {
            let name = state.space(space).map(|s| s.name.clone()).unwrap_or_default();
            let time = chrono::DateTime::from_timestamp(*used, 0)
                .map(|moment| moment.with_timezone(&chrono::Local).format("%H:%M").to_string())
                .unwrap_or_default();
            body = body.child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(8.))
                    .text_size(px(12.))
                    .line_height(relative(1.45))
                    .text_color(p.muted)
                    .child(
                        div()
                            .flex_shrink_0()
                            .pt(px(2.))
                            .child(Icon::new(IconName::Link).size(px(14.)).text_color(p.accent)),
                    )
                    .child(t_args(
                        "gpui.admission.origin",
                        &[("space", name), ("time", time)],
                    )),
            );
        }

        // The spaces.
        let mut section = div()
            .relative()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(self.record_bounds("admin-approve-spaces"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.muted)
                            .child(t("gpui.admission.spaces")),
                    )
                    .when(state.spaces.len() > 1, |d| {
                        d.child(
                            div()
                                .text_size(px(11.))
                                .text_color(p.outline)
                                .child(t("gpui.admission.several")),
                        )
                    }),
            );
        if let Some(error) = &state.error {
            section = section.child(div().text_size(px(12.)).text_color(p.error).child(error.clone()));
        } else if !state.loaded {
            section = section.child(self.caption(t("common.loading")));
        } else if state.spaces.is_empty() {
            section = section.child(self.caption(t("gpui.admission.noSpace")));
        }
        for (index, space) in state.spaces.iter().enumerate() {
            section = section.child(self.admission_space_card(index, space, busy, cx));
        }
        body = body.child(section);

        // What is going to happen.
        if state.in_use() {
            body = body.child(self.admission_summary(user));
        }
        body.into_any_element()
    }

    fn admission_space_card(
        &self,
        index: usize,
        space: &AdmissionSpace,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let state = &self.admin.admission;
        let usable = space.error.is_none();
        let on = usable && state.checked.contains(&space.id);
        let suggested = state.suggested.as_ref().is_some_and(|(id, _)| id == &space.id);
        let action = if usable && !busy {
            UiAction::AdminApproveSpace(space.id.clone())
        } else {
            UiAction::Noop
        };
        let mut names = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(
                div()
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.text)
                    .text_ellipsis()
                    .child(space.name.clone()),
            );
        if let Some(error) = &space.error {
            names = names.child(
                div()
                    .text_size(px(11.))
                    .text_color(p.outline)
                    .text_ellipsis()
                    .child(error.clone()),
            );
        } else if suggested {
            names = names.child(
                div()
                    .relative()
                    .text_size(px(11.))
                    .line_height(relative(1.4))
                    .text_color(p.accent)
                    .child(t("spaces.approvalSuggested"))
                    .child(self.record_bounds("admin-approve-suggested")),
            );
        }
        let row = self
            .bare_control(SharedString::from(format!("admin-approve-space-{index}")), action, cx)
            .relative()
            .w_full()
            .justify_start()
            .gap(px(10.))
            .px(px(10.))
            .py(px(8.))
            .min_h(px(52.))
            .rounded(px(12.))
            .when(usable && !busy, |d| d.cursor_pointer().hover(move |s| s.bg(p.high)))
            .child(
                div()
                    .flex_shrink_0()
                    .size(px(32.))
                    .rounded(px(9.))
                    .bg(if on { p.accent_container } else { p.highest })
                    .text_color(if on { p.on_accent_container } else { p.muted })
                    .text_size(px(12.))
                    .font_weight(FontWeight::BOLD)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(space_initials(&space.name)),
            )
            .child(names)
            .child(self.admission_checkbox(on, 18.))
            .child(self.record_bounds(&format!("admin-approve-space-{index}")));
        let mut card = div()
            .flex()
            .flex_col()
            .rounded(px(12.))
            .border_1()
            .border_color(if on { p.accent } else { p.highest })
            .when(on, |d| d.bg(p.card.blend(p.accent.opacity(0.06))))
            .when(!usable, |d| d.opacity(0.6))
            .child(row);
        if on {
            card = card.child(self.admission_rooms_block(index, space, busy, cx));
        }
        card.into_any_element()
    }

    fn admission_checkbox(&self, on: bool, size: f32) -> Div {
        let p = self.palette;
        div()
            .flex_shrink_0()
            .size(px(size))
            .rounded(px(size / 3.6))
            .border_2()
            .border_color(if on { p.accent } else { p.outline })
            .when(on, |d| d.bg(p.accent))
            .flex()
            .items_center()
            .justify_center()
            .when(on, |d| {
                d.child(
                    Icon::new(IconName::Check)
                        .size(px(size * 0.65))
                        .text_color(p.on_accent),
                )
            })
    }

    /// Under a ticked space: the summary of its rooms, and their unfolded list.
    fn admission_rooms_block(
        &self,
        index: usize,
        space: &AdmissionSpace,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = self.palette;
        let state = &self.admin.admission;
        let total = space.rooms.len();
        let chosen = state.chosen_rooms(space).count();
        let open = state.open.as_deref() == Some(space.id.as_str());
        let legend = if total == 0 {
            t("gpui.admission.noRooms").to_owned()
        } else if chosen == 0 {
            t("gpui.admission.spaceOnly").to_owned()
        } else {
            t_args(
                if chosen == 1 { "gpui.admission.roomOf" } else { "gpui.admission.roomsOf" },
                &[("count", chosen.to_string()), ("total", total.to_string())],
            )
        };
        let link = |id: String, label: String, action: UiAction, cx: &mut Context<Self>| {
            self.bare_control(SharedString::from(id.clone()), if busy { UiAction::Noop } else { action }, cx)
                .relative()
                .px(px(2.))
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.accent)
                .when(!busy, |d| d.cursor_pointer())
                .child(label)
                .child(self.record_bounds(&id))
        };
        let mut block = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .pl(px(52.))
            .pr(px(10.))
            .pb(px(10.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(10.))
                    .child(
                        div()
                            .min_w_0()
                            .text_size(px(12.))
                            .text_color(p.muted)
                            .text_ellipsis()
                            .child(legend),
                    )
                    .when(total > 0, |d| {
                        d.child(link(
                            format!("admin-approve-rooms-{index}"),
                            t(if open { "gpui.admission.fold" } else { "gpui.admission.unfold" })
                                .to_owned(),
                            UiAction::AdmissionUnfold(space.id.clone()),
                            cx,
                        ))
                    }),
            );
        if !open {
            return block;
        }
        let visible = self.admission_visible_rooms(&space.id, cx);
        let filtering = !self.admission_query(cx).is_empty();
        let mut panel = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .p(px(8.))
            .rounded(px(10.))
            .bg(p.lowest);
        if let Some(search) = &state.search {
            panel = panel.child(self.kit_search(search, &format!("admin-approve-search-{index}"), busy));
        }
        panel = panel.child(
            div()
                .flex()
                .items_center()
                .gap(px(14.))
                .child(link(
                    format!("admin-approve-all-{index}"),
                    t(if filtering { "gpui.admission.checkResults" } else { "gpui.admission.checkAll" })
                        .to_owned(),
                    UiAction::AdmissionAll(space.id.clone(), true),
                    cx,
                ))
                .child(link(
                    format!("admin-approve-none-{index}"),
                    t(if filtering { "gpui.admission.uncheckResults" } else { "gpui.admission.uncheckAll" })
                        .to_owned(),
                    UiAction::AdmissionAll(space.id.clone(), false),
                    cx,
                )),
        );
        let mut list = div()
            .id(SharedString::from(format!("admin-approve-room-list-{index}")))
            .max_h(px(180.))
            .overflow_y_scroll()
            .flex()
            .flex_wrap();
        for (position, room) in visible.iter().enumerate() {
            let on = state.rooms.contains(&room.id);
            let id = format!("admin-approve-room-{index}-{position}");
            list = list.child(
                div().w_1_2().min_w_0().child(
                    self.bare_control(
                        SharedString::from(id.clone()),
                        if busy { UiAction::Noop } else { UiAction::AdmissionRoom(room.id.clone()) },
                        cx,
                    )
                    .relative()
                    .w_full()
                    .h(px(34.))
                    .justify_start()
                    .gap(px(8.))
                    .px(px(6.))
                    .rounded(px(8.))
                    .text_size(px(13.))
                    .text_color(if on { p.text } else { p.muted })
                    .when(!busy, |d| d.cursor_pointer().hover(move |s| s.bg(p.high)))
                    .child(self.admission_checkbox(on, 15.))
                    .child(div().min_w_0().text_ellipsis().child(room.name.clone()))
                    .child(self.record_bounds(&id)),
                ),
            );
        }
        panel = panel.child(list);
        if visible.is_empty() {
            panel = panel.child(self.caption(t("gpui.admission.noMatch")));
        }
        block = block.child(panel);
        block
    }

    /// What the approval will do, read again at each tick.
    fn admission_summary(&self, user: &str) -> Div {
        let p = self.palette;
        let state = &self.admin.admission;
        let line = |mark: &'static str, color: Hsla, text: String| {
            div()
                .flex()
                .gap(px(8.))
                .child(div().flex_shrink_0().text_color(color).child(mark))
                .child(div().min_w_0().child(text))
        };
        let mut summary = div()
            .relative()
            .flex()
            .flex_col()
            .gap(px(6.))
            .p(px(12.))
            .rounded(px(12.))
            .bg(p.lowest)
            .text_size(px(12.))
            .line_height(relative(1.45))
            .text_color(p.muted)
            .child(self.record_bounds("admin-approve-summary"));
        let spaces = state.chosen_spaces();
        if spaces.is_empty() {
            return summary.child(line("!", p.yellow, t("gpui.admission.pickSpace").to_owned()));
        }
        let places: Vec<String> = spaces
            .iter()
            .map(|space| {
                let count = state.chosen_rooms(space).count();
                let key = match count {
                    0 => "gpui.admission.placeAlone",
                    1 => "gpui.admission.placeRoom",
                    _ => "gpui.admission.placeRooms",
                };
                t_args(key, &[("space", space.name.clone()), ("count", count.to_string())])
            })
            .collect();
        let server = own_server(user).unwrap_or_default();
        summary = summary
            .child(line("✓", p.green, t_args("gpui.admission.validated", &[("server", server)])))
            .child(line(
                "✓",
                p.green,
                t_args(
                    "gpui.admission.joins",
                    &[("name", local_name(user).to_owned()), ("places", join_list(&places))],
                ),
            ))
            .child(line("✓", p.green, t("gpui.admission.opens").to_owned()));
        summary
    }

    #[cfg(debug_assertions)]
    fn admission_fixture(&self) -> Value {
        if let Some(value) = std::fs::read(self.backend.directory.join("preview-admin-admission.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        {
            return value;
        }
        let spaces: Vec<Value> = self
            .rooms
            .iter()
            .filter(|room| room.is_space && room.membership == "join")
            .map(|space| {
                let rooms: Vec<Value> = space
                    .space_children
                    .iter()
                    .filter_map(|id| self.rooms.iter().find(|room| &room.id == id))
                    .filter(|room| !room.is_space && !room.is_dm && room.membership == "join")
                    .map(|room| {
                        json!({
                            "id": room.id,
                            "name": room.name,
                            "default": space.common_room_ids.contains(&room.id)
                                || space.board_room_id.as_ref() == Some(&room.id),
                        })
                    })
                    .collect();
                json!({ "id": space.id, "name": space.name, "rooms": rooms, "error": null })
            })
            .collect();
        json!({ "spaces": spaces })
    }

    #[cfg(debug_assertions)]
    pub(super) fn admission_status(&self) -> Value {
        let state = &self.admin.admission;
        json!({
            "active": state.active,
            "loaded": state.loaded,
            "error": state.error,
            "spaces": state.spaces.iter().map(|space| json!({
                "id": space.id,
                "rooms": space.rooms.len(),
                "error": space.error,
            })).collect::<Vec<_>>(),
            "checked": state.checked,
            "rooms": state.rooms,
            "open": state.open,
            "suggested": state.suggested.as_ref().map(|(id, _)| id),
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::ui::fold_search;
    use super::{initial_checked, parse_spaces, shorten, space_initials, BUTTON_NAME};
    use serde_json::{json, Value};
    use std::collections::BTreeSet;

    fn space(id: &str, name: &str, rooms: &[(&str, &str, bool)]) -> Value {
        let rooms: Vec<Value> = rooms
            .iter()
            .map(|(id, name, default)| json!({ "id": id, "name": name, "default": default }))
            .collect();
        json!({ "id": id, "name": name, "error": null, "rooms": rooms })
    }

    #[test]
    fn spaces_are_sorted_hidden_ones_dropped_and_unnamed_rooms_keep_their_id() {
        let value = json!({ "spaces": [
            space("!z:s", "Zèbres", &[("!b:s", "Bavardage", true), ("!a:s", "", false)]),
            space("!cache:s", "Caché", &[]),
            space("!a:s", "Atelier", &[]),
        ]});
        let spaces = parse_spaces(&value, |id| id != "!cache:s");
        assert_eq!(spaces.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Atelier", "Zèbres"]);
        assert_eq!(
            spaces[1].rooms.iter().map(|r| (r.name.as_str(), r.default)).collect::<Vec<_>>(),
            [("!a:s", false), ("Bavardage", true)]
        );
    }

    #[test]
    fn the_invited_space_is_checked_else_the_only_usable_one_else_none() {
        let mut spaces = parse_spaces(
            &json!({ "spaces": [space("!a:s", "A", &[]), space("!b:s", "B", &[])] }),
            |_| true,
        );
        assert_eq!(initial_checked(&spaces, Some("!b:s")), BTreeSet::from(["!b:s".to_owned()]));
        assert!(initial_checked(&spaces, None).is_empty());
        assert!(initial_checked(&spaces, Some("!ailleurs:s")).is_empty());
        spaces[0].error = Some("Tu dois gérer cet espace".into());
        assert_eq!(initial_checked(&spaces, None), BTreeSet::from(["!b:s".to_owned()]));
        assert!(initial_checked(&spaces, Some("!a:s")).len() == 1);
    }

    #[test]
    fn search_ignores_case_and_accents() {
        assert_eq!(fold_search("Général Œuvres"), "general oeuvres");
        assert!(fold_search("Mises à jour").contains(&fold_search("A JOUR")));
    }

    #[test]
    fn space_tiles_take_two_initials() {
        assert_eq!(space_initials("Le Noobistant"), "LN");
        assert_eq!(space_initials("Manjaro Linux Community Space"), "ML");
        assert_eq!(space_initials("écho"), "É");
        assert_eq!(space_initials(""), "");
    }

    #[test]
    fn long_space_names_are_cut_in_the_button() {
        assert_eq!(shorten("Le Noobistant"), "Le Noobistant");
        assert_eq!(shorten("Le repli de la Confrérie du houblon").chars().count(), BUTTON_NAME - 1);
    }
}
