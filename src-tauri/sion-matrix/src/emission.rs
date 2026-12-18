//! Envoi (tranche T3) : les contenus de `envoi.rs`, envoyés par matrix-sdk.
//!
//! Tout part par `send_raw` : le JSON est exactement celui du moteur JS, et
//! matrix-sdk le chiffre d'office dans un salon chiffré. Le message revient
//! ensuite par la synchro, dans le fil du salon. Chaque envoi rend
//! l'identifiant serveur de l'événement. Les textes et réponses peuvent
//! recevoir la transaction de l'écho local de l'interface : la synchro la
//! restitue pour remplacer cet écho, même si elle arrive avant l'accusé.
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

/// Membres rejoints (`getJoinedMembers`), nommés d'après TOUT l'état du salon.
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
    /// Message texte, avec mentions (`sendTextMessage`).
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

    /// Réponse à un message (`sendReply`). Visant un message d'un fil, ou le
    /// départ d'un fil, elle part dans ce fil (`m.thread`) : Element et les
    /// autres clients à fils la retrouvent au bon endroit.
    pub async fn repondre(&self, salon: &str, cible: &str, corps: &str) -> Resultat<String> {
        self.repondre_transaction(salon, cible, corps, None).await
    }

    pub async fn repondre_transaction(&self, salon: &str, cible: &str, corps: &str, transaction: Option<&str>) -> Resultat<String> {
        let cible = id_evenement(cible)?;
        let salon = self.salon(salon).await?;
        let membres = if corps.contains('@') { membres_rejoints(&salon).await } else { Vec::new() };
        // En boîte comme les autres futurs profonds de matrix-sdk (lib.rs) :
        // sans elle, rustc 1.98 ne calcule plus la taille de `matrix_repondre`.
        let contenu = match Box::pin(crate::fil::racine_de_reponse(&salon, &cible)).await {
            Some(racine) => {
                log::info!("[Sion][envoi] réponse dans le fil {racine} salon={}", salon.room_id());
                envoi::reponse_fil(&racine, cible.as_str(), corps, false, &membres)
            }
            None => envoi::reponse(cible.as_str(), corps, &membres),
        };
        envoyer_transaction(&salon, "m.room.message", contenu, transaction).await
    }

    /// Message envoyé au fil lancé par `racine`, sans viser de réponse :
    /// saisie du panneau de fil, ou nouveau fil sur un message ordinaire.
    /// Une `racine` qui est elle-même dans un fil renvoie au départ de ce fil.
    /// Le dernier message du fil est cité en repli (`is_falling_back`) pour
    /// les clients sans fils.
    pub async fn envoyer_dans_fil_transaction(&self, salon: &str, racine: &str, corps: &str, transaction: Option<&str>) -> Resultat<String> {
        let racine = id_evenement(racine)?;
        let salon = self.salon(salon).await?;
        let membres = if corps.contains('@') { membres_rejoints(&salon).await } else { Vec::new() };
        let (racine, cible) = fil_et_repli(&salon, &racine).await;
        log::info!("[Sion][envoi] message au fil {racine} salon={}", salon.room_id());
        let contenu = envoi::reponse_fil(&racine, &cible, corps, true, &membres);
        envoyer_transaction(&salon, "m.room.message", contenu, transaction).await
    }

    /// Fichier envoyé au fil lancé par `racine` (mêmes règles que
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

    /// Édition d'un message (`editMessage`) — chiffrée dans un salon chiffré.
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

    /// Suppression (`redactMessage`) : message, réaction, vote…
    pub async fn supprimer(&self, salon: &str, cible: &str) -> Resultat<()> {
        let cible = id_evenement(cible)?;
        let salon = self.salon(salon).await?;
        Box::pin(salon.redact(&cible, None, None)).await.map_err(matrix_sdk::Error::from)?;
        Ok(())
    }

    /// Réaction (`sendReaction`). La retirer = supprimer l'événement de
    /// réaction (identifiant fourni par le fil, `reactions[].eventIds`).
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

    /// Sondage (`createPoll`) ; `fin` : échéance en ms depuis l'epoch.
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

    /// Vote (`votePoll`) ; remplace le vote précédent, vide = retrait.
    pub async fn voter(&self, salon: &str, sondage: &str, reponses: &[String]) -> Resultat<String> {
        let sondage = id_evenement(sondage)?;
        let salon = self.salon(salon).await?;
        envoyer(&salon, "m.poll.response", envoi::vote(sondage.as_str(), reponses)).await
    }

    /// Clôture d'un sondage (`endPoll`).
    pub async fn clore_sondage(&self, salon: &str, sondage: &str) -> Resultat<String> {
        let sondage = id_evenement(sondage)?;
        let salon = self.salon(salon).await?;
        envoyer(&salon, "m.poll.end", envoi::fin_sondage(sondage.as_str())).await
    }

    /// Épingle un message, ou le désépingle s'il l'était (`pinMessage`).
    pub async fn epingler(&self, salon: &str, cible: &str) -> Resultat<()> {
        let cible = id_evenement(cible)?;
        let salon = self.salon(salon).await?;
        let actuels: Vec<String> = salon.pinned_event_ids().unwrap_or_default().iter().map(|e| e.to_string()).collect();
        let contenu = envoi::epinglage(&actuels, cible.as_str());
        Box::pin(salon.send_state_event_raw("m.room.pinned_events", "", contenu).into_future()).await?;
        Ok(())
    }

    /// Fichier (`sendFileMessage`) : téléversé chiffré si le salon l'est.
    /// La vidéo arrive déjà préparée (WebM) par l'appelant, avec ses
    /// dimensions et sa durée.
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

    /// GIF choisi dans le sélecteur (`sendImageUrl`) : téléchargé puis
    /// téléversé, corps « GIF ».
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

    /// Taille maximale d'un envoi annoncée par le serveur (`getMaxUploadSize`).
    pub async fn taille_max_envoi(&self) -> Resultat<u64> {
        let client = self.client().await.ok_or(Erreur::PasDeSession)?;
        Ok(u64::from(Box::pin(client.load_or_fetch_max_upload_size()).await?))
    }
}

/// Départ du fil où va un envoi visant `racine` (le départ de son fil si
/// c'est une réponse de fil), et la dernière réponse à citer en repli.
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
            // L'aperçu est facultatif : son échec ne fait pas perdre l'envoi.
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
