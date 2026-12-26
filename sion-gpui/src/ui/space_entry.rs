//! Entry into a space: its common rooms are joined at once.
//!
//! Inviting someone to a space opens the rooms reserved to its members to them.
//! Whatever the door (accepted invitation, "Add a space", link or directory,
//! accepted request to join), Sion reads the hierarchy then joins the common
//! rooms: public ones, or restricted to this space (soundboard/memeboard
//! library included). The private rooms and the sub-spaces are not among them.
//!
//! "Choose rooms" then only opens when something is left to do: a room on
//! request ("Ask to join" button) or a failed joining (to retry). Otherwise, a
//! notice says how many rooms were joined.
//!
//! The entry only happens when the space is joined: a common room left later is
//! never joined again silently.
//!
//! In preview mode, the hierarchy comes from `space_browse_fixture` and the
//! joinings are recorded in `preview-space-entry.json` for the harness.

use super::desktop::{choose_rooms, ChooseRoom, JoinRequest, RoomAccess};
use super::*;

/// An entry in progress: hierarchy requested, then grouped joinings.
pub(super) struct SpaceEntry {
    space: String,
    hierarchy_request: Option<u64>,
    join_request: Option<u64>,
    hierarchy: Option<Value>,
    /// Rooms on request still to ask for, listed with the hierarchy.
    on_request: usize,
}

/// What the entry will do, from the hierarchy and the rooms already joined.
#[derive(Debug, PartialEq)]
pub(super) struct EntryPlan {
    /// Common rooms to join at once, with their `via` servers.
    pub to_join: Vec<JoinRequest>,
    /// Rooms on request, neither joined nor already asked for.
    pub on_request: Vec<String>,
}

pub(super) fn entry_plan(
    hierarchy: Option<&Value>,
    space: &str,
    joined: &HashSet<String>,
    knocked: &[String],
) -> EntryPlan {
    let rooms: Vec<ChooseRoom> = choose_rooms(hierarchy, space, joined, "")
        .into_iter()
        .filter(|room| !room.space && !room.joined)
        .collect();
    EntryPlan {
        to_join: rooms
            .iter()
            .filter(|room| room.common)
            .map(|room| JoinRequest {
                room: room.id.clone(),
                name: room.name.clone(),
                via: room.via.clone(),
            })
            .collect(),
        on_request: rooms
            .iter()
            .filter(|room| room.access == RoomAccess::OnRequest && !knocked.contains(&room.id))
            .map(|room| room.id.clone())
            .collect(),
    }
}

/// Failures returned by `Mutation::JoinSelection`: room, name, message.
fn join_failures(data: &Value) -> Vec<(String, String, String)> {
    data.get("failures")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|echec| {
            let room = echec.get("room").and_then(Value::as_str)?;
            let name = echec.get("name").and_then(Value::as_str).unwrap_or(room);
            let message = echec.get("error").and_then(Value::as_str).unwrap_or_default();
            Some((room.to_owned(), name.to_owned(), message.to_owned()))
        })
        .collect()
}

impl SionApp {
    /// Rooms already joined, not only on invitation.
    fn joined_room_ids(&self) -> HashSet<String> {
        self.rooms
            .iter()
            .filter(|room| room.membership == "join")
            .map(|room| room.id.clone())
            .collect()
    }

    /// `space` has just been joined: its common rooms follow.
    pub(super) fn start_space_entry(&mut self, space: String, cx: &mut Context<Self>) {
        if space.is_empty() || self.space_entries.iter().any(|entry| entry.space == space) {
            return;
        }
        // Outside the preview, the window is not used here.
        #[cfg(not(debug_assertions))]
        let _ = cx;
        #[cfg(debug_assertions)]
        if self.preview_mode {
            let hierarchy = super::desktop::space_browse_fixture(&space);
            let plan = entry_plan(
                Some(&hierarchy),
                &space,
                &self.joined_room_ids(),
                &self.preferences.knocked,
            );
            let joined: Vec<String> = plan.to_join.iter().map(|r| r.room.clone()).collect();
            let _ = std::fs::write(
                self.backend.directory.join("preview-space-entry.json"),
                json!({ "space": space, "joined": joined, "on_request": plan.on_request }).to_string(),
            );
            let entry = SpaceEntry {
                space,
                hierarchy_request: None,
                join_request: None,
                hierarchy: Some(hierarchy),
                on_request: plan.on_request.len(),
            };
            self.finish_space_entry(entry, joined, Vec::new(), cx);
            return;
        }
        let id = self.next_request();
        self.space_entries.push(SpaceEntry {
            space: space.clone(),
            hierarchy_request: Some(id),
            join_request: None,
            hierarchy: None,
            on_request: 0,
        });
        self.backend.dispatch(Action::Query {
            id,
            kind: Query::SpaceHierarchy,
            room: space,
            term: String::new(),
        });
    }

    /// Answers of the entry, and joinings of a space that trigger it. A watched
    /// joining is only observed: its window handles it too.
    pub(super) fn space_entry_event(&mut self, event: &Event, cx: &mut Context<Self>) -> bool {
        let Some((id, data, error)) = event.reply() else {
            return false;
        };
        if let Some(space) = self.space_entry_after.remove(&id) {
            if data.is_some() {
                self.start_space_entry(space, cx);
            }
            return false;
        }
        if let Some(room) = self.space_knock_requests.remove(&id) {
            match error {
                None => self.remember_knock(&room),
                Some(message) => self.space_join_error = Some(message.to_owned()),
            }
            cx.notify();
            return true;
        }
        let Some(index) = self.space_entries.iter().position(|entry| {
            entry.hierarchy_request == Some(id) || entry.join_request == Some(id)
        }) else {
            return false;
        };
        if self.space_entries[index].hierarchy_request == Some(id) {
            let Some(hierarchy) = data.cloned() else {
                // Unreadable hierarchy: nothing to join at once, the list stays
                // reachable through "Browse the rooms".
                log::warn!(
                    "[Sion][espaces] entrée dans {} : hiérarchie illisible ({})",
                    self.space_entries[index].space,
                    error.unwrap_or_default()
                );
                self.space_entries.remove(index);
                return true;
            };
            let plan = entry_plan(
                Some(&hierarchy),
                &self.space_entries[index].space,
                &self.joined_room_ids(),
                &self.preferences.knocked,
            );
            let entry = &mut self.space_entries[index];
            entry.hierarchy_request = None;
            entry.on_request = plan.on_request.len();
            entry.hierarchy = Some(hierarchy);
            if plan.to_join.is_empty() {
                let entry = self.space_entries.remove(index);
                self.finish_space_entry(entry, Vec::new(), Vec::new(), cx);
                return true;
            }
            let space = entry.space.clone();
            let request = self.next_request();
            self.space_entries[index].join_request = Some(request);
            let rooms: Vec<Value> = plan
                .to_join
                .iter()
                .map(|r| json!({ "room": r.room, "name": r.name, "via": r.via }))
                .collect();
            self.backend.dispatch(Action::Mutate {
                id: request,
                kind: Mutation::JoinSelection,
                room: space,
                target: String::new(),
                fields: json!({ "rooms": rooms }),
            });
            return true;
        }
        let entry = self.space_entries.remove(index);
        match (data, error) {
            (Some(data), _) => {
                let joined = data
                    .get("joined")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect();
                let failures = join_failures(data);
                self.finish_space_entry(entry, joined, failures, cx);
            }
            (None, error) => {
                let failure = (String::new(), String::new(), error.unwrap_or_default().to_owned());
                self.finish_space_entry(entry, Vec::new(), vec![failure], cx);
            }
        }
        true
    }

    /// Notice of the joined rooms; the list only opens when a request is left
    /// to make or a joining to retry.
    fn finish_space_entry(
        &mut self,
        entry: SpaceEntry,
        joined: Vec<String>,
        failures: Vec<(String, String, String)>,
        cx: &mut Context<Self>,
    ) {
        if !joined.is_empty() {
            let name = entry
                .hierarchy
                .as_ref()
                .and_then(|h| h.get("rooms"))
                .and_then(Value::as_array)
                .and_then(|rooms| {
                    rooms
                        .iter()
                        .find(|room| room.get("room_id").and_then(Value::as_str) == Some(&entry.space))
                })
                .and_then(|room| room.get("name"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            self.notice = Some((
                t_args(
                    "gpui.spaces.autoJoined",
                    &[("count", joined.len().to_string()), ("name", name)],
                ),
                Instant::now(),
            ));
        }
        if entry.on_request > 0 || !failures.is_empty() {
            self.open_space_browse(entry.space.clone());
            if let Some(hierarchy) = entry.hierarchy {
                self.space_rooms = Some((entry.space, hierarchy));
            }
            self.space_joined_rooms.extend(joined);
            if !failures.is_empty() {
                self.space_selection = failures
                    .iter()
                    .filter(|(room, _, _)| !room.is_empty())
                    .map(|(room, _, _)| room.clone())
                    .collect();
                self.space_join_error = Some(
                    failures
                        .iter()
                        .map(|(_, name, message)| {
                            if name.is_empty() {
                                message.clone()
                            } else {
                                format!("{name} : {message}")
                            }
                        })
                        .collect::<Vec<_>>()
                        .join("\n"),
                );
            }
        }
        cx.notify();
    }

    /// "Ask to join" in "Choose rooms": same request as the directory, with the
    /// `via` servers of the link of the space.
    pub(super) fn browse_knock(&mut self, room: String, via: Vec<String>, cx: &mut Context<Self>) {
        if self.space_knock_requests.values().any(|r| *r == room) {
            return;
        }
        self.space_join_error = None;
        #[cfg(debug_assertions)]
        if self.preview_mode {
            let _ = std::fs::write(
                self.backend.directory.join("preview-choose-knock.json"),
                json!({ "room": room, "via": via }).to_string(),
            );
            self.remember_knock(&room);
            cx.notify();
            return;
        }
        let id = self.next_request();
        self.space_knock_requests.insert(id, room.clone());
        self.backend.dispatch(Action::Mutate {
            id,
            kind: Mutation::Knock,
            room: String::new(),
            target: super::spaces::space_link(&room, &via),
            fields: json!({ "reason": "" }),
        });
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    // No `super::*`: `gpui::*` brings `gpui::test`, which would hide the
    // `#[test]` attribute.
    use super::super::desktop::{choose_rooms, selected_join_requests, RoomAccess};
    use super::entry_plan;
    use serde_json::{json, Value};
    use std::collections::HashSet;

    fn salon(id: &str, rule: Option<&str>, allowed: &[&str]) -> Value {
        let mut room = json!({ "room_id": id, "name": id, "children_state": [] });
        if let Some(rule) = rule {
            room["join_rule"] = json!(rule);
        }
        room["allowed_room_ids"] = json!(allowed);
        room
    }

    fn hierarchie(enfants: Vec<Value>) -> Value {
        let liens: Vec<Value> = enfants
            .iter()
            .map(|e| {
                json!({
                    "type": "m.space.child",
                    "state_key": e["room_id"],
                    "content": { "via": ["hs"] },
                })
            })
            .collect();
        let mut rooms = vec![json!({
            "room_id": "!espace:hs",
            "name": "Espace",
            "room_type": "m.space",
            "children_state": liens,
        })];
        rooms.extend(enfants);
        json!({ "rooms": rooms })
    }

    #[test]
    fn seuls_les_salons_communs_sont_rejoints_d_office() {
        let mut sous_espace = salon("!sous:hs", Some("restricted"), &["!espace:hs"]);
        sous_espace["room_type"] = json!("m.space");
        let h = hierarchie(vec![
            salon("!public:hs", Some("public"), &[]),
            salon("!membres:hs", Some("restricted"), &["!espace:hs"]),
            salon("!mixte:hs", Some("knock_restricted"), &["!espace:hs"]),
            salon("!ailleurs:hs", Some("restricted"), &["!autre:hs"]),
            salon("!demande:hs", Some("knock"), &[]),
            salon("!demande2:hs", Some("knock_restricted"), &["!autre:hs"]),
            salon("!prive:hs", Some("invite"), &[]),
            salon("!deja:hs", Some("public"), &[]),
            sous_espace,
        ]);
        let joined = HashSet::from(["!deja:hs".to_owned()]);
        let plan = entry_plan(Some(&h), "!espace:hs", &joined, &["!demande2:hs".to_owned()]);
        let mut rejoints: Vec<_> = plan.to_join.iter().map(|r| r.room.as_str()).collect();
        rejoints.sort();
        assert_eq!(rejoints, ["!membres:hs", "!mixte:hs", "!public:hs"]);
        assert!(plan.to_join.iter().all(|r| r.via == ["hs"]));
        // The room already asked for is no longer "to ask for".
        assert_eq!(plan.on_request, ["!demande:hs"]);
    }

    #[test]
    fn la_liste_ne_coche_que_les_salons_ouverts() {
        let h = hierarchie(vec![
            salon("!demande:hs", Some("knock"), &[]),
            salon("!prive:hs", Some("invite"), &[]),
            salon("!ancien:hs", None, &[]),
        ]);
        let rooms = choose_rooms(Some(&h), "!espace:hs", &HashSet::new(), "");
        let acces = |id: &str| rooms.iter().find(|r| r.id == id).map(|r| (r.access, r.common));
        assert_eq!(acces("!demande:hs"), Some((RoomAccess::OnRequest, false)));
        assert_eq!(acces("!prive:hs"), Some((RoomAccess::InviteOnly, false)));
        // Without a known rule: can be selected, never joined at once.
        assert_eq!(acces("!ancien:hs"), Some((RoomAccess::Open, false)));
        let tout: HashSet<String> = rooms.iter().map(|r| r.id.clone()).collect();
        let demandes = selected_join_requests(
            Some(&h),
            "!espace:hs",
            &HashSet::new(),
            &tout,
        );
        assert_eq!(
            demandes.iter().map(|r| r.room.as_str()).collect::<Vec<_>>(),
            ["!ancien:hs"]
        );
    }
}
