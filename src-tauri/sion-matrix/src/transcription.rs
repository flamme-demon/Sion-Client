//! Transcript session rooms: invitations read from the stripped state, checks
//! after `join`, proper exit and idempotent invitation of a latecomer.
//!
//! No acceptance rule here: the core exposes the facts, `sion-gpui` decides
//! (one criterion depends on the voice state, which lives in the interface).
use std::future::IntoFuture;
use matrix_sdk::deserialized_responses::RawAnySyncOrStrippedState;
use matrix_sdk::ruma::api::client::uiaa::UiaaResponse;
use matrix_sdk::ruma::api::error::{ErrorKind, FromHttpResponseError, RetryAfter};
use matrix_sdk::ruma::events::room::power_levels::UserPowerLevel;
use matrix_sdk::ruma::events::StateEventType;
use matrix_sdk::ruma::{EventId, UserId};
use matrix_sdk::{HttpError, RoomMemberships, RoomState};
use serde_json::{Value, json};

use crate::coeur::CoeurMatrix;
use crate::fonctions_sion::messages_filtres;
use crate::{salons, Erreur, Resultat};

/// State type that carries the link in the session room.
const TYPE_PARENT: &str = "com.sion.transcript.parent";
/// Deletion tombstone: a state, never a message.
pub const TYPE_SUPPRIME: &str = "com.sion.transcript.deleted";
/// Content types a deletion may redact. `m.room.create` is never one of them:
/// it cannot be redacted.
pub const TYPES_CONTENU: [&str; 4] = [
    "com.sion.transcript",
    "com.sion.transcript.summary",
    "com.sion.transcript.session",
    "m.room.message",
];
/// Required Megolm algorithm.
pub const ALGORITHME_MEGOLM: &str = "m.megolm.v1.aes-sha2";

/// Invitation to a transcript session room, as given by the stripped state
/// **before** any membership.
#[derive(Clone, Debug, PartialEq)]
pub struct InvitationTranscription {
    pub salon: String,
    /// Author of the invitation (`invite_details().inviter`).
    pub invitant: Option<String>,
    /// Full content of `m.room.create` (non-standard key included).
    pub creation: Value,
    /// Algorithm of `m.room.encryption`, missing when the state is.
    pub chiffrement: Option<String>,
    /// `join_rule` of `m.room.join_rules` when present.
    pub regle_acces: Option<String>,
}

/// State read again **after** `join`, for the checks.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EtatTranscription {
    pub parent: Option<String>,
    pub session: Option<String>,
    /// `history_visibility` (doit valoir `joined`).
    pub visibilite: Option<String>,
    /// `join_rule` (doit valoir `invite`).
    pub regle_acces: Option<String>,
    /// `latest_encryption_state().is_encrypted()` or the Megolm state.
    pub chiffre: bool,
}

/// A content event of a session room, with its known redaction state
/// (`unsigned.redacted_because`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EvenementSuppression {
    pub id: String,
    pub type_: String,
    pub sender: String,
    pub supprime: bool,
}

/// Classified result of a redaction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IssueRedaction {
    Reussi,
    /// 404: event already missing or redacted, counted as done.
    DejaAbsent,
    /// 403 (or final 4xx): stop, the queue stays intact.
    Interdit,
    /// 429: wait asked by the server (0 = local backoff).
    Limite(u64),
    /// 5xx or network: new attempt with a backoff.
    Temporaire(String),
}

/// Classifies an HTTP status and its `retry_after_ms`. Pure, tested without a
/// server.
pub fn classer_redaction(status: u16, retry_after_ms: Option<u64>) -> IssueRedaction {
    match status {
        200..=299 => IssueRedaction::Reussi,
        404 => IssueRedaction::DejaAbsent,
        429 => IssueRedaction::Limite(retry_after_ms.unwrap_or(0)),
        500..=599 => IssueRedaction::Temporaire(format!("HTTP {status}")),
        400..=499 => IssueRedaction::Interdit,
        _ => IssueRedaction::Temporaire(format!("HTTP {status}")),
    }
}

/// Content of the tombstone: `{deleted_at, by, v}`.
pub fn marqueur_suppression(by: &str, deleted_at: i64) -> Value {
    json!({ "deleted_at": deleted_at, "by": by, "v": 1 })
}

fn duree_ms(retry: &RetryAfter) -> u64 {
    match retry {
        RetryAfter::Delay(duree) => duree.as_millis().min(u128::from(u64::MAX)) as u64,
        RetryAfter::DateTime(quand) => quand
            .duration_since(std::time::SystemTime::now())
            .map(|duree| duree.as_millis().min(u128::from(u64::MAX)) as u64)
            .unwrap_or(0),
    }
}

/// Status and `retry_after_ms` of a Matrix `ResponseError`, when it is one.
fn statut_erreur(error: &matrix_sdk::Error) -> Option<(u16, Option<u64>)> {
    let matrix_sdk::Error::Http(http) = error else {
        return None;
    };
    let HttpError::Api(reponse) = http.as_ref() else {
        return None;
    };
    let FromHttpResponseError::Server(UiaaResponse::MatrixError(api)) = reponse.as_ref() else {
        return None;
    };
    let retry = match api.error_kind() {
        Some(ErrorKind::LimitExceeded(donnees)) => donnees.retry_after.as_ref().map(duree_ms),
        _ => None,
    };
    Some((api.status_code.as_u16(), retry))
}

/// Classifies a redaction error: network = temporary, 429 = limit
/// (retry_after), the rest by status. Pure, tested without a server.
pub fn classer_erreur_redaction(error: &matrix_sdk::Error) -> IssueRedaction {
    match statut_erreur(error) {
        Some((status, retry)) => classer_redaction(status, retry),
        None => IssueRedaction::Temporaire(error.to_string()),
    }
}

async fn contenu_etat(salon: &matrix_sdk::Room, type_: StateEventType) -> Option<Value> {
    let brut = salon.get_state_event(type_, "").await.ok().flatten()?;
    let json = match brut {
        RawAnySyncOrStrippedState::Sync(e) => e.json().get().to_owned(),
        RawAnySyncOrStrippedState::Stripped(e) => e.json().get().to_owned(),
    };
    let value: Value = serde_json::from_str(&json).ok()?;
    value.get("content").cloned()
}

fn texte(contenu: Option<&Value>, cle: &str) -> Option<String> {
    contenu
        .and_then(|c| c.get(cle))
        .and_then(Value::as_str)
        .filter(|v| !v.trim().is_empty())
        .map(str::to_owned)
}

impl CoeurMatrix {
    /// Pending invitations to a transcript session room. Ordinary rooms and
    /// spaces are not exposed: the core keeps accepting them by itself.
    pub async fn invitations_transcription(&self) -> Resultat<Vec<InvitationTranscription>> {
        let client = self.client().await.ok_or(Erreur::PasDeSession)?;
        let mut liste = Vec::new();
        for salon in client.invited_rooms() {
            let Some(creation) = contenu_etat(&salon, StateEventType::RoomCreate).await else {
                continue;
            };
            if salons::est_salon_transcription(&creation).is_none() {
                continue;
            }
            let invitant = salon
                .invite_details()
                .await
                .ok()
                .and_then(|details| details.inviter)
                .map(|inviter| inviter.user_id().to_string());
            let chiffrement = contenu_etat(&salon, StateEventType::RoomEncryption)
                .await
                .and_then(|c| texte(Some(&c), "algorithm"));
            let regle_acces = contenu_etat(&salon, StateEventType::RoomJoinRules)
                .await
                .and_then(|c| texte(Some(&c), "join_rule"));
            liste.push(InvitationTranscription {
                salon: salon.room_id().to_string(),
                invitant,
                creation,
                chiffrement,
                regle_acces,
            });
        }
        liste.sort_by(|a, b| a.salon.cmp(&b.salon));
        Ok(liste)
    }

    /// State of the session room after `join`: link, visibility, join rule and
    /// encryption. Each missing field is a failure for the caller.
    pub async fn etat_transcription(&self, salon: &str) -> Resultat<EtatTranscription> {
        let salon = self.salon(salon).await?;
        let lien = contenu_etat(&salon, StateEventType::from(TYPE_PARENT)).await;
        let visibilite = contenu_etat(&salon, StateEventType::RoomHistoryVisibility)
            .await
            .and_then(|c| texte(Some(&c), "history_visibility"));
        let regle_acces = contenu_etat(&salon, StateEventType::RoomJoinRules)
            .await
            .and_then(|c| texte(Some(&c), "join_rule"));
        let algorithme = contenu_etat(&salon, StateEventType::RoomEncryption)
            .await
            .and_then(|c| texte(Some(&c), "algorithm"));
        let chiffre = algorithme.as_deref() == Some(ALGORITHME_MEGOLM)
            || Box::pin(salon.latest_encryption_state())
                .await
                .map(|etat| etat.is_encrypted())
                .unwrap_or(false);
        Ok(EtatTranscription {
            parent: lien.as_ref().and_then(|c| texte(Some(c), "parent")),
            session: lien.as_ref().and_then(|c| texte(Some(c), "session")),
            visibilite,
            regle_acces,
            chiffre,
        })
    }

    /// Known membership of an account in a joined room (`join`, `invite`,
    /// `leave`, `ban`…). `None` when the account or the room is unknown, never
    /// a blocking error for the caller.
    pub async fn adhesion_dans(&self, salon: &str, id: &str) -> Resultat<Option<String>> {
        let Ok(id) = UserId::parse(id) else {
            return Ok(None);
        };
        let salon = self.salon(salon).await?;
        Ok(salon
            .get_member_no_sync(&id)
            .await
            .ok()
            .flatten()
            .map(|membre| membre.membership().as_str().to_owned()))
    }

    /// Leaves, then forgets the room. A `leave` already done (or refused) does
    /// not prevent forgetting it locally.
    pub async fn oublier_salon(&self, salon: &str) -> Resultat<()> {
        let room = self.salon(salon).await?;
        if matches!(room.state(), RoomState::Joined | RoomState::Invited) {
            if let Err(error) = Box::pin(room.leave()).await {
                log::warn!("[Sion][matrix] leave {salon} : {error}");
            }
        }
        if let Err(error) = Box::pin(room.forget()).await {
            log::warn!("[Sion][matrix] forget {salon} : {error}");
        }
        Ok(())
    }

    /// Idempotent invitation of a latecomer: already a member or already
    /// invited returns `false` without an error. A server refusal is returned.
    pub async fn inviter_si_absent(&self, salon: &str, id: &str) -> Resultat<bool> {
        let cible = UserId::parse(id).map_err(|e| Erreur::Autre(e.to_string()))?;
        let room = self.salon(salon).await?;
        if let Ok(Some(membre)) = room.get_member_no_sync(&cible).await {
            if matches!(
                membre.membership(),
                matrix_sdk::ruma::events::room::member::MembershipState::Join
                    | matrix_sdk::ruma::events::room::member::MembershipState::Invite
            ) {
                return Ok(false);
            }
        }
        match Box::pin(room.invite_user_by_id(&cible)).await {
            Ok(()) => Ok(true),
            Err(error) => {
                // Race between two answerers: "already in the room" or "already
                // invited" is an idempotent success.
                let texte = error.to_string().to_lowercase();
                if texte.contains("already") {
                    Ok(false)
                } else {
                    Err(Erreur::Matrix(error))
                }
            }
        }
    }

    /// Content events of a session room, in the order of the thread, redacted
    /// ones included (`supprime`), to build the deletion queue. `m.room.create`
    /// is never listed.
    pub async fn evenements_suppression(&self, salon: &str) -> Resultat<Vec<EvenementSuppression>> {
        let room = self.salon(salon).await?;
        let bruts = messages_filtres(&room, &TYPES_CONTENU).await?;
        Ok(bruts
            .into_iter()
            .filter(|e| e.type_ != "m.room.create" && !e.id.is_empty())
            .map(|e| EvenementSuppression {
                id: e.id,
                type_: e.type_,
                sender: e.expediteur,
                supprime: e.supprime,
            })
            .collect())
    }

    /// Level of the current account in the room (`power_levels.for_user`).
    /// `i64::MAX` for an infinite power, like `gestion::en_nombre`.
    pub async fn mon_pouvoir(&self, salon: &str) -> Resultat<i64> {
        let client = self.client().await.ok_or(Erreur::PasDeSession)?;
        let moi = client.user_id().ok_or(Erreur::PasDeSession)?.to_owned();
        let room = self.salon(salon).await?;
        let pouvoirs = room.power_levels().await.map_err(matrix_sdk::Error::from)?;
        Ok(match pouvoirs.for_user(&moi) {
            UserPowerLevel::Int(niveau) => niveau.into(),
            _ => i64::MAX,
        })
    }

    /// Members still joined to the room, except this account: to be kicked
    /// after a complete deletion.
    pub async fn membres_a_expulser(&self, salon: &str) -> Resultat<Vec<String>> {
        let client = self.client().await.ok_or(Erreur::PasDeSession)?;
        let moi = client.user_id().ok_or(Erreur::PasDeSession)?.to_string();
        let room = self.salon(salon).await?;
        let mut membres: Vec<String> = room
            .members_no_sync(RoomMemberships::JOIN)
            .await
            .unwrap_or_default()
            .iter()
            .map(|membre| membre.user_id().to_string())
            .filter(|id| id != &moi)
            .collect();
        membres.sort();
        Ok(membres)
    }

    /// Redacts an event and classifies the outcome instead of propagating it:
    /// the resumption must tell 404, 403, 429 and passing failures apart.
    pub async fn rediger_un(&self, salon: &str, cible: &str) -> Resultat<IssueRedaction> {
        let cible = EventId::parse(cible)
            .map_err(|e| Erreur::Autre(format!("identifiant d'événement invalide {cible} : {e}")))?;
        let room = self.salon(salon).await?;
        match Box::pin(room.redact(&cible, None, None)).await {
            Ok(_) => Ok(IssueRedaction::Reussi),
            Err(error) => Ok(classer_erreur_redaction(&matrix_sdk::Error::from(error))),
        }
    }

    /// Sets the tombstone `com.sion.transcript.deleted` (state, empty key).
    pub async fn marquer_session_supprimee(&self, salon: &str, contenu: Value) -> Resultat<()> {
        let room = self.salon(salon).await?;
        Box::pin(room.send_state_event_raw(TYPE_SUPPRIME, "", contenu).into_future()).await?;
        Ok(())
    }

    /// Kicks a member; a moderator at 50 cannot touch whoever started the
    /// session, and the error of the server is returned to the caller.
    pub async fn expulser_de(&self, salon: &str, id: &str, raison: &str) -> Resultat<()> {
        let cible = UserId::parse(id).map_err(|e| Erreur::Autre(e.to_string()))?;
        let room = self.salon(salon).await?;
        Box::pin(room.kick_user(&cible, Some(raison))).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests_suppression {
    use super::*;

    #[test]
    fn classement_des_issues_de_redaction() {
        assert_eq!(classer_redaction(200, None), IssueRedaction::Reussi);
        assert_eq!(classer_redaction(204, None), IssueRedaction::Reussi);
        assert_eq!(classer_redaction(404, None), IssueRedaction::DejaAbsent);
        assert_eq!(classer_redaction(403, None), IssueRedaction::Interdit);
        assert_eq!(classer_redaction(400, None), IssueRedaction::Interdit);
        assert_eq!(classer_redaction(429, Some(1500)), IssueRedaction::Limite(1500));
        assert_eq!(classer_redaction(429, None), IssueRedaction::Limite(0));
        assert!(matches!(classer_redaction(502, None), IssueRedaction::Temporaire(_)));
    }

    #[test]
    fn le_create_et_l_etat_ne_sont_jamais_dans_les_types_de_contenu() {
        assert!(!TYPES_CONTENU.contains(&"m.room.create"));
        assert!(!TYPES_CONTENU.contains(&TYPE_SUPPRIME));
        for type_ in [
            "com.sion.transcript",
            "com.sion.transcript.summary",
            "com.sion.transcript.session",
            "m.room.message",
        ] {
            assert!(TYPES_CONTENU.contains(&type_), "{type_}");
        }
    }

    #[test]
    fn le_tombstone_porte_deleted_at_by_et_v() {
        assert_eq!(
            marqueur_suppression("@alice:serveur", 1763817000000),
            json!({"deleted_at": 1763817000000_i64, "by": "@alice:serveur", "v": 1})
        );
    }
}
