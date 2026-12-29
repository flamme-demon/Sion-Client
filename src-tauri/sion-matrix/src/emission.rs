//! Sending: the contents of `envoi.rs`, sent by matrix-sdk.
//!
//! Everything goes through `send_raw`: matrix-sdk encrypts the JSON by itself
//! in an encrypted room. The message then comes back through the sync, in the
//! thread of the room. Each send returns the server identifier of the event.
//! Texts and replies can take the transaction of the local echo of the
//! interface: the sync gives it back to replace that echo, even when it arrives
//! before the acknowledgement.
use std::future::IntoFuture;
use std::io::Cursor;

use matrix_sdk::ruma::events::room::member::MembershipState;
use matrix_sdk::ruma::{EventId, OwnedEventId, OwnedTransactionId};
use matrix_sdk::{Room, RoomMemberships};
use serde_json::Value;

use crate::coeur::CoeurMatrix;
use crate::envoi::{self, InfosMedia, Membre, Televerse};
use crate::{membres, Erreur, Resultat};

fn id_evenement(id: &str) -> Resultat<OwnedEventId> {
    EventId::parse(id).map_err(|e| Erreur::Autre(format!("identifiant d'événement invalide {id} : {e}")))
}

/// Joined members, named after the WHOLE state of the room.
async fn membres_rejoints(salon: &Room) -> Vec<Membre> {
    let tous = salon.members(RoomMemberships::all()).await.unwrap_or_default();
    let mut noms = membres::noms_du_salon(&tous);
    tous.iter()
        .filter(|m| m.membership() == &MembershipState::Join)
        .filter_map(|m| {
            let id = m.user_id().to_string();
            noms.remove(&id).map(|nom| Membre { id, nom })
        })
        .collect()
}

async fn envoyer(salon: &Room, type_: &str, contenu: Value) -> Resultat<String> {
    envoyer_transaction(salon, type_, contenu, None).await
}

async fn envoyer_transaction(salon: &Room, type_: &str, contenu: Value, transaction: Option<&str>) -> Resultat<String> {
    let mut requete = salon.send_raw(type_, contenu);
    if let Some(transaction) = transaction {
        requete = requete.with_transaction_id(&OwnedTransactionId::from(transaction));
    }
    let resultat = Box::pin(requete.into_future()).await?;
    Ok(resultat.response.event_id.to_string())
}

impl CoeurMatrix {
    /// Text message, with mentions.
    pub async fn envoyer_texte(&self, salon: &str, corps: &str) -> Resultat<String> {
        self.envoyer_texte_transaction(salon, corps, None).await
    }

    pub async fn envoyer_texte_transaction(&self, salon: &str, corps: &str, transaction: Option<&str>) -> Resultat<String> {
        let debut = std::time::Instant::now();
        let salon = self.salon(salon).await?;
        let membres = if corps.contains('@') { membres_rejoints(&salon).await } else { Vec::new() };
        let preparation_ms = debut.elapsed().as_millis();
        let contenu = envoi::texte(corps, &membres);
        let resultat = envoyer_transaction(&salon, "m.room.message", contenu, transaction).await;
        log::info!("[Sion][envoi] texte salon={} préparation={} ms total={} ms succès={}", salon.room_id(), preparation_ms, debut.elapsed().as_millis(), resultat.is_ok());
        resultat
    }

    pub async fn repondre_transaction(&self, salon: &str, cible: &str, corps: &str, transaction: Option<&str>) -> Resultat<String> {
        let cible = id_evenement(cible)?;
        let salon = self.salon(salon).await?;
        let membres = if corps.contains('@') { membres_rejoints(&salon).await } else { Vec::new() };
        // Boxed like the other deep futures of matrix-sdk (lib.rs): otherwise
        // rustc 1.98 can no longer compute the size of `matrix_repondre`.
        let contenu = match Box::pin(crate::fil::racine_de_reponse(&salon, &cible)).await {
            Some(racine) => {
                log::info!("[Sion][envoi] réponse dans le fil {racine} salon={}", salon.room_id());
                envoi::reponse_fil(&racine, cible.as_str(), corps, false, &membres)
            }
            None => envoi::reponse(cible.as_str(), corps, &membres),
        };
        envoyer_transaction(&salon, "m.room.message", contenu, transaction).await
    }

    /// Message sent to the thread started by `racine`, without a target reply:
    /// input of the thread panel, or new thread on an ordinary message. A
    /// `racine` that is itself in a thread leads back to the start of that
    /// thread. The last message of the thread is quoted as a fallback
    /// (`is_falling_back`) for clients without threads.
    pub async fn envoyer_dans_fil_transaction(&self, salon: &str, racine: &str, corps: &str, transaction: Option<&str>) -> Resultat<String> {
        let racine = id_evenement(racine)?;
        let salon = self.salon(salon).await?;
        let membres = if corps.contains('@') { membres_rejoints(&salon).await } else { Vec::new() };
        let (racine, cible) = fil_et_repli(&salon, &racine).await;
        log::info!("[Sion][envoi] message au fil {racine} salon={}", salon.room_id());
        let contenu = envoi::reponse_fil(&racine, &cible, corps, true, &membres);
        envoyer_transaction(&salon, "m.room.message", contenu, transaction).await
    }

    /// File sent to the thread started by `racine` (same rules as
    /// [`Self::envoyer_dans_fil_transaction`]).
    #[allow(clippy::too_many_arguments)]
    pub async fn envoyer_fichier_dans_fil_transaction(
        &self, salon: &str, racine: &str, octets: Vec<u8>, nom: &str, mime: &str,
        infos: InfosMedia, transaction: Option<&str>,
    ) -> Resultat<String> {
        let racine = id_evenement(racine)?;
        let salon = self.salon(salon).await?;
        let (racine, cible) = fil_et_repli(&salon, &racine).await;
        let contenu = televerser(&salon, octets, nom, mime, &infos).await?;
        let Value::Object(mut contenu) = contenu else {
            return Err(Erreur::Autre("contenu de fichier inattendu".into()));
        };
        envoi::lier_au_fil(&mut contenu, &racine, &cible, true);
        log::info!("[Sion][envoi] fichier au fil {racine} salon={}", salon.room_id());
        envoyer_transaction(&salon, "m.room.message", Value::Object(contenu), transaction).await
    }

    /// Edits a message, encrypted in an encrypted room.
    pub async fn editer(&self, salon: &str, cible: &str, texte: &str) -> Resultat<String> {
        // Keep the SDK's deeply nested future layout inside the Matrix crate.
        Box::pin(self.editer_(salon, cible, texte)).await
    }

    async fn editer_(&self, salon: &str, cible: &str, texte: &str) -> Resultat<String> {
        let cible = id_evenement(cible)?;
        let salon = self.salon(salon).await?;
        let evenement = salon.load_or_fetch_event(&cible, None).await?;
        let original = crate::fil::brut(&evenement)
            .filter(|ev| ev.type_ == "m.room.message" && !ev.echec_dechiffrement && !ev.supprime)
            .ok_or_else(|| Erreur::Autre("Message original indisponible ou indéchiffrable".into()))?;
        let contenu = envoi::edition(cible.as_str(), texte, &original.contenu).map_err(Erreur::Autre)?;
        envoyer(&salon, "m.room.message", contenu).await
    }

    /// Deletes a message, reaction, vote…
    pub async fn supprimer(&self, salon: &str, cible: &str) -> Resultat<()> {
        let cible = id_evenement(cible)?;
        let salon = self.salon(salon).await?;
        Box::pin(salon.redact(&cible, None, None)).await.map_err(matrix_sdk::Error::from)?;
        Ok(())
    }

    /// Reaction. Removing it = deleting the reaction event (identifier given by
    /// the thread, `reactions[].eventIds`).
    pub async fn reagir(&self, salon: &str, cible: &str, cle: &str) -> Resultat<String> {
        let cible = id_evenement(cible)?;
        let salon = self.salon(salon).await?;
        envoyer(&salon, "m.reaction", envoi::reaction(cible.as_str(), cle)).await
    }

    /// « Poke » (`sendPoke`).
    pub async fn poker(&self, salon: &str) -> Resultat<String> {
        let salon = self.salon(salon).await?;
        envoyer(&salon, "m.room.message", envoi::poke()).await
    }

    /// Poll; `fin`: deadline in ms since the epoch.
    pub async fn creer_sondage(
        &self,
        salon: &str,
        question: &str,
        options: &[String],
        secret: bool,
        max: u32,
        fin: Option<i64>,
    ) -> Resultat<String> {
        let salon = self.salon(salon).await?;
        let maintenant = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        let contenu = envoi::sondage(question, options, secret, max.max(1), fin, maintenant);
        envoyer(&salon, "m.poll.start", contenu).await
    }

    /// Vote; replaces the previous one, empty = withdrawn.
    pub async fn voter(&self, salon: &str, sondage: &str, reponses: &[String]) -> Resultat<String> {
        let sondage = id_evenement(sondage)?;
        let salon = self.salon(salon).await?;
        envoyer(&salon, "m.poll.response", envoi::vote(sondage.as_str(), reponses)).await
    }

    /// Closes a poll.
    pub async fn clore_sondage(&self, salon: &str, sondage: &str) -> Resultat<String> {
        let sondage = id_evenement(sondage)?;
        let salon = self.salon(salon).await?;
        envoyer(&salon, "m.poll.end", envoi::fin_sondage(sondage.as_str())).await
    }

    /// Pins a message, or unpins it when it was pinned.
    pub async fn epingler(&self, salon: &str, cible: &str) -> Resultat<()> {
        let cible = id_evenement(cible)?;
        let salon = self.salon(salon).await?;
        let actuels: Vec<String> = salon.pinned_event_ids().unwrap_or_default().iter().map(|e| e.to_string()).collect();
        let contenu = envoi::epinglage(&actuels, cible.as_str());
        Box::pin(salon.send_state_event_raw("m.room.pinned_events", "", contenu).into_future()).await?;
        Ok(())
    }

    /// File: uploaded encrypted when the room is. Videos arrive already
    /// prepared (WebM) by the caller, with their size and duration.
    pub async fn envoyer_fichier(
        &self,
        salon: &str,
        octets: Vec<u8>,
        nom: &str,
        mime: &str,
        infos: InfosMedia,
    ) -> Resultat<String> {
        self.envoyer_fichier_transaction(salon, octets, nom, mime, infos, None).await
    }

    /// A stable transaction keeps an acknowledged file from appearing twice
    /// when a client retries after a lost response or restarts its draft.
    pub async fn envoyer_fichier_transaction(
        &self, salon: &str, octets: Vec<u8>, nom: &str, mime: &str,
        infos: InfosMedia, transaction: Option<&str>,
    ) -> Resultat<String> {
        let salon = self.salon(salon).await?;
        let contenu = televerser(&salon, octets, nom, mime, &infos).await?;
        envoyer_transaction(&salon, "m.room.message", contenu, transaction).await
    }

    /// GIF chosen in the picker: downloaded then uploaded, with "GIF" as its
    /// body.
    pub async fn envoyer_image_url(&self, salon: &str, url: &str) -> Resultat<String> {
        let salon = self.salon(salon).await?;
        let reponse = matrix_sdk::reqwest::get(url).await.map_err(|e| Erreur::Autre(e.to_string()))?;
        if !reponse.status().is_success() {
            return Err(Erreur::Autre(format!("image introuvable ({})", reponse.status())));
        }
        let octets = reponse.bytes().await.map_err(|e| Erreur::Autre(e.to_string()))?.to_vec();
        let contenu = televerser(&salon, octets, "GIF", "image/gif", &InfosMedia::default()).await?;
        envoyer(&salon, "m.room.message", contenu).await
    }

    /// Largest upload announced by the server.
    pub async fn taille_max_envoi(&self) -> Resultat<u64> {
        let client = self.client().await.ok_or(Erreur::PasDeSession)?;
        Ok(u64::from(Box::pin(client.load_or_fetch_max_upload_size()).await?))
    }
}

/// Start of the thread a message for `racine` goes to (the start of its thread
/// when it is a thread reply), and the last reply to quote as a fallback.
async fn fil_et_repli(salon: &Room, racine: &EventId) -> (String, String) {
    let racine = Box::pin(crate::fil::racine_de_reponse(salon, racine)).await.unwrap_or_else(|| racine.to_string());
    let cible = crate::fil::cible_de_repli(salon, &racine).await;
    (racine, cible)
}

async fn televerser(salon: &Room, octets: Vec<u8>, corps: &str, mime: &str, infos: &InfosMedia) -> Resultat<Value> {
    let client = salon.client();
    let taille = octets.len() as u64;
    let chiffre = Box::pin(salon.latest_encryption_state()).await?.is_encrypted();
    let source = televerser_octets(&client, octets, mime, chiffre).await?;
    let mut contenu = envoi::fichier(corps, mime, taille, source, infos);
    if let Some(miniature) = infos.miniature.as_ref().filter(|m| !m.octets.is_empty()) {
        match televerser_octets(&client, miniature.octets.clone(), "image/jpeg", chiffre).await {
            Ok(source) => envoi::avec_miniature(&mut contenu, source, miniature),
            // The preview is optional: its failure does not lose the message.
            Err(e) => log::debug!("[Sion][envoi] miniature indisponible : {e}"),
        }
    }
    Ok(contenu)
}

async fn televerser_octets(client: &matrix_sdk::Client, octets: Vec<u8>, mime: &str, chiffre: bool) -> Resultat<Televerse> {
    Ok(if chiffre {
        let fichier = Box::pin(client.upload_encrypted_file(&mut Cursor::new(&octets)).into_future()).await?;
        Televerse::Chiffre(serde_json::to_value(fichier)?)
    } else {
        let type_: mime::Mime = mime.parse().unwrap_or(mime::APPLICATION_OCTET_STREAM);
        let reponse = Box::pin(client.media().upload(&type_, octets, None).into_future()).await?;
        Televerse::Clair(reponse.content_uri.to_string())
    })
}
