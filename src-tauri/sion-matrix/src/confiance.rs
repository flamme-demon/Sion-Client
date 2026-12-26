//! Encryption and trust: emoji verification between two devices of the account,
//! recovery with a key, restoration of the key backup, setup of a new account.
//!
//! The verification publishes these steps: `idle`, `requesting`, `waiting`,
//! `comparing`, `confirmed`, `done`, `cancelled`, `error`.
//!
//! QR code (Matrix standard, `m.qr_code.*`): when both devices allow it (one
//! displays, the other has a camera), the `pret` step offers the QR code and
//! leaves the choice of emojis; the device that displayed the QR code then
//! confirms the scan (`qr-scanne`), the other one waits (`qr-attente`). Without
//! a possible QR code, the emojis start by themselves.
//!
//! Invariant: the setup (`amorcer`) REFUSES to run when the account already has
//! a secret storage, since it would replace the existing cross-signing identity
//! and backup (see docs/plan-matrix-rust-sdk.md).
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use futures_util::StreamExt;
use matrix_sdk::encryption::verification::{
    QrVerification, QrVerificationData, QrVerificationState, SasState, SasVerification, Verification, VerificationRequest,
    VerificationRequestState,
};
use matrix_sdk::ruma::events::key::verification::VerificationMethod;
use std::sync::atomic::{AtomicBool, Ordering};
use matrix_sdk::deserialized_responses::TimelineEventKind;
use matrix_sdk::event_cache::DecryptionRetryRequest;
use matrix_sdk::event_handler::Ctx;
use matrix_sdk::ruma::events::key::verification::request::ToDeviceKeyVerificationRequestEvent;
use matrix_sdk::ruma::events::GlobalAccountDataEventType;
use matrix_sdk::Client;
use serde::Serialize;
use serde_json::{json, Value};
use tokio::sync::watch;

use crate::coeur::CoeurMatrix;
use crate::{Erreur, Resultat};

/// An emoji of the comparison.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct EmojiSas {
    pub emoji: String,
    pub name: String,
}

/// State of the verification, published to the interface.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct EtatVerification {
    pub etape: &'static str,
    pub emojis: Vec<EmojiSas>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub erreur: Option<String>,
    /// `pret` step: QR code to display (`m.qr_code` bytes, in base64).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub qr: Option<String>,
    /// `pret` step: this device can scan the QR code of the other one.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub scanner: bool,
}

impl EtatVerification {
    fn etape(etape: &'static str) -> Self {
        Self { etape, ..Self::default() }
    }

    fn erreur(e: impl ToString) -> Self {
        Self { etape: "error", erreur: Some(e.to_string()), ..Self::default() }
    }

    /// Is a verification running? A new incoming request is then ignored.
    fn occupe(&self) -> bool {
        !matches!(self.etape, "idle" | "cancelled" | "error" | "done")
    }
}

pub(crate) struct Confiance {
    etat: watch::Sender<EtatVerification>,
    requete: Mutex<Option<VerificationRequest>>,
    sas: Mutex<Option<SasVerification>>,
    qr: Mutex<Option<QrVerification>>,
    /// This device has a camera (phone): it can scan a QR code.
    camera: AtomicBool,
}

impl Confiance {
    pub fn nouvelle() -> Arc<Self> {
        Arc::new(Self {
            etat: watch::Sender::new(EtatVerification::etape("idle")),
            requete: Mutex::default(),
            sas: Mutex::default(),
            qr: Mutex::default(),
            camera: AtomicBool::new(false),
        })
    }

    /// Announced methods: emojis always; QR code displayed everywhere; scanned
    /// only with a camera.
    fn methodes(&self) -> Vec<VerificationMethod> {
        let mut m = vec![VerificationMethod::SasV1, VerificationMethod::QrCodeShowV1, VerificationMethod::ReciprocateV1];
        if self.camera.load(Ordering::Relaxed) {
            m.push(VerificationMethod::QrCodeScanV1);
        }
        m
    }

    fn publier(&self, etat: EtatVerification) {
        self.etat.send_replace(etat);
    }

    pub fn oublier(&self) {
        self.requete.lock().unwrap().take();
        self.sas.lock().unwrap().take();
        self.qr.lock().unwrap().take();
        self.publier(EtatVerification::etape("idle"));
    }

    /// Listens to the verification requests received by this client.
    pub fn brancher(self: &Arc<Self>, client: &Client) {
        client.add_event_handler_context(self.clone());
        client.add_event_handler(
            |ev: ToDeviceKeyVerificationRequestEvent, client: Client, confiance: Ctx<Arc<Confiance>>| async move {
                confiance.0.demande_recue(&client, ev).await;
            },
        );
    }

    /// Request from another device of the account (Element, or another Sion):
    /// accepted, then followed.
    async fn demande_recue(self: &Arc<Self>, client: &Client, ev: ToDeviceKeyVerificationRequestEvent) {
        if Some(ev.sender.as_ref()) != client.user_id() || self.etat.borrow().occupe() {
            return;
        }
        let Some(requete) = client.encryption().get_verification_request(&ev.sender, &ev.content.transaction_id).await else {
            return;
        };
        self.requete.lock().unwrap().replace(requete.clone());
        self.sas.lock().unwrap().take();
        self.qr.lock().unwrap().take();
        self.publier(EtatVerification::etape("waiting"));
        if let Err(e) = requete.accept_with_methods(self.methodes()).await {
            log::error!("[Sion][matrix] vérification entrante non acceptée : {e}");
            self.publier(EtatVerification::erreur(e));
            return;
        }
        tokio::spawn(self.clone().suivre_requete(client.clone(), requete, false));
    }

    /// Follows a request until its outcome. Ready on both sides: QR code
    /// offered when one displays and the other scans (`pret`), otherwise the
    /// initiator starts the emoji comparison. The side that did not start the
    /// emojis accepts them.
    async fn suivre_requete(self: Arc<Self>, client: Client, requete: VerificationRequest, initiateur: bool) {
        // The current state first: whoever accepts a request is already "ready"
        // when `accept` returns. Subscribed before reading it, nothing is lost;
        // `pret_vu` avoids handling "ready" twice.
        let changements = requete.changes();
        let mut etats = futures_util::stream::iter([requete.state()]).chain(changements);
        let mut pret_vu = false;
        while let Some(etat) = etats.next().await {
            match etat {
                VerificationRequestState::Ready { .. } if pret_vu => {}
                VerificationRequestState::Ready { .. } => {
                    pret_vu = true;
                    let leurs = requete.their_supported_methods().unwrap_or_default();
                    let scanner =
                        self.camera.load(Ordering::Relaxed) && leurs.contains(&VerificationMethod::QrCodeShowV1);
                    // L'autre sait scanner : on affiche notre QR.
                    let qr = if leurs.contains(&VerificationMethod::QrCodeScanV1) {
                        match requete.generate_qr_code().await {
                            Ok(Some(qr)) => {
                                let octets = qr.to_bytes().ok();
                                self.qr.lock().unwrap().replace(qr.clone());
                                tokio::spawn(self.clone().suivre_qr(client.clone(), qr));
                                octets.map(|o| {
                                    use base64::Engine as _;
                                    base64::engine::general_purpose::STANDARD.encode(o)
                                })
                            }
                            _ => None,
                        }
                    } else {
                        None
                    };
                    if qr.is_some() || scanner {
                        self.publier(EtatVerification { etape: "pret", qr, scanner, ..EtatVerification::default() });
                    } else if initiateur {
                        if let Err(e) = requete.start_sas().await {
                            self.publier(EtatVerification::erreur(e));
                            return;
                        }
                    }
                }
                VerificationRequestState::Transitioned { verification: Verification::SasV1(sas) } => {
                    if !sas.we_started() {
                        if let Err(e) = sas.accept().await {
                            self.publier(EtatVerification::erreur(e));
                            return;
                        }
                    }
                    self.sas.lock().unwrap().replace(sas.clone());
                    tokio::spawn(self.clone().suivre_sas(client.clone(), sas));
                }
                VerificationRequestState::Transitioned { verification: Verification::QrV1(qr) } => {
                    // Our QR code, already followed, or the one just scanned.
                    let deja = self.qr.lock().unwrap().as_ref().map(|q| q.we_started() == qr.we_started());
                    if deja != Some(true) {
                        self.qr.lock().unwrap().replace(qr.clone());
                        tokio::spawn(self.clone().suivre_qr(client.clone(), qr));
                    }
                }
                VerificationRequestState::Done => {
                    self.termine(&client).await;
                    return;
                }
                VerificationRequestState::Cancelled(info) => {
                    log::info!("[Sion][matrix] vérification annulée : {}", info.reason());
                    if self.etat.borrow().etape != "done" {
                        self.publier(EtatVerification::etape("cancelled"));
                    }
                    return;
                }
                _ => {}
            }
        }
    }

    /// QR code: the device that displayed it confirms the scan (`qr-scanne`);
    /// the one that scanned waits for this confirmation (`qr-attente`).
    async fn suivre_qr(self: Arc<Self>, client: Client, qr: QrVerification) {
        let mut changements = qr.changes();
        while let Some(etat) = changements.next().await {
            match etat {
                QrVerificationState::Scanned => self.publier(EtatVerification::etape("qr-scanne")),
                QrVerificationState::Reciprocated => self.publier(EtatVerification::etape("qr-attente")),
                QrVerificationState::Done { .. } => {
                    self.termine(&client).await;
                    return;
                }
                QrVerificationState::Cancelled(_) => {
                    if self.etat.borrow().etape != "done" {
                        self.publier(EtatVerification::etape("cancelled"));
                    }
                    return;
                }
                _ => {}
            }
        }
    }

    async fn suivre_sas(self: Arc<Self>, client: Client, sas: SasVerification) {
        let mut changements = sas.changes();
        while let Some(etat) = changements.next().await {
            match etat {
                SasState::KeysExchanged { emojis: Some(e), .. } => {
                    let emojis = e.emojis.iter().map(|x| EmojiSas { emoji: x.symbol.to_owned(), name: x.description.to_owned() }).collect();
                    self.publier(EtatVerification { etape: "comparing", emojis, ..EtatVerification::default() });
                }
                SasState::Done { .. } => {
                    self.termine(&client).await;
                    return;
                }
                SasState::Cancelled(_) => {
                    if self.etat.borrow().etape != "done" {
                        self.publier(EtatVerification::etape("cancelled"));
                    }
                    return;
                }
                _ => {}
            }
        }
    }

    /// Successful verification: the backup is restored with the secrets
    /// received from the other device.
    async fn termine(&self, client: &Client) {
        if self.etat.borrow().etape == "done" {
            return;
        }
        self.publier(EtatVerification::etape("done"));
        attendre_la_cle_de_sauvegarde(client).await;
        match telecharger_la_sauvegarde(client).await {
            Ok(n) => log::info!("[Sion][matrix] après vérification : clés de {n} salon(s) restaurées"),
            Err(e) => log::warn!("[Sion][matrix] après vérification : restauration impossible ({e})"),
        }
    }
}

/// The key of the backup arrives from the other device (`m.secret.send`) a
/// little AFTER the end of the verification: downloaded at once, the backup was
/// not active yet and nothing was restored.
const ATTENTE_CLE_SAUVEGARDE: std::time::Duration = std::time::Duration::from_secs(30);

async fn attendre_la_cle_de_sauvegarde(client: &Client) {
    let sauvegardes = client.encryption().backups();
    let debut = std::time::Instant::now();
    while !sauvegardes.are_enabled().await {
        if debut.elapsed() >= ATTENTE_CLE_SAUVEGARDE {
            log::warn!("[Sion][matrix] après vérification : clé de la sauvegarde toujours absente après 30 s");
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
    log::info!("[Sion][matrix] après vérification : clé de la sauvegarde reçue en {} ms", debut.elapsed().as_millis());
}

/// Downloads the keys of the backup for all the joined encrypted rooms; returns
/// the number of rooms handled (0 when the backup cannot be used here). The
/// event cache then decrypts again by itself.
async fn telecharger_la_sauvegarde(client: &Client) -> Resultat<usize> {
    let sauvegardes = client.encryption().backups();
    if !sauvegardes.are_enabled().await {
        return Ok(0);
    }
    let mut n = 0;
    for salon in client.joined_rooms() {
        if !salon.latest_encryption_state().await.map(|e| e.is_encrypted()).unwrap_or(false) {
            continue;
        }
        match sauvegardes.download_room_keys_for_room(salon.room_id()).await {
            Ok(()) => {
                n += 1;
                relancer_dechiffrement(client, &salon).await;
            }
            Err(e) => log::warn!("[Sion][matrix] clés de {} non restaurées : {e}", salon.room_id()),
        }
    }
    Ok(n)
}

/// Asks the event cache to retry the undecryptable messages of a room. Needed
/// after an import from the backup: the key is there, but the cache does not
/// notice it by itself.
async fn relancer_dechiffrement(client: &Client, salon: &matrix_sdk::Room) {
    let Ok((cache, _)) = crate::fil::cache_du_salon(salon).await else { return };
    let sessions: BTreeSet<String> = cache
        .events()
        .await
        .unwrap_or_default()
        .iter()
        .filter(|e| matches!(e.kind, TimelineEventKind::UnableToDecrypt { .. }))
        .filter_map(|e| e.raw().get_field::<Value>("content").ok().flatten())
        .filter_map(|c| c.get("session_id").and_then(Value::as_str).map(str::to_owned))
        .collect();
    if sessions.is_empty() {
        return;
    }
    if let Some(cache_client) = client.event_cache() {
        cache_client.request_decryption(DecryptionRetryRequest {
            room_id: salon.room_id().to_owned(),
            utd_session_ids: sessions,
            refresh_info_session_ids: BTreeSet::new(),
        });
    }
}

fn recuperation(e: matrix_sdk::encryption::recovery::RecoveryError) -> Erreur {
    Erreur::Autre(e.to_string())
}

/// Does the account already have a secret storage? Asked to the SERVER: the
/// local store only learns the account data at the next sync, so a second setup
/// right after the first one went through. When in doubt (server unreachable),
/// the answer is yes: refusing a setup is better than replacing an identity.
async fn stockage_de_secrets_present(client: &Client) -> bool {
    match client.account().fetch_account_data(GlobalAccountDataEventType::SecretStorageDefaultKey).await {
        Ok(contenu) => contenu.and_then(|brut| brut.get_field::<String>("key").ok().flatten()).is_some(),
        Err(e) => {
            log::warn!("[Sion][matrix] stockage de secrets : serveur injoignable ({e}), supposé présent");
            true
        }
    }
}

/// Does the account already have a cross-signing identity? Asked to the server,
/// with the same caution.
async fn identite_presente(client: &Client) -> bool {
    let Some(moi) = client.user_id() else { return true };
    client.encryption().request_user_identity(moi).await.map(|i| i.is_some()).unwrap_or(true)
}

// Each public method returns a boxed future (see `recursion_limit` in lib.rs).
impl CoeurMatrix {
    /// Follows the state of the verification.
    pub fn verification(&self) -> watch::Receiver<EtatVerification> {
        self.confiance.etat.subscribe()
    }

    pub fn verification_actuelle(&self) -> EtatVerification {
        self.confiance.etat.borrow().clone()
    }

    /// Starts the verification of this device by another device of the account.
    pub async fn demarrer_verification(&self) -> Resultat<()> {
        Box::pin(self.demarrer_verification_()).await
    }

    async fn demarrer_verification_(&self) -> Resultat<()> {
        let client = self.client().await.ok_or(Erreur::PasDeSession)?;
        let moi = client.user_id().ok_or(Erreur::PasDeSession)?.to_owned();
        self.confiance.requete.lock().unwrap().take();
        self.confiance.sas.lock().unwrap().take();
        self.confiance.qr.lock().unwrap().take();
        self.confiance.publier(EtatVerification::etape("requesting"));
        let resultat = async {
            let chiffrement = client.encryption();
            let connue = chiffrement.get_user_identity(&moi).await.map_err(|e| Erreur::Autre(e.to_string()))?;
            // Right after a sign-in (by QR code), the identity has not arrived
            // through the sync yet: it is asked to the server.
            let identite = match connue {
                Some(i) => Some(i),
                None => chiffrement.request_user_identity(&moi).await.map_err(|e| Erreur::Autre(e.to_string()))?,
            }
            .ok_or_else(|| Erreur::Autre("ce compte n'a pas d'identité de signature croisée".into()))?;
            identite.request_verification_with_methods(self.confiance.methodes()).await.map_err(|e| Erreur::Autre(e.to_string()))
        }
        .await;
        match resultat {
            Ok(requete) => {
                self.confiance.requete.lock().unwrap().replace(requete.clone());
                self.confiance.publier(EtatVerification::etape("waiting"));
                tokio::spawn(self.confiance.clone().suivre_requete(client, requete, true));
                Ok(())
            }
            Err(e) => {
                self.confiance.publier(EtatVerification::erreur(&e));
                Err(e)
            }
        }
    }

    /// The emojis match.
    pub async fn confirmer_emojis(&self) -> Resultat<()> {
        let sas = self.confiance.sas.lock().unwrap().clone();
        let Some(sas) = sas else { return Ok(()) };
        self.confiance.publier(EtatVerification::etape("confirmed"));
        if let Err(e) = Box::pin(sas.confirm()).await {
            self.confiance.publier(EtatVerification::erreur(&e));
            return Err(e.into());
        }
        Ok(())
    }

    /// The emojis differ.
    pub async fn refuser_emojis(&self) -> Resultat<()> {
        let sas = self.confiance.sas.lock().unwrap().take();
        if let Some(sas) = sas {
            Box::pin(sas.mismatch()).await?;
        }
        self.confiance.requete.lock().unwrap().take();
        self.confiance.publier(EtatVerification::etape("cancelled"));
        Ok(())
    }

    /// This device has a camera (phone): it announces that it can scan a
    /// verification QR code.
    pub fn definir_camera(&self, camera: bool) {
        self.confiance.camera.store(camera, Ordering::Relaxed);
    }

    /// `pret` step: compare emojis rather than use the QR code.
    pub async fn verification_emojis(&self) -> Resultat<()> {
        let requete = self.confiance.requete.lock().unwrap().clone();
        let Some(requete) = requete else { return Ok(()) };
        if let Err(e) = Box::pin(requete.start_sas()).await {
            self.confiance.publier(EtatVerification::erreur(&e));
            return Err(e.into());
        }
        Ok(())
    }

    /// `pret` step: the QR code of the other device has just been scanned.
    pub async fn verification_scanner(&self, octets: &[u8]) -> Resultat<()> {
        let requete = self.confiance.requete.lock().unwrap().clone();
        let Some(requete) = requete else { return Err(Erreur::Autre("aucune vérification en cours".into())) };
        let donnees = QrVerificationData::from_bytes(octets)
            .map_err(|e| Erreur::Autre(format!("ce QR code n'est pas un QR de vérification Matrix ({e})")))?;
        match Box::pin(requete.scan_qr_code(donnees)).await {
            Ok(Some(qr)) => {
                self.confiance.qr.lock().unwrap().replace(qr);
                self.confiance.publier(EtatVerification::etape("qr-attente"));
                Ok(())
            }
            Ok(None) => Err(Erreur::Autre("QR refusé".into())),
            Err(e) => {
                self.confiance.publier(EtatVerification::erreur(&e));
                Err(e.into())
            }
        }
    }

    /// `qr-scanne` step: the other device did scan OUR QR code (it says so);
    /// confirming completes the verification.
    pub async fn verification_confirmer_qr(&self) -> Resultat<()> {
        let qr = self.confiance.qr.lock().unwrap().clone();
        let Some(qr) = qr else { return Ok(()) };
        self.confiance.publier(EtatVerification::etape("confirmed"));
        if let Err(e) = Box::pin(qr.confirm()).await {
            self.confiance.publier(EtatVerification::erreur(&e));
            return Err(e.into());
        }
        Ok(())
    }

    /// Abandon (`cancelVerification`).
    pub async fn annuler_verification(&self) -> Resultat<()> {
        let requete = self.confiance.requete.lock().unwrap().take();
        self.confiance.sas.lock().unwrap().take();
        self.confiance.qr.lock().unwrap().take();
        if let Some(r) = requete {
            let _ = Box::pin(r.cancel()).await;
        }
        self.confiance.publier(EtatVerification::etape("idle"));
        Ok(())
    }

    /// Is this device verified: does the cross-signing identity of the account
    /// trust it?
    pub async fn appareil_verifie(&self) -> Resultat<bool> {
        Box::pin(self.appareil_verifie_()).await
    }

    async fn appareil_verifie_(&self) -> Resultat<bool> {
        let client = self.client().await.ok_or(Erreur::PasDeSession)?;
        let moi = client.user_id().ok_or(Erreur::PasDeSession)?.to_owned();
        Ok(client.encryption().get_user_identity(&moi).await.ok().flatten().is_some_and(|i| i.is_verified()))
    }

    /// Recovery with the recovery key: secrets imported (the device becomes
    /// verified), then keys of the backup. Returns the number of rooms whose
    /// keys were restored.
    pub async fn restaurer_par_cle(&self, cle: &str) -> Resultat<usize> {
        Box::pin(self.restaurer_par_cle_(cle)).await
    }

    async fn restaurer_par_cle_(&self, cle: &str) -> Resultat<usize> {
        let client = self.client().await.ok_or(Erreur::PasDeSession)?;
        client.encryption().recovery().recover(cle.trim()).await.map_err(recuperation)?;
        telecharger_la_sauvegarde(&client).await
    }

    /// Restoration with the secrets already received from another device.
    pub async fn restaurer_automatiquement(&self) -> Resultat<usize> {
        Box::pin(self.restaurer_automatiquement_()).await
    }

    async fn restaurer_automatiquement_(&self) -> Resultat<usize> {
        let client = self.client().await.ok_or(Erreur::PasDeSession)?;
        telecharger_la_sauvegarde(&client).await
    }

    /// Does the account need a setup? Never when it already has a secret
    /// storage: this is then a new device, to be verified.
    pub async fn a_besoin_amorcage(&self) -> Resultat<bool> {
        Box::pin(self.a_besoin_amorcage_()).await
    }

    async fn a_besoin_amorcage_(&self) -> Resultat<bool> {
        let client = self.client().await.ok_or(Erreur::PasDeSession)?;
        if stockage_de_secrets_present(&client).await || identite_presente(&client).await {
            return Ok(false);
        }
        let signature_complete = client.encryption().cross_signing_status().await.is_some_and(|s| s.is_complete());
        Ok(!signature_complete || client.encryption().recovery().state() != matrix_sdk::encryption::recovery::RecoveryState::Enabled)
    }

    /// Setup of a new account: cross-signing (authenticated by the password),
    /// secret storage and backup. Returns the recovery key. REFUSES when a
    /// secret storage exists.
    pub async fn amorcer(&self, mot_de_passe: Option<&str>) -> Resultat<String> {
        Box::pin(self.amorcer_(mot_de_passe)).await
    }

    async fn amorcer_(&self, mot_de_passe: Option<&str>) -> Resultat<String> {
        let client = self.client().await.ok_or(Erreur::PasDeSession)?;
        if stockage_de_secrets_present(&client).await || identite_presente(&client).await {
            return Err(Erreur::Autre(
                "ce compte a déjà une identité ou un stockage de secrets : l'amorcer les remplacerait (refusé)".into(),
            ));
        }
        let moi = client.user_id().ok_or(Erreur::PasDeSession)?.to_string();
        if let Err(e) = client.encryption().bootstrap_cross_signing(None).await {
            let Some(session) = e.as_uiaa_response().and_then(|i| i.session.clone()) else { return Err(e.into()) };
            let mut auth = json!({ "type": "m.login.password", "identifier": { "type": "m.id.user", "user": moi }, "session": session });
            if let Some(m) = mot_de_passe {
                auth["password"] = m.into();
            }
            client.encryption().bootstrap_cross_signing(Some(serde_json::from_value(auth)?)).await?;
        }
        client.encryption().recovery().enable().await.map_err(recuperation)
    }

    /// New recovery key. The secrets and the backup are kept, only the key that
    /// protects them changes.
    pub async fn nouvelle_cle_recuperation(&self) -> Resultat<String> {
        Box::pin(self.nouvelle_cle_recuperation_()).await
    }

    async fn nouvelle_cle_recuperation_(&self) -> Resultat<String> {
        let client = self.client().await.ok_or(Erreur::PasDeSession)?;
        client.encryption().recovery().reset_key().await.map_err(recuperation)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn une_verification_en_cours_bloque_les_nouvelles_demandes() {
        for etape in ["requesting", "waiting", "comparing", "confirmed"] {
            assert!(EtatVerification::etape(etape).occupe(), "{etape}");
        }
        for etape in ["idle", "cancelled", "done"] {
            assert!(!EtatVerification::etape(etape).occupe(), "{etape}");
        }
        assert!(!EtatVerification::erreur("x").occupe());
    }

    #[test]
    fn etat_serialise_comme_le_store_js() {
        let e = EtatVerification { etape: "comparing", emojis: vec![EmojiSas { emoji: "🐶".into(), name: "Dog".into() }], ..EtatVerification::default() };
        assert_eq!(serde_json::to_value(&e).unwrap(), json!({ "etape": "comparing", "emojis": [{ "emoji": "🐶", "name": "Dog" }] }));
    }

    #[test]
    fn etat_pret_avec_qr_et_scanner() {
        let e = EtatVerification { etape: "pret", qr: Some("TUFUUklY".into()), scanner: true, ..EtatVerification::default() };
        assert_eq!(serde_json::to_value(&e).unwrap(), json!({ "etape": "pret", "emojis": [], "qr": "TUFUUklY", "scanner": true }));
        // Without a QR code or a camera, nothing more than the original fields.
        assert_eq!(serde_json::to_value(EtatVerification::etape("waiting")).unwrap(), json!({ "etape": "waiting", "emojis": [] }));
    }
}
