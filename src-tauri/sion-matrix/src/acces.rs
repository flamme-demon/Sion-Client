//! Accès aux salons et Espaces pas encore rejoints : aperçu avant d'entrer,
//! demande d'accès (`knock`), annuaire public (celui du serveur ou d'un
//! autre serveur Matrix) et publication d'un salon dans l'annuaire.
use matrix_sdk::RoomMemberships;
use matrix_sdk::ruma::api::client::directory::{
    get_public_rooms_filtered, get_room_visibility, set_room_visibility,
};
use matrix_sdk::ruma::api::client::room::Visibility;
use matrix_sdk::ruma::directory::Filter;
use matrix_sdk::ruma::{OwnedRoomOrAliasId, OwnedServerName, RoomId, ServerName};
use serde::Serialize;
use serde_json::Value;

use crate::coeur::CoeurMatrix;
use crate::{Erreur, Resultat};

/// Ce qu'on sait d'un salon avant d'y entrer.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct ApercuAcces {
    pub id: String,
    pub nom: Option<String>,
    pub espace: bool,
    /// `public`, `knock`, `knock_restricted`, `restricted`, `invite`…
    pub regle: String,
    /// `join`, `invite`, `knock`, `leave`, `ban`, ou rien si jamais vu.
    pub adhesion: Option<String>,
}

/// Une personne qui demande à entrer.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct DemandeAcces {
    pub user_id: String,
    pub nom: String,
    pub avatar: Option<String>,
    pub raison: Option<String>,
}

fn reference(adresse: &str) -> Resultat<OwnedRoomOrAliasId> {
    adresse.try_into().map_err(|e: matrix_sdk::ruma::IdParseError| Erreur::Autre(e.to_string()))
}

fn serveurs(via: Vec<String>) -> Resultat<Vec<OwnedServerName>> {
    via.into_iter()
        .map(|s| s.try_into().map_err(|e: matrix_sdk::ruma::IdParseError| Erreur::Autre(e.to_string())))
        .collect()
}

fn adhesion(etat: matrix_sdk::RoomState) -> &'static str {
    match etat {
        matrix_sdk::RoomState::Joined => "join",
        matrix_sdk::RoomState::Invited => "invite",
        matrix_sdk::RoomState::Knocked => "knock",
        matrix_sdk::RoomState::Banned => "ban",
        matrix_sdk::RoomState::Left => "leave",
    }
}

/// Une demande se règle par la règle d'accès : `knock` et
/// `knock_restricted` l'acceptent, les autres non.
pub fn regle_accepte_demande(regle: &str) -> bool {
    matches!(regle, "knock" | "knock_restricted")
}

/// Nom affiché d'une demande : `displayname` de l'adhésion, sinon la partie
/// locale de l'identifiant (`@nom:serveur` → `nom`).
pub fn nom_demande(user_id: &str, affiche: Option<&str>) -> String {
    affiche
        .map(str::trim)
        .filter(|nom| !nom.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| user_id.trim_start_matches('@').split(':').next().unwrap_or(user_id).to_owned())
}

impl CoeurMatrix {
    /// Aperçu d'un salon ou d'un Espace par alias ou ID : type, règle
    /// d'accès et adhésion actuelle, sans le rejoindre.
    pub async fn apercu_acces(&self, adresse: &str, via: Vec<String>) -> Resultat<ApercuAcces> {
        let client = self.client().await.ok_or(Erreur::PasDeSession)?;
        let cible = reference(adresse)?;
        let apercu = Box::pin(client.get_room_preview(&cible, serveurs(via)?)).await?;
        Ok(ApercuAcces {
            id: apercu.room_id.to_string(),
            nom: apercu.name.filter(|nom| !nom.trim().is_empty()),
            espace: apercu.room_type.as_ref().is_some_and(|genre| genre.to_string() == "m.space"),
            regle: apercu.join_rule.as_ref().map_or("invite", |regle| regle.as_str()).to_owned(),
            adhesion: apercu.state.map(|etat| adhesion(etat).to_owned()),
        })
    }

    /// Demande à rejoindre (`knock`) : les modérateurs du salon voient la
    /// demande et l'acceptent par une invitation, ou la refusent.
    pub async fn demander_acces(&self, adresse: &str, via: Vec<String>, raison: Option<&str>) -> Resultat<String> {
        let client = self.client().await.ok_or(Erreur::PasDeSession)?;
        let raison = raison.map(str::trim).filter(|r| !r.is_empty()).map(str::to_owned);
        let salon = Box::pin(client.knock(reference(adresse)?, raison, serveurs(via)?)).await?;
        Ok(salon.room_id().to_string())
    }

    /// Annuaire public d'un serveur (le sien si `serveur` est vide), avec
    /// l'adhésion locale de chaque entrée pour afficher « Ouvrir » ou
    /// « Demande envoyée » au lieu de « Rejoindre ».
    pub async fn annuaire_public(&self, serveur: Option<&str>, terme: Option<&str>) -> Resultat<Value> {
        let client = self.client().await.ok_or(Erreur::PasDeSession)?;
        let mut requete = get_public_rooms_filtered::v3::Request::new();
        requete.limit = Some(100u32.into());
        if let Some(serveur) = serveur.map(str::trim).filter(|s| !s.is_empty()) {
            let nom = ServerName::parse(serveur).map_err(|e| Erreur::Autre(e.to_string()))?;
            requete.server = Some(nom);
        }
        if let Some(terme) = terme.map(str::trim).filter(|t| !t.is_empty()) {
            let mut filtre = Filter::new();
            filtre.generic_search_term = Some(terme.to_owned());
            requete.filter = filtre;
        }
        let reponse = client.send(requete).await.map_err(|e| Erreur::Matrix(e.into()))?;
        let mut entrees = Vec::with_capacity(reponse.chunk.len());
        for salon in reponse.chunk {
            let local = client.get_room(&salon.room_id).map(|r| adhesion(r.state()));
            let mut entree = serde_json::to_value(&salon)?;
            if let Some(local) = local {
                entree["membership"] = Value::from(local);
            }
            entrees.push(entree);
        }
        Ok(Value::Array(entrees))
    }

    /// Le salon est-il listé dans l'annuaire public du serveur ?
    pub async fn visible_annuaire(&self, salon: &str) -> Resultat<bool> {
        let client = self.client().await.ok_or(Erreur::PasDeSession)?;
        let id = RoomId::parse(salon).map_err(|e| Erreur::Autre(e.to_string()))?;
        let reponse = client
            .send(get_room_visibility::v3::Request::new(id))
            .await
            .map_err(|e| Erreur::Matrix(e.into()))?;
        Ok(reponse.visibility == Visibility::Public)
    }

    /// Ajoute ou retire le salon de l'annuaire public du serveur.
    pub async fn publier_annuaire(&self, salon: &str, visible: bool) -> Resultat<()> {
        let client = self.client().await.ok_or(Erreur::PasDeSession)?;
        let id = RoomId::parse(salon).map_err(|e| Erreur::Autre(e.to_string()))?;
        let visibilite = if visible { Visibility::Public } else { Visibility::Private };
        client
            .send(set_room_visibility::v3::Request::new(id, visibilite))
            .await
            .map_err(|e| Erreur::Matrix(e.into()))?;
        Ok(())
    }

    /// Demandes d'accès en attente, avec le message de chacune.
    pub async fn demandes_acces(&self, salon: &str) -> Resultat<Vec<DemandeAcces>> {
        let salon = self.salon(salon).await?;
        let membres = Box::pin(salon.members(RoomMemberships::KNOCK)).await?;
        Ok(membres
            .iter()
            .map(|membre| {
                let user_id = membre.user_id().to_string();
                DemandeAcces {
                    nom: nom_demande(&user_id, membre.display_name()),
                    avatar: membre.avatar_url().map(|url| url.to_string()),
                    raison: membre.event().reason().map(str::to_owned).filter(|r| !r.trim().is_empty()),
                    user_id,
                }
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seules_les_regles_sur_demande_acceptent_une_demande() {
        assert!(regle_accepte_demande("knock"));
        assert!(regle_accepte_demande("knock_restricted"));
        for regle in ["public", "invite", "restricted", "private", ""] {
            assert!(!regle_accepte_demande(regle), "{regle}");
        }
    }

    #[test]
    fn le_nom_d_une_demande_retombe_sur_la_partie_locale() {
        assert_eq!(nom_demande("@lea:sion.test", Some("Léa")), "Léa");
        assert_eq!(nom_demande("@lea:sion.test", Some("   ")), "lea");
        assert_eq!(nom_demande("@lea:sion.test", None), "lea");
    }
}
