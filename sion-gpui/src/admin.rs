//! Native administration. The existing Matrix core keeps authentication and
//! serializes commands to the homeserver's administration bot.
use crate::backend::Backend;
use crate::i18n::t;
use anyhow::{Context, Result};
use futures_util::{StreamExt, stream};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashSet};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

pub(crate) fn plain_reply(reply: &str) -> String {
    let mut plain = String::new();
    let mut tag = false;
    for c in reply.chars() {
        match c {
            '<' => tag = true,
            '>' => {
                tag = false;
                plain.push(' ');
            }
            c if !tag => plain.push(c),
            _ => {}
        }
    }
    plain.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(crate) fn room_entries(value: &Value) -> Result<Vec<Value>> {
    let rooms = value["rooms"]
        .as_array()
        .context(t("admin.actions.roomsLoadFailed"))?;
    let mut seen = HashSet::new();
    Ok(rooms
        .iter()
        .filter_map(|room| {
            let id = room
                .as_str()
                .or_else(|| room["room_id"].as_str())
                .or_else(|| room["id"].as_str())?;
            if !valid_room_token(id) || !seen.insert(id.to_owned()) {
                return None;
            }
            Some(json!({"id":id,"name":room["name"],"room_type":room["room_type"]}))
        })
        .collect())
}

fn valid_room_token(id: &str) -> bool {
    id.starts_with('!') && id.len() > 1 && !id.chars().any(|c| c.is_whitespace() || c.is_control())
}

fn human_user(id: &str, server: &str) -> bool {
    let Some((local, domain)) = id.strip_prefix('@').and_then(|id| id.split_once(':')) else {
        return false;
    };
    domain == server
        && !local.is_empty()
        && local
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._=-/+".contains(&c))
        && !matches!(
            local.to_ascii_lowercase().as_str(),
            "conduit" | "conduwuit" | "continuwuity" | "server" | "admin"
        )
}

fn users_from_reply(reply: &str, server: &str) -> BTreeSet<String> {
    let mut plain = String::new();
    let mut tag = false;
    for character in reply.chars() {
        match character {
            '<' => tag = true,
            '>' => {
                tag = false;
                plain.push(' ');
            }
            c if !tag => plain.push(c),
            _ => {}
        }
    }
    plain
        .split(|c: char| c.is_whitespace() || "`\"'(),;|".contains(c))
        .filter(|id| human_user(id, server))
        .map(str::to_owned)
        .collect()
}

fn suspend_path(user: &str) -> String {
    let mut url = reqwest::Url::parse("https://unused.test/").unwrap();
    url.path_segments_mut().unwrap().push(user);
    format!(
        "/_matrix/client/unstable/uk.timedout.msc4323/admin/suspend{}",
        url.path()
    )
}

impl Backend {
    async fn admin_json(&self, path: &str, auth: bool) -> Result<Value> {
        let response = self.core.requete_admin("GET", path, None, auth).await?;
        anyhow::ensure!(
            (200..300).contains(&response.status),
            "{} ({})",
            response.corps["error"]
                .as_str()
                .unwrap_or(t("admin.actions.roomsLoadFailed")),
            response.status
        );
        Ok(response.corps)
    }

    pub async fn admin_stats(&self) -> Result<Value> {
        self.require_server_admin().await?;
        let (version, users, rooms) = tokio::join!(
            self.admin_json("/_continuwuity/server_version", false),
            self.admin_json("/_continuwuity/local_user_count", false),
            self.admin_json("/_continuwuity/admin/rooms/list", true),
        );
        let errors: Vec<_> = [&version, &users, &rooms]
            .into_iter()
            .filter_map(|r| r.as_ref().err().map(ToString::to_string))
            .collect();
        let total_rooms = rooms
            .ok()
            .and_then(|r| room_entries(&r).ok())
            .map(|r| r.len());
        Ok(
            json!({"version":version.ok(),"users":users.ok(),"total_rooms":total_rooms,"errors":errors}),
        )
    }

    pub async fn admin_health(&self) -> Result<Value> {
        self.require_server_admin().await?;
        let uptime = self
            .core
            .commande_admin("!admin server uptime")
            .await
            .map(|s| plain_reply(&s));
        let memory = self
            .core
            .commande_admin("!admin server memory-usage")
            .await
            .map(|s| plain_reply(&s));
        let ram = memory.as_ref().ok().and_then(|s| {
            let lower = s.to_lowercase();
            let rest = lower.split_once("memory buffers:")?.1;
            let mut words = rest.split_whitespace();
            let value = words.next()?;
            Some(if value.chars().all(|c| c.is_ascii_digit() || c == '.') {
                format!("{value} {}", words.next().unwrap_or_default())
            } else {
                value.to_owned()
            })
        });
        Ok(json!({"uptime":uptime.ok(),"ram":ram}))
    }

    pub async fn admin_rooms(&self) -> Result<Value> {
        self.require_server_admin().await?;
        let response = self
            .admin_json("/_continuwuity/admin/rooms/list", true)
            .await?;
        Ok(json!({"rooms":room_entries(&response)?}))
    }

    pub async fn admin_delete_room(&self, room: &str) -> Result<Value> {
        self.require_server_admin().await?;
        anyhow::ensure!(valid_room_token(room), t("admin.actions.roomDeleteFailed"));
        anyhow::ensure!(
            self.core.salon_admin().await?.as_deref() != Some(room),
            t("admin.actions.roomDeleteFailed")
        );
        let known = self.core.salons_actuels();
        anyhow::ensure!(
            !known.iter().any(|r| r.id == room && r.is_dm),
            t("admin.actions.roomDeleteFailed")
        );
        let listed = self.admin_rooms().await?;
        anyhow::ensure!(
            listed["rooms"]
                .as_array()
                .is_some_and(|rs| rs.iter().any(|r| r["id"] == room)),
            t("admin.actions.roomDeleteFailed")
        );
        let mut failures = vec![];
        if let Ok(details) = self.core.details_salon_complet(room).await {
            for member in details.membres {
                let local = member
                    .user_id
                    .split(':')
                    .next()
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                if matches!(
                    local.as_str(),
                    "@conduit" | "@conduwuit" | "@continuwuity" | "@server" | "@admin"
                ) {
                    continue;
                }
                if let Err(error) = self
                    .core
                    .commande_admin(&format!(
                        "!admin users force-leave-room {} {room}",
                        member.user_id
                    ))
                    .await
                {
                    failures.push(format!("{} : {error}", member.user_id));
                }
            }
        }
        let mut url = reqwest::Url::parse("https://unused.test/_continuwuity/admin/rooms/")?;
        url.path_segments_mut()
            .unwrap()
            .pop_if_empty()
            .push(room)
            .push("ban");
        let response = self
            .core
            .requete_admin("PUT", url.path(), Some(json!({"banned":true})), true)
            .await?;
        anyhow::ensure!(
            (200..300).contains(&response.status),
            "{}",
            response.corps["error"]
                .as_str()
                .unwrap_or(t("admin.actions.roomDeleteFailed"))
        );
        Ok(json!({"deleted_room":room,"partial_failures":failures}))
    }
    async fn require_server_admin(&self) -> Result<String> {
        let client = self
            .core
            .client()
            .await
            .context(t("gpui.ui.no_active_session"))?;
        let own = client.user_id().context("Compte indisponible")?.to_string();
        anyhow::ensure!(
            self.core.admins_serveur().await?.contains(&own),
            "Ce compte n'est pas administrateur du serveur"
        );
        Ok(own)
    }

    async fn admission_rooms(&self, space: &str) -> Result<Vec<String>> {
        let rooms = self.core.salons_actuels();
        if !space.is_empty() && space != "@dm" {
            let scope = rooms
                .iter()
                .find(|room| room.id == space && room.is_space && room.membership == "join")
                .context("Choisis un espace rejoint")?;
            let details = self.core.details_salon_complet(space).await?;
            anyhow::ensure!(
                details.moi >= details.niveau_etat,
                t("gpui.ui.you_must_manage_this_space")
            );
            let mut targets = vec![scope.id.clone()];
            for id in scope
                .common_room_ids
                .iter()
                .chain(scope.board_room_id.iter())
            {
                if !scope.space_children.contains(id) || targets.contains(id) {
                    continue;
                }
                let rules = self.core.etats(id, "m.room.join_rules").await?;
                let common = rules.iter().any(|rule| {
                    rule.content["join_rule"] == "public"
                        || (matches!(
                            rule.content["join_rule"].as_str(),
                            Some("restricted" | "knock_restricted")
                        ) && rule.content["allow"].as_array().is_some_and(|allow| {
                            allow.iter().any(|entry| {
                                entry["type"] == "m.room_membership" && entry["room_id"] == space
                            })
                        }))
                });
                if common {
                    targets.push(id.clone());
                }
            }
            return Ok(targets);
        }
        anyhow::ensure!(
            !rooms.iter().any(|room| room.is_space),
            "Choisis l'espace dans lequel admettre le compte"
        );
        let admin = self.core.salon_admin().await?;
        let mut targets = vec![];
        for room in rooms.iter().filter(|room| {
            room.membership == "join"
                && !room.is_dm
                && !room.is_space
                && Some(&room.id) != admin.as_ref()
        }) {
            if self
                .core
                .details_salon(&room.id)
                .await?
                .regle_acces
                .as_deref()
                == Some("public")
            {
                targets.push(room.id.clone());
            }
        }
        Ok(targets)
    }

    pub async fn admin_accounts(&self, space: &str) -> Result<Value> {
        let own = self.require_server_admin().await?;
        let server = own
            .split_once(':')
            .context("Identifiant Matrix invalide")?
            .1;
        let reply = self.core.commande_admin("!admin users list-users").await?;
        let admins = self.core.admins_serveur().await?;
        let mut ids = users_from_reply(&reply, server);
        ids.extend(admins.iter().filter(|id| human_user(id, server)).cloned());
        let admission = self.admission_rooms(space).await;
        let mut integrated = HashSet::new();
        if let Ok(rooms) = &admission {
            for room in rooms {
                for member in self.core.details_salon_complet(room).await?.membres {
                    integrated.insert(member.user_id);
                }
            }
        }
        let unavailable = Arc::new(AtomicBool::new(false));
        let mut accounts=stream::iter(ids.into_iter().map(|id| {
            let unavailable=unavailable.clone();
            let admins=&admins;
            let admission=&admission;
            let integrated=&integrated;
            async move {
            let response = if unavailable.load(Ordering::Acquire) { None } else {
                self.core.requete_admin("GET", &suspend_path(&id), None, true).await.ok()
            };
            if response.as_ref().is_some_and(|r|r.status==404 && r.corps["errcode"]!="M_NOT_FOUND") {
                unavailable.store(true,Ordering::Release);
            }
            let Some(response)=response else {
                return json!({"id":id,"admin":admins.contains(&id),"inactive":false,"suspended":null,"isolated":admission.as_ref().ok().map(|_|!integrated.contains(&id))});
            };
            let inactive = matches!(
                response.corps["errcode"].as_str(),
                Some("M_USER_DEACTIVATED" | "M_NOT_FOUND")
            );
            let suspended = if response.status == 200 {
                response.corps["suspended"].as_bool()
            } else {
                None
            };
            json!({ "id": id, "admin": admins.contains(&id), "inactive": inactive, "suspended": suspended, "isolated": admission.as_ref().ok().map(|_| !integrated.contains(&id)) })
        }})).buffer_unordered(8).collect::<Vec<_>>().await;
        accounts.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
        Ok(
            json!({"accounts": accounts, "account_scope": space, "admission_error": admission.err().map(|error| error.to_string()), "accounts_reply": reply }),
        )
    }

    pub async fn admin_account_action(
        &self,
        user: &str,
        action: &str,
        space: &str,
    ) -> Result<Value> {
        let own = self.require_server_admin().await?;
        anyhow::ensure!(
            human_user(user, own.split_once(':').context("Compte invalide")?.1),
            "Choisis un compte humain de ce serveur"
        );
        anyhow::ensure!(
            own != user,
            "Cette action sur ton propre compte n'est pas disponible ici"
        );
        let mut failures = vec![];
        let reply = match action {
            "approve" | "suspend" | "resume" => {
                // Validate the entire scope before changing a suspension.
                let rooms = if action == "approve" {
                    self.admission_rooms(space).await?
                } else {
                    vec![]
                };
                let response = self
                    .core
                    .requete_admin(
                        "PUT",
                        &suspend_path(user),
                        Some(json!({ "suspended": action == "suspend" })),
                        true,
                    )
                    .await?;
                anyhow::ensure!(
                    (200..300).contains(&response.status)
                        || (action == "approve" && response.corps["errcode"] == "M_UNRECOGNIZED"),
                    crate::i18n::args(
                        "gpui.serverRejected",
                        &[(
                            "error",
                            response.corps["error"]
                                .as_str()
                                .unwrap_or(t("gpui.ui.suspension_unavailable"))
                                .to_owned()
                        )]
                    )
                );
                for room in rooms {
                    if let Err(error) = self
                        .core
                        .commande_admin(&format!("!admin users force-join-room {user} {room}"))
                        .await
                    {
                        failures.push(format!("{room} : {error}"));
                    }
                }
                t("gpui.ui.account_updated").to_owned()
            }
            "deactivate" => {
                self.core
                    .commande_admin(&format!("!admin users deactivate {user}"))
                    .await?
            }
            "promote" => {
                let reply = self
                    .core
                    .commande_admin(&format!("!admin users make-user-admin {user}"))
                    .await?;
                let admin = self.core.salon_admin().await?;
                if let Some(room) = &admin {
                    if let Err(error) = self
                        .core
                        .commande_admin(&format!("!admin users force-join-room {user} {room}"))
                        .await
                    {
                        failures.push(format!("{room} : {error}"));
                    }
                }
                for room in
                    self.core.salons_actuels().iter().filter(|r| {
                        r.membership == "join" && !r.is_dm && Some(&r.id) != admin.as_ref()
                    })
                {
                    let details = self.core.details_salon(&room.id).await?;
                    if details.moi < 100 {
                        continue;
                    }
                    if !details.membres.iter().any(|m| m.user_id == user) {
                        if let Err(error) = self
                            .core
                            .commande_admin(&format!(
                                "!admin users force-join-room {user} {}",
                                room.id
                            ))
                            .await
                        {
                            failures.push(format!("{} : {error}", room.id));
                            continue;
                        }
                    }
                    if let Err(error) = self.core.changer_niveau(&room.id, user, 100).await {
                        failures.push(format!("{} : {error}", room.id));
                    }
                }
                reply
            }
            "demote" => {
                let room = self
                    .core
                    .salon_admin()
                    .await?
                    .context(t("gpui.ui.administration_room_not_found"))?;
                self.core.changer_niveau(&room, user, 0).await?;
                for target in self
                    .core
                    .salons_actuels()
                    .iter()
                    .filter(|r| r.membership == "join" && !r.is_dm && r.id != room)
                {
                    if self.core.details_salon(&target.id).await?.moi < 100 {
                        continue;
                    }
                    if let Err(error) = self.core.changer_niveau(&target.id, user, 0).await {
                        failures.push(format!("{} : {error}", target.id));
                    }
                }
                if let Err(error) = self
                    .core
                    .commande_admin(&format!("!admin users force-leave-room {user} {room}"))
                    .await
                {
                    failures.push(format!("{room} : {error}"));
                }
                t("gpui.ui.administration_permissions_removed_in_the_server_room").into()
            }
            _ => anyhow::bail!(t("gpui.ui.unknown_administration_action")),
        };
        Ok(json!({ "reply": reply, "partial_failures": failures }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn room_list_accepts_ids_and_metadata_but_rejects_command_separators_and_duplicates() {
        let rooms=room_entries(&json!({"rooms":["!a:server",{"room_id":"!b:server","name":"General"},"!a:server","not-a-room","!x\n!admin"]})).unwrap();
        assert_eq!(rooms.len(), 2);
        assert_eq!(rooms[1]["name"], "General");
        assert!(room_entries(&json!({"unexpected":[]})).is_err());
    }
    #[test]
    fn bot_formatted_replies_become_plain_text_without_concatenating_values() {
        assert_eq!(
            plain_reply("<p>Memory buffers: <b>128 MiB</b></p>\n<p>OK</p>"),
            "Memory buffers: 128 MiB OK"
        );
    }
    #[test]
    fn only_local_human_accounts_can_be_used_in_bot_commands() {
        assert!(human_user("@alice:matrix.test:8448", "matrix.test:8448"));
        for id in [
            "@alice:other.test",
            "@Conduit:matrix.test",
            "@a:matrix.test --force",
            "@a\n!admin:matrix.test",
            "@a:matrix.test/",
        ] {
            assert!(!human_user(id, "matrix.test"));
        }
        assert_eq!(
            users_from_reply(
                "<table><tr><td>@alice:matrix.test</td></tr><tr><td>@conduit:matrix.test</td></tr></table>",
                "matrix.test"
            ),
            BTreeSet::from(["@alice:matrix.test".into()])
        );
        assert!(suspend_path("@a:matrix.test").ends_with("@a:matrix.test"));
    }
}
