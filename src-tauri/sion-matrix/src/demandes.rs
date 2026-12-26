//! Invitation requests from a member to the administrators of their server.
//!
//! Only a server administrator can create a registration token. A member who
//! wants to bring someone therefore asks them:
//!
//! - **To whom**: the administrator contacts the server publishes at
//!   `/.well-known/matrix/support` (readable by anyone), limited to the
//!   accounts of the server itself.
//! - **Where**: a private encrypted room, created by the member at their first
//!   request and marked `com.sion.invite_requests` at its creation. The
//!   administrators are invited to it; Sion accepts these invitations by
//!   itself, and an administrator on another client reads the requests as
//!   ordinary messages.
//! - **What**: an `m.room.message` readable everywhere, which also carries the
//!   `com.sion.invite_request` key (target space, note). The answer of an
//!   administrator is a reply with `com.sion.invite_reply`: the link, or a
//!   refusal. The first valid answer wins.
//!
//! The link carries a token: it only goes through this encrypted room and is
//! never logged.
use std::future::IntoFuture;

use matrix_sdk::ruma::api::client::room::create_room::v3::{Request as CreerSalon, RoomPreset};
use matrix_sdk::ruma::api::client::room::Visibility;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{OwnedUserId, UserId};
use matrix_sdk::{Room, RoomMemberships};
use serde::Serialize;
use serde_json::{json, Value};

use crate::coeur::CoeurMatrix;
use crate::fonctions_sion::messages_filtres;
use crate::gestion::http;
use crate::inscription::lire_invitation;
use crate::{Erreur, Resultat};

/// Creation type of the request room.
pub const TYPE_SALON_DEMANDES: &str = "com.sion.invite_requests";
const CLE_DEMANDE: &str = "com.sion.invite_request";
const CLE_REPONSE: &str = "com.sion.invite_reply";
/// Limits: a note stays short.
const NOTE_MAX: usize = 500;
const CONTACTS_MAX: usize = 20;

/// A request and, once an administrator has handled it, the answer.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DemandeInvitation {
    pub salon: String,
    pub event_id: String,
    pub auteur: String,
    pub ts: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub espace: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub espace_nom: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reponse: Option<ReponseDemande>,
}

/// Answer of an administrator: an invitation link, or a refusal (no `lien`).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ReponseDemande {
    pub par: String,
    pub ts: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lien: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expire: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// A message of the request room, as given by the history.
pub(crate) struct MessageDemande<'a> {
    pub event_id: &'a str,
    pub auteur: &'a str,
    pub ts: i64,
    pub contenu: &'a Value,
}

fn texte_borne(texte: Option<&str>, max: usize) -> Option<String> {
    let texte = texte?.trim();
    if texte.is_empty() {
        return None;
    }
    Some(texte.chars().take(max).collect())
}

/// Room id, with its server or without (`!id`, v12 rooms).
fn espace_valide(id: &str) -> bool {
    id.len() <= 255
        && !id.chars().any(char::is_whitespace)
        && id.strip_prefix('!').is_some_and(|reste| match reste.split_once(':') {
            Some((opaque, serveur)) => !opaque.is_empty() && !serveur.is_empty(),
            None => !reste.is_empty(),
        })
}

/// Administrator contacts of a `/.well-known/matrix/support` answer: accounts
/// of this server (`m.role.admin`), without oneself, without duplicates,
/// limited in number.
pub(crate) fn admins_publies(support: &Value, serveur: &str, moi: &str) -> Vec<String> {
    let mut admins: Vec<String> = Vec::new();
    for contact in support.get("contacts").and_then(Value::as_array).into_iter().flatten() {
        if contact.get("role").and_then(Value::as_str) != Some("m.role.admin") {
            continue;
        }
        let Some(id) = contact.get("matrix_id").and_then(Value::as_str) else {
            continue;
        };
        let Ok(id) = UserId::parse(id) else {
            continue;
        };
        if id.server_name().as_str() != serveur || id.as_str() == moi || admins.iter().any(|a| a == id.as_str()) {
            continue;
        }
        admins.push(id.to_string());
        if admins.len() == CONTACTS_MAX {
            break;
        }
    }
    admins
}

/// Content of a request: `corps` is the readable text, already translated.
pub(crate) fn contenu_demande(corps: &str, espace: Option<&str>, espace_nom: Option<&str>, note: Option<&str>) -> Value {
    let mut demande = json!({ "v": 1 });
    if let Some(espace) = espace.filter(|id| espace_valide(id)) {
        demande["espace"] = json!(espace);
        if let Some(nom) = texte_borne(espace_nom, 255) {
            demande["espace_nom"] = json!(nom);
        }
    }
    if let Some(note) = texte_borne(note, NOTE_MAX) {
        demande["note"] = json!(note);
    }
    json!({ "msgtype": "m.text", "body": corps, CLE_DEMANDE: demande })
}

/// Content of an answer to the request `demande`: a link, or a refusal.
pub(crate) fn contenu_reponse(corps: &str, demande: &str, lien: Option<&str>, expire: Option<i64>, note: Option<&str>) -> Value {
    let mut reponse = json!({ "v": 1, "demande": demande });
    match lien {
        Some(lien) => {
            reponse["lien"] = json!(lien);
            if let Some(expire) = expire {
                reponse["expire"] = json!(expire);
            }
        }
        None => reponse["refus"] = json!(true),
    }
    if let Some(note) = texte_borne(note, NOTE_MAX) {
        reponse["note"] = json!(note);
    }
    json!({
        "msgtype": "m.text",
        "body": corps,
        "m.relates_to": { "m.in_reply_to": { "event_id": demande } },
        CLE_REPONSE: reponse,
    })
}

/// Requests of a room, oldest first. An answer only counts from an account
/// other than the author of the request, and a link only when it reads as a
/// Sion invitation. The first one wins.
pub(crate) fn lire_demandes(salon: &str, messages: &[MessageDemande<'_>]) -> Vec<DemandeInvitation> {
    let mut demandes: Vec<DemandeInvitation> = Vec::new();
    for message in messages {
        let Some(demande) = message.contenu.get(CLE_DEMANDE) else {
            continue;
        };
        let espace = demande.get("espace").and_then(Value::as_str).filter(|id| espace_valide(id)).map(str::to_owned);
        demandes.push(DemandeInvitation {
            salon: salon.to_owned(),
            event_id: message.event_id.to_owned(),
            auteur: message.auteur.to_owned(),
            ts: message.ts,
            espace_nom: espace.as_ref().and(texte_borne(demande.get("espace_nom").and_then(Value::as_str), 255)),
            espace,
            note: texte_borne(demande.get("note").and_then(Value::as_str), NOTE_MAX),
            reponse: None,
        });
    }
    for message in messages {
        let Some(reponse) = message.contenu.get(CLE_REPONSE) else {
            continue;
        };
        let Some(cible) = reponse.get("demande").and_then(Value::as_str) else {
            continue;
        };
        let Some(demande) = demandes.iter_mut().find(|d| d.event_id == cible) else {
            continue;
        };
        if demande.reponse.is_some() || demande.auteur == message.auteur || message.ts < demande.ts {
            continue;
        }
        let lien = reponse.get("lien").and_then(Value::as_str);
        let refus = reponse.get("refus").and_then(Value::as_bool) == Some(true);
        let lien = match (lien, refus) {
            (Some(lien), false) if lien.len() <= 2048 && lire_invitation(lien).is_some() => Some(lien.to_owned()),
            (None, true) => None,
            _ => continue,
        };
        demande.reponse = Some(ReponseDemande {
            par: message.auteur.to_owned(),
            ts: message.ts,
            expire: lien.as_ref().and(reponse.get("expire").and_then(Value::as_i64)),
            lien,
            note: texte_borne(reponse.get("note").and_then(Value::as_str), NOTE_MAX),
        });
    }
    demandes
}

fn brut<T>(valeur: Value) -> Resultat<Raw<T>> {
    Ok(Raw::from_json_string(valeur.to_string())?)
}

fn est_salon_demandes(salon: &Room) -> bool {
    salon.room_type().is_some_and(|genre| genre.to_string() == TYPE_SALON_DEMANDES)
}

// Each public method returns a boxed future (see `recursion_limit` in lib.rs);
// the work is in its twin with the `_` suffix.
impl CoeurMatrix {
    /// Administrators published as contacts by this server. Empty when it
    /// publishes none: a member then cannot ask for anything through Sion.
    pub async fn contacts_admin_serveur(&self) -> Resultat<Vec<String>> {
        Box::pin(self.contacts_admin_serveur_()).await
    }

    async fn contacts_admin_serveur_(&self) -> Resultat<Vec<String>> {
        let client = self.client().await.ok_or(Erreur::PasDeSession)?;
        let moi = client.user_id().ok_or(Erreur::PasDeSession)?.to_owned();
        let serveur = moi.server_name().to_string();
        let reponse = http("GET", &format!("https://{serveur}/.well-known/matrix/support"), None, None).await?;
        if !(200..300).contains(&reponse.status) {
            return Ok(Vec::new());
        }
        Ok(admins_publies(&reponse.corps, &serveur, moi.as_str()))
    }

    /// The request room of this account, if any: a joined room of this type
    /// that it created.
    fn mon_salon_demandes(client: &matrix_sdk::Client, moi: &UserId) -> Option<Room> {
        client
            .joined_rooms()
            .into_iter()
            .find(|salon| est_salon_demandes(salon) && salon.creators().is_some_and(|createurs| createurs.iter().any(|c| c == moi)))
    }

    /// Sends an invitation request to the published administrators, in the
    /// request room of this account (created when needed, and missing
    /// administrators are invited again). `corps` and `nom_salon` are already
    /// translated. Returns `(room, event)`.
    pub async fn demander_invitation(
        &self,
        corps: &str,
        nom_salon: &str,
        espace: Option<&str>,
        espace_nom: Option<&str>,
        note: Option<&str>,
    ) -> Resultat<(String, String)> {
        Box::pin(self.demander_invitation_(corps, nom_salon, espace, espace_nom, note)).await
    }

    async fn demander_invitation_(
        &self,
        corps: &str,
        nom_salon: &str,
        espace: Option<&str>,
        espace_nom: Option<&str>,
        note: Option<&str>,
    ) -> Resultat<(String, String)> {
        let client = self.client().await.ok_or(Erreur::PasDeSession)?;
        let moi = client.user_id().ok_or(Erreur::PasDeSession)?.to_owned();
        let admins = self.contacts_admin_serveur_().await?;
        if admins.is_empty() {
            return Err(Erreur::Autre("aucun contact admin publié par le serveur".into()));
        }
        let admins: Vec<OwnedUserId> = admins.iter().filter_map(|id| UserId::parse(id).ok()).collect();
        let salon = match Self::mon_salon_demandes(&client, &moi) {
            Some(salon) => {
                let presents = salon.members_no_sync(RoomMemberships::JOIN | RoomMemberships::INVITE).await.unwrap_or_default();
                for admin in &admins {
                    if !presents.iter().any(|m| m.user_id() == admin) {
                        if let Err(e) = Box::pin(salon.invite_user_by_id(admin)).await {
                            log::warn!("[Sion][matrix] demande d'invitation : {admin} non invité : {e}");
                        }
                    }
                }
                salon
            }
            None => {
                let mut requete = CreerSalon::new();
                requete.name = texte_borne(Some(nom_salon), 255);
                requete.preset = Some(RoomPreset::PrivateChat);
                requete.visibility = Visibility::Private;
                requete.invite = admins.clone();
                requete.creation_content = Some(brut(json!({ "type": TYPE_SALON_DEMANDES }))?);
                requete.initial_state = vec![
                    brut(json!({ "type": "m.room.encryption", "state_key": "", "content": { "algorithm": "m.megolm.v1.aes-sha2" } }))?,
                    brut(json!({ "type": "m.room.history_visibility", "state_key": "", "content": { "history_visibility": "invited" } }))?,
                    brut(json!({ "type": "m.room.guest_access", "state_key": "", "content": { "guest_access": "forbidden" } }))?,
                ];
                Box::pin(client.create_room(requete)).await?
            }
        };
        let contenu = contenu_demande(corps, espace, espace_nom, note);
        let envoi = Box::pin(salon.send_raw("m.room.message", contenu).into_future()).await?;
        Ok((salon.room_id().to_string(), envoi.response.event_id.to_string()))
    }

    /// All the requests of the joined request rooms, newest first: those of
    /// others (for an administrator) and one's own.
    pub async fn demandes_invitation(&self) -> Resultat<Vec<DemandeInvitation>> {
        Box::pin(self.demandes_invitation_()).await
    }

    async fn demandes_invitation_(&self) -> Resultat<Vec<DemandeInvitation>> {
        let client = self.client().await.ok_or(Erreur::PasDeSession)?;
        let mut toutes = Vec::new();
        for salon in client.joined_rooms().into_iter().filter(est_salon_demandes) {
            let id = salon.room_id().to_string();
            let evenements = match messages_filtres(&salon, &["m.room.message"]).await {
                Ok(evenements) => evenements,
                Err(e) => {
                    log::warn!("[Sion][matrix] salon de demandes {id} illisible : {e}");
                    continue;
                }
            };
            let messages: Vec<MessageDemande<'_>> = evenements
                .iter()
                .map(|e| MessageDemande { event_id: &e.id, auteur: &e.expediteur, ts: e.ts, contenu: &e.contenu })
                .collect();
            toutes.extend(lire_demandes(&id, &messages));
        }
        toutes.sort_by(|a, b| b.ts.cmp(&a.ts));
        Ok(toutes)
    }

    /// Answers a request: `lien` for the created invitation, `None` for a
    /// refusal. `corps` is the readable text, already translated (it holds the
    /// link for the other clients).
    pub async fn repondre_demande(
        &self,
        salon: &str,
        demande: &str,
        corps: &str,
        lien: Option<&str>,
        expire: Option<i64>,
        note: Option<&str>,
    ) -> Resultat<String> {
        Box::pin(self.repondre_demande_(salon, demande, corps, lien, expire, note)).await
    }

    async fn repondre_demande_(
        &self,
        salon: &str,
        demande: &str,
        corps: &str,
        lien: Option<&str>,
        expire: Option<i64>,
        note: Option<&str>,
    ) -> Resultat<String> {
        let salon = self.salon(salon).await?;
        if !est_salon_demandes(&salon) {
            return Err(Erreur::Autre("ce salon n'est pas un salon de demandes".into()));
        }
        if !demande.starts_with('$') {
            return Err(Erreur::Autre("demande inconnue".into()));
        }
        if lien.is_some_and(|lien| lire_invitation(lien).is_none()) {
            return Err(Erreur::Autre("lien d'invitation invalide".into()));
        }
        let contenu = contenu_reponse(corps, demande, lien, expire, note);
        let envoi = Box::pin(salon.send_raw("m.room.message", contenu).into_future()).await?;
        Ok(envoi.response.event_id.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIEN: &str = "https://join.sionchat.fr/inscription#serveur=sionchat.fr&jeton=k7Qx9abc&espace=%21jeux%3Asionchat.fr&expire=1798000000";

    fn message<'a>(event_id: &'a str, auteur: &'a str, ts: i64, contenu: &'a Value) -> MessageDemande<'a> {
        MessageDemande { event_id, auteur, ts, contenu }
    }

    #[test]
    fn contacts_admin_du_serveur_seulement() {
        let support = json!({ "contacts": [
            { "matrix_id": "@flamme:sionchat.fr", "role": "m.role.admin" },
            { "matrix_id": "@narkow:sionchat.fr", "role": "m.role.admin" },
            { "matrix_id": "@narkow:sionchat.fr", "role": "m.role.admin" },
            { "matrix_id": "@moi:sionchat.fr", "role": "m.role.admin" },
            { "matrix_id": "@ailleurs:autre.org", "role": "m.role.admin" },
            { "matrix_id": "@secu:sionchat.fr", "role": "m.role.security" },
            { "email_address": "admin@sionchat.fr", "role": "m.role.admin" },
            { "matrix_id": "pas un id", "role": "m.role.admin" },
        ] });
        assert_eq!(admins_publies(&support, "sionchat.fr", "@moi:sionchat.fr"), ["@flamme:sionchat.fr", "@narkow:sionchat.fr"]);
        assert!(admins_publies(&json!({}), "sionchat.fr", "@moi:sionchat.fr").is_empty());
    }

    #[test]
    fn demande_lisible_partout_et_structuree() {
        let contenu = contenu_demande("Paul demande une invitation", Some("!jeux:sionchat.fr"), Some(" Jeux "), Some("  pour Léa "));
        assert_eq!(contenu["msgtype"], "m.text");
        assert_eq!(contenu["body"], "Paul demande une invitation");
        assert_eq!(contenu[CLE_DEMANDE], json!({ "v": 1, "espace": "!jeux:sionchat.fr", "espace_nom": "Jeux", "note": "pour Léa" }));
        // A malformed space is not forwarded, nor is its name; an empty note neither.
        let contenu = contenu_demande("x", Some("jeux"), Some("Jeux"), Some("  "));
        assert_eq!(contenu[CLE_DEMANDE], json!({ "v": 1 }));
        for douteux in ["!", "!:sionchat.fr", "!jeux:", "#jeux:sionchat.fr"] {
            assert_eq!(contenu_demande("x", Some(douteux), None, None)[CLE_DEMANDE], json!({ "v": 1 }), "{douteux}");
        }
        // v12 rooms: the id no longer has a server.
        let v12 = "!Qx7kP2mZ9aBcDeFgHiJkLmNoPqRsTuVwXyZ0123456_-";
        assert_eq!(contenu_demande("x", Some(v12), None, None)[CLE_DEMANDE]["espace"], v12);
        let longue = "é".repeat(900);
        let contenu = contenu_demande("x", None, None, Some(&longue));
        assert_eq!(contenu[CLE_DEMANDE]["note"].as_str().unwrap().chars().count(), NOTE_MAX);
    }

    #[test]
    fn reponse_en_reponse_a_la_demande() {
        let contenu = contenu_reponse("Voici le lien", "$d1", Some(LIEN), Some(1798000000), None);
        assert_eq!(contenu["m.relates_to"]["m.in_reply_to"]["event_id"], "$d1");
        assert_eq!(contenu[CLE_REPONSE], json!({ "v": 1, "demande": "$d1", "lien": LIEN, "expire": 1798000000 }));
        let contenu = contenu_reponse("Refusée", "$d1", None, Some(5), Some("pas maintenant"));
        assert_eq!(contenu[CLE_REPONSE], json!({ "v": 1, "demande": "$d1", "refus": true, "note": "pas maintenant" }));
    }

    #[test]
    fn la_premiere_reponse_valable_l_emporte() {
        let demande = contenu_demande("Paul demande", Some("!jeux:sionchat.fr"), Some("Jeux"), None);
        let autre = contenu_demande("Paul redemande", None, None, Some("sans espace"));
        let sienne = contenu_reponse("auto", "$d1", Some(LIEN), None, None);
        let faux = contenu_reponse("faux", "$d1", Some("https://exemple.org/piege"), None, None);
        let refus = contenu_reponse("non", "$d1", None, None, Some("complet"));
        let lien = contenu_reponse("lien", "$d1", Some(LIEN), Some(1798000000), None);
        let texte = json!({ "msgtype": "m.text", "body": "merci !" });
        let messages = [
            message("$d1", "@paul:sionchat.fr", 10, &demande),
            message("$r0", "@paul:sionchat.fr", 11, &sienne),
            message("$r1", "@flamme:sionchat.fr", 12, &faux),
            message("$t", "@paul:sionchat.fr", 13, &texte),
            message("$r2", "@narkow:sionchat.fr", 14, &refus),
            message("$r3", "@flamme:sionchat.fr", 15, &lien),
            message("$d2", "@paul:sionchat.fr", 20, &autre),
        ];
        let demandes = lire_demandes("!dem:sionchat.fr", &messages);
        assert_eq!(demandes.len(), 2);
        // Authors do not answer themselves, and a link that is not an
        // invitation does not count: the refusal comes first.
        let reponse = demandes[0].reponse.as_ref().unwrap();
        assert_eq!((reponse.par.as_str(), reponse.lien.as_deref(), reponse.note.as_deref()), ("@narkow:sionchat.fr", None, Some("complet")));
        assert_eq!(demandes[0].espace.as_deref(), Some("!jeux:sionchat.fr"));
        assert_eq!(demandes[0].espace_nom.as_deref(), Some("Jeux"));
        assert_eq!(demandes[1].note.as_deref(), Some("sans espace"));
        assert!(demandes[1].reponse.is_none());
    }

    #[test]
    fn lien_accepte_avec_son_echeance() {
        let demande = contenu_demande("Paul demande", None, None, None);
        let lien = contenu_reponse("lien", "$d1", Some(LIEN), Some(1798000000), None);
        let messages = [message("$d1", "@paul:sionchat.fr", 10, &demande), message("$r", "@flamme:sionchat.fr", 11, &lien)];
        let demandes = lire_demandes("!dem:sionchat.fr", &messages);
        let reponse = demandes[0].reponse.as_ref().unwrap();
        assert_eq!(reponse.lien.as_deref(), Some(LIEN));
        assert_eq!(reponse.expire, Some(1798000000));
        let json = serde_json::to_value(&demandes[0]).unwrap();
        assert_eq!(json["reponse"]["par"], "@flamme:sionchat.fr");
        assert!(json.get("espace").is_none());
    }
}
