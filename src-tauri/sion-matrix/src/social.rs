//! Between members: typing notices, "seen by", reports, ignored accounts and
//! profile banner (MSC4427).
use std::future::IntoFuture;

use matrix_sdk::ruma::events::ignored_user_list::IgnoredUserListEventContent;
use matrix_sdk::ruma::events::room::member::MembershipState;
use matrix_sdk::ruma::profile::{ProfileFieldName, ProfileFieldValue};
use matrix_sdk::ruma::{EventId, OwnedUserId, UserId};
use matrix_sdk::Client;
use tokio::sync::broadcast;

use crate::coeur::CoeurMatrix;
use crate::fil::{Frappe, LecturesSalon};
use crate::messages::SourceMedia;
use crate::{Erreur, Resultat};

/// Profile field of the banner: unstable prefix of MSC4427, also read under its
/// stable name.
pub(crate) const CHAMP_BANNIERE: &str = "chat.commet.profile_banner";
const CHAMP_BANNIERE_STABLE: &str = "m.banner_url";

/// Ignores (or no longer ignores), then waits up to 5 s for the sync to bring
/// back the modified list: `ignores()` reads the local copy, and the menu
/// opened right after must already show the new state. Without a sync, the
/// request is still made; only the local copy comes later.
async fn changer_ignore(client: &Client, cible: &UserId, ignorer: bool) -> Resultat<()> {
    let mut changements = client.subscribe_to_ignore_user_list_changes();
    if ignorer {
        Box::pin(client.account().ignore_user(cible)).await?;
    } else {
        Box::pin(client.account().unignore_user(cible)).await?;
    }
    let voulu = |liste: &[OwnedUserId]| liste.iter().any(|u| u == cible) == ignorer;
    let attente = async {
        if voulu(&changements.get()) {
            return;
        }
        while let Some(liste) = changements.next().await {
            if voulu(&liste) {
                return;
            }
        }
    };
    let _ = tokio::time::timeout(std::time::Duration::from_secs(5), attente).await;
    Ok(())
}

fn utilisateur(id: &str) -> Resultat<&UserId> {
    <&UserId>::try_from(id).map_err(|e| Erreur::Autre(format!("identifiant invalide {id} : {e}")))
}

/// `mxc://` address of the banner in a profile (unstable name first).
pub(crate) fn banniere_du_profil(profil: &serde_json::Value) -> Option<&str> {
    [CHAMP_BANNIERE, CHAMP_BANNIERE_STABLE]
        .iter()
        .find_map(|champ| profil.get(champ).and_then(|v| v.as_str()))
        .filter(|u| u.starts_with("mxc://"))
}

impl CoeurMatrix {
    /// Who is typing, room by room (except this account and the ignored ones).
    pub fn frappes(&self) -> broadcast::Receiver<Frappe> {
        self.fils().abonner_frappes()
    }

    /// "Seen by", room by room, published again when it changes.
    pub fn lectures(&self) -> broadcast::Receiver<LecturesSalon> {
        self.fils().abonner_lectures()
    }

    pub fn lectures_actuelles(&self) -> Vec<LecturesSalon> {
        self.fils().toutes_lectures()
    }

    /// Tells the server where to send the push notifications of this device: an
    /// HTTP pusher to the Matrix gateway of ntfy (`passerelle`), the ntfy topic
    /// being the key (`cle`). Format `event_id_only`: neither text nor sender
    /// leaves the server. Replaces a pusher with the same key, and removes
    /// those this same device (`nom_appareil`) had declared under another key:
    /// an old topic must no longer receive anything.
    pub async fn enregistrer_pusher(&self, passerelle: &str, cle: &str, app_id: &str, nom_appareil: &str) -> Resultat<()> {
        use matrix_sdk::ruma::api::client::push::{get_pushers, Pusher, PusherIds, PusherInit, PusherKind};
        use matrix_sdk::ruma::push::{HttpPusherData, PushFormat};
        let client = self.client().await.ok_or(Erreur::PasDeSession)?;
        let mut donnees = HttpPusherData::new(passerelle.to_owned());
        donnees.format = Some(PushFormat::EventIdOnly);
        let pusher: Pusher = PusherInit {
            ids: PusherIds::new(cle.to_owned(), app_id.to_owned()),
            kind: PusherKind::Http(donnees),
            app_display_name: "Sion Client".to_owned(),
            device_display_name: nom_appareil.to_owned(),
            profile_tag: None,
            lang: "fr".to_owned(),
        }
        .into();
        Box::pin(client.pusher().set(pusher, false)).await?;

        // Cleaning afterwards: the new pusher is in place, a failure here only
        // costs an abandoned topic that still receives.
        let anciens = match Box::pin(client.send(get_pushers::v3::Request::new()).into_future()).await {
            Ok(r) => r.pushers,
            Err(e) => {
                log::warn!("[Sion][push] liste des pushers indisponible : {e}");
                return Ok(());
            }
        };
        for p in anciens {
            if p.ids.app_id != app_id || p.device_display_name != nom_appareil || p.ids.pushkey == cle {
                continue;
            }
            match Box::pin(client.pusher().delete(p.ids)).await {
                Ok(()) => log::info!("[Sion][push] ancien pusher de cet appareil retiré"),
                Err(e) => log::warn!("[Sion][push] ancien pusher non retiré : {e}"),
            }
        }
        Ok(())
    }

    /// Removes the pusher of this device (signing out).
    pub async fn retirer_pusher(&self, cle: &str, app_id: &str) -> Resultat<()> {
        use matrix_sdk::ruma::api::client::push::PusherIds;
        let client = self.client().await.ok_or(Erreur::PasDeSession)?;
        Box::pin(client.pusher().delete(PusherIds::new(cle.to_owned(), app_id.to_owned()))).await?;
        Ok(())
    }

    /// Tells whether this account is typing: matrix-sdk only sends the server a
    /// change, or a reminder every 3 s.
    pub async fn ecrire(&self, salon: &str, actif: bool) -> Resultat<()> {
        let salon = self.salon(salon).await?;
        Box::pin(salon.typing_notice(actif)).await?;
        Ok(())
    }

    /// Reports a message to the server administrators (Continuwuity relays
    /// reports to its administration room).
    pub async fn signaler(&self, salon: &str, evenement: &str, raison: Option<String>) -> Resultat<()> {
        let salon = self.salon(salon).await?;
        let evenement = EventId::parse(evenement).map_err(|e| Erreur::Autre(e.to_string()))?;
        let raison = raison.map(|r| r.trim().to_owned()).filter(|r| !r.is_empty());
        Box::pin(salon.report_content(evenement, raison)).await?;
        Ok(())
    }

    /// Ignores an account: its messages, typing notices and invitations no
    /// longer arrive. matrix-sdk then empties the message caches, which the
    /// threads load again at once.
    pub async fn ignorer(&self, id: &str) -> Resultat<()> {
        let client = self.client().await.ok_or(Erreur::PasDeSession)?;
        changer_ignore(&client, utilisateur(id)?, true).await
    }

    pub async fn ne_plus_ignorer(&self, id: &str) -> Resultat<()> {
        let client = self.client().await.ok_or(Erreur::PasDeSession)?;
        changer_ignore(&client, utilisateur(id)?, false).await
    }

    /// Ignored accounts, read from the local copy kept by the sync (the one
    /// matrix-sdk itself starts from). No request: reading it on the server at
    /// each menu gave a 404, logged as an ERROR by the SDK, as long as nobody
    /// had ever been ignored.
    pub async fn ignores(&self) -> Resultat<Vec<String>> {
        let client = self.client().await.ok_or(Erreur::PasDeSession)?;
        let contenu = Box::pin(client.account().account_data::<IgnoredUserListEventContent>()).await?;
        let mut liste: Vec<String> = match contenu {
            Some(brut) => brut.deserialize()?.ignored_users.into_keys().map(|u| u.to_string()).collect(),
            None => Vec::new(),
        };
        liste.sort();
        Ok(liste)
    }

    /// Joined rooms where the other account is too (computed locally: the
    /// member state is already synchronised, no request).
    pub async fn salons_en_commun(&self, id: &str) -> Resultat<Vec<String>> {
        let client = self.client().await.ok_or(Erreur::PasDeSession)?;
        let cible = utilisateur(id)?;
        let mut liste = Vec::new();
        for salon in client.joined_rooms() {
            if let Ok(Some(m)) = salon.get_member_no_sync(cible).await {
                if *m.membership() == MembershipState::Join {
                    liste.push(salon.room_id().to_string());
                }
            }
        }
        Ok(liste)
    }

    /// Banner of an account, as a `sion-media` URL (original picture).
    pub async fn banniere(&self, id: &str) -> Resultat<Option<String>> {
        let client = self.client().await.ok_or(Erreur::PasDeSession)?;
        let profil = Box::pin(client.account().fetch_user_profile_of(utilisateur(id)?)).await?;
        let json = serde_json::json!({
            CHAMP_BANNIERE: profil.data.get(CHAMP_BANNIERE),
            CHAMP_BANNIERE_STABLE: profil.data.get(CHAMP_BANNIERE_STABLE),
        });
        Ok(banniere_du_profil(&json).and_then(|mxc| self.medias().url(&SourceMedia::Mxc(mxc.to_owned()), false)))
    }

    /// Banner of this account: uploaded, then set in the profile; `None`
    /// removes it.
    pub async fn changer_banniere(&self, image: Option<(Vec<u8>, String)>) -> Resultat<Option<String>> {
        let client = self.client().await.ok_or(Erreur::PasDeSession)?;
        let Some((octets, mime)) = image else {
            Box::pin(client.account().delete_profile_field(ProfileFieldName::from(CHAMP_BANNIERE))).await?;
            return Ok(None);
        };
        let type_: mime::Mime = mime.parse().unwrap_or(mime::APPLICATION_OCTET_STREAM);
        let reponse = Box::pin(client.media().upload(&type_, octets, None).into_future()).await?;
        let mxc = reponse.content_uri.to_string();
        let valeur = ProfileFieldValue::new(CHAMP_BANNIERE, serde_json::Value::String(mxc.clone()))?;
        Box::pin(client.account().set_profile_field(valeur)).await?;
        Ok(self.medias().url(&SourceMedia::Mxc(mxc), false))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn la_banniere_est_lue_sous_son_nom_instable_puis_stable() {
        assert_eq!(banniere_du_profil(&json!({ CHAMP_BANNIERE: "mxc://a/b" })), Some("mxc://a/b"));
        assert_eq!(banniere_du_profil(&json!({ "m.banner_url": "mxc://a/c" })), Some("mxc://a/c"));
        assert_eq!(
            banniere_du_profil(&json!({ CHAMP_BANNIERE: "mxc://a/b", "m.banner_url": "mxc://a/c" })),
            Some("mxc://a/b")
        );
    }

    #[test]
    fn une_banniere_hors_mxc_est_refusee() {
        // MSC4427: only `mxc://`, never an arbitrary web address.
        assert_eq!(banniere_du_profil(&json!({ CHAMP_BANNIERE: "https://exemple.org/pistage.png" })), None);
        assert_eq!(banniere_du_profil(&json!({ "displayname": "x" })), None);
    }
}
