//! Cœur Matrix de Sion, bâti sur matrix-rust-sdk.
//!
//! Ce crate ne connaît ni Tauri ni la webview : il possède le client Matrix,
//! ses magasins SQLite chiffrés et la session, et publie un état de connexion
//! observable. L'application lui fournit un [`Coffre`] pour les secrets.
//! Plan et invariants : `docs/plan-matrix-rust-sdk.md`.
// Les futurs de matrix-sdk sont si imbriqués que le compilateur ne sait plus
// calculer la taille de ceux qui les attendent (« queries overflow the depth
// limit »). La limite est relevée ICI seulement : les méthodes publiques de
// `CoeurMatrix` rendent des futurs en boîte, que l'appli attend sans rien
// changer de son côté.
#![recursion_limit = "256"]
mod acces;
mod administration;
mod appels;
mod coeur;
mod coffre;
mod demandes;
mod confiance;
mod connexion_qr;
mod differe;
mod emission;
mod entree;
mod envoi;
mod epingles;
mod espaces;
mod fil;
mod fonctions_sion;
mod gestion;
mod horloge;
mod inscription;
mod lectures;
mod rtc;
mod medias;
mod membres;
mod messages;
mod salons;
mod session;
mod sion;
mod social;
mod synchro;
mod transcription;
mod voix;

pub use acces::{nom_demande, regle_accepte_demande, ApercuAcces, DemandeAcces};
pub use appels::{AppareilVocal, DeclarationAppel, UtilisateurVocal, TYPE_TEMOIN_APPEL};
pub use entree::{
    caracteres_refuses, courriel_complet, nom_inscription, ActionCompte, DemandeInscription, Disponibilite, Document, EntreeConnexion,
    EntreeNavigateur, Entrees, Exigences, Fournisseur, GenrePorte, MotifPage, PolitiqueMotDePasse, Porte, Refus, RegleMotDePasse, Retour,
    SuiviEntree, TexteDocument, LONGUEUR_MOT_DE_PASSE, RETOUR_APPLICATION,
};
pub use gestion::NavigationAdministration;
pub use inscription::{est_invitation, jeton_valide, lire_invitation, Invitation, PAGE_INVITATION};
pub use coeur::{CoeurMatrix, EtatConnexion};
pub use coffre::{Coffre, CoffreMemoire};
pub use connexion_qr::SuiviAutorisation;
pub use demandes::{DemandeInvitation, ReponseDemande, TYPE_SALON_DEMANDES};
pub use confiance::{EmojiSas, EtatVerification};
pub use differe::CHAMP_DEPART_DIFFERE;
pub use envoi::{InfosMedia, MiniatureMedia};
pub use epingles::ResumeEpingle;
pub use fil::{FilSalon, Frappe, LecturesSalon, Personne};
pub use fonctions_sion::{EtatSalon, EvenementSion, ResultatSoundboard, SonAjoute};
pub use gestion::{Appareil, DetailsSalon, MembreSalon, ReponseServeur, ResultatAnnuaire, UtilisateurAnnuaire};
pub use medias::{plage_http, type_mime, FormatMedia, PREFIXE_PAR_DEFAUT};
pub use messages::{DansFil, Message, PieceJointe, Reaction, Reponse, ReponseSondage, ResumeFil, Sondage};
/// Erreur brute du SDK, pour classer un refus d'endpoint côté interface.
pub use matrix_sdk::Error as MatrixError;
pub use rtc::{CleMedia, identite_decomposee};
pub use salons::Salon;
pub use sion::{ChampVoix, Meme, Son, VersionMembre, Voix};
pub use transcription::{
    classer_redaction, marqueur_suppression, ALGORITHME_MEGOLM, EtatTranscription,
    EvenementSuppression, InvitationTranscription, IssueRedaction, TYPES_CONTENU, TYPE_SUPPRIME,
};
pub use voix::ConnexionVoix;

/// Erreurs du cœur, présentables telles quelles à l'interface.
#[derive(Debug, thiserror::Error)]
pub enum Erreur {
    #[error("aucune session active")]
    PasDeSession,
    /// Le trousseau du système ne répond pas (verrouillé, pas encore
    /// démarré) : la session est intacte, il faut réessayer — pas l'effacer.
    #[error("trousseau du système indisponible : {0}")]
    CoffreIndisponible(String),
    /// Abandonnée par la personne : rien à afficher.
    #[error("M_SION_ANNULEE connexion annulée")]
    Annulee,
    #[error("serveur Matrix : {0}")]
    Matrix(#[from] matrix_sdk::Error),
    #[error("construction du client : {0}")]
    Construction(#[from] matrix_sdk::ClientBuildError),
    #[error("fichiers de session : {0}")]
    Fichiers(#[from] std::io::Error),
    #[error("session illisible : {0}")]
    Format(#[from] serde_json::Error),
    #[error("{0}")]
    Autre(String),
}

pub type Resultat<T> = Result<T, Erreur>;
