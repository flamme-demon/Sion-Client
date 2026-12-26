//! Matrix core of Sion, built on matrix-rust-sdk.
//!
//! This crate knows neither Tauri nor the webview: it owns the Matrix client,
//! its encrypted SQLite stores and the session, and publishes an observable
//! connection state. The application gives it a [`Coffre`] for the secrets.
//! Plan and invariants: `docs/plan-matrix-rust-sdk.md`.
//!
//! The futures of matrix-sdk are nested so deeply that the compiler can no
//! longer compute the size of those that wait for them ("queries overflow the
//! depth limit"). The limit is raised HERE only: the public methods of
//! `CoeurMatrix` return boxed futures, which the application awaits without
//! changing anything on its side.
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
pub use fonctions_sion::{EtatSalon, EvenementSion, SonAjoute};
pub use gestion::{Appareil, DetailsSalon, MembreSalon, ReponseServeur, ResultatAnnuaire, UtilisateurAnnuaire};
pub use medias::{plage_http, type_mime, FormatMedia, PREFIXE_PAR_DEFAUT};
pub use messages::{TEXTE_INDECHIFFRABLE, DansFil, Message, PieceJointe, Reaction, Reponse, ReponseSondage, ResumeFil, Sondage};
/// Raw error of the SDK, to classify an endpoint refusal in the interface.
pub use matrix_sdk::Error as MatrixError;
pub use rtc::{CleMedia, identite_decomposee};
pub use salons::Salon;
pub use sion::{ChampVoix, Meme, Son, VersionMembre, Voix};
pub use transcription::{
    classer_redaction, marqueur_suppression, ALGORITHME_MEGOLM, EtatTranscription,
    EvenementSuppression, InvitationTranscription, IssueRedaction, TYPES_CONTENU, TYPE_SUPPRIME,
};
pub use voix::ConnexionVoix;

/// Errors of the core, which the interface can show as they are.
#[derive(Debug, thiserror::Error)]
pub enum Erreur {
    #[error("aucune session active")]
    PasDeSession,
    /// The system keyring does not answer (locked, not started yet): the
    /// session is intact, retry instead of erasing it.
    #[error("trousseau du système indisponible : {0}")]
    CoffreIndisponible(String),
    /// Given up by the person: nothing to show.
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
