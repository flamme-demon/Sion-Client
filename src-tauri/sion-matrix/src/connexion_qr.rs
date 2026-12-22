//! Connexion d'un ordinateur en scannant son QR code depuis un téléphone
//! (MSC4108 et MSC4388 ; l'autorisation passe par OAuth 2.0, RFC 8628).
//!
//! - L'ordinateur ([`CoeurMatrix::entrer_par_qr`]) affiche un QR code, demande
//!   le code à deux chiffres montré par le téléphone, puis reçoit sa session et
//!   les clés de signature : il est vérifié dès son arrivée.
//! - Le téléphone ([`CoeurMatrix::autoriser_par_qr`]), déjà vérifié, scanne,
//!   montre ce code et ouvre la page du serveur où la personne accepte.
//!
//! Les deux se parlent par un canal chiffré déposé sur un serveur de rencontre,
//! qui n'est pas forcément celui du compte : c'est le téléphone qui donne ce
//! dernier. Ni QR code, ni code, ni adresse d'autorisation n'est journalisé.
use std::future::{Future, IntoFuture};
use std::pin::{pin, Pin};
use std::time::Duration;

use futures_util::future::{select, Either};
use futures_util::{Stream, StreamExt as _};
use matrix_sdk::authentication::oauth::qrcode::{
    CheckCodeSender, DeviceAuthorizationOAuthError, DeviceCodeErrorResponseType, GeneratedQrProgress, GrantLoginProgress, LoginFailureReason,
    LoginProgress, QRCodeGrantLoginError, QRCodeLoginError, QrCodeData, QrCodeIntent, SecureChannelError,
};
use matrix_sdk::authentication::oauth::registration::OAuthGrantType;
use matrix_sdk::authentication::oauth::ClientRegistrationData;
use matrix_sdk::Client;
use serde::Serialize;
use serde_json::Value;
use tokio::sync::watch;

use crate::entree::{adresse_web, presentation_client, SuiviEntree};
use crate::gestion::{adresse_serveur, http};
use crate::session;
use crate::{CoeurMatrix, Erreur, Resultat};

const DELAI_RENCONTRE: Duration = Duration::from_secs(5);

/// Le SDK interroge le serveur de rencontre chaque seconde. Continuwuity n'en
/// accepte que 30 par minute et par adresse, que l'ordinateur et le téléphone
/// d'un même foyer se partagent : tant qu'on attend une personne, l'échange
/// n'avance que par tranches de moins d'une seconde, soit une requête par tour.
const TRANCHE: Duration = Duration::from_millis(900);
const PAUSE: Duration = Duration::from_millis(2100);

/// Un QR code que personne ne scanne est remplacé. La rencontre dure 5 minutes
/// chez Continuwuity : il doit en rester assez pour accepter sur le téléphone.
const RENOUVELLEMENT: Duration = Duration::from_secs(120);

/// Où en est l'autorisation, côté téléphone.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum SuiviAutorisation {
    #[default]
    Repos,
    /// QR code lu, les deux appareils se rejoignent.
    Rencontre,
    /// Code à écrire sur l'ordinateur, toujours sur deux chiffres.
    Code { code: String },
    /// Page du serveur où accepter l'ordinateur. L'adresse ne se journalise pas.
    Page { url: String },
    /// Accepté : les clés partent vers l'ordinateur.
    Finalisation,
}

#[derive(Default)]
pub(crate) struct Autorisation {
    suivi: watch::Sender<SuiviAutorisation>,
    annulations: watch::Sender<u64>,
    /// Une seule à la fois : la précédente remet son suivi au repos d'abord.
    seule: tokio::sync::Mutex<()>,
}

enum Pas<E, R> {
    Etape(E),
    Fin(R),
}

/// Mène l'échange jusqu'à sa prochaine étape ou sa fin. `econome` : on attend
/// une personne, le serveur est interrogé moins souvent.
async fn avancer<T, S>(mut travail: Pin<&mut T>, mut etapes: Pin<&mut S>, econome: bool) -> Pas<S::Item, T::Output>
where
    T: Future + ?Sized,
    S: Stream + ?Sized,
{
    loop {
        let pas = select(travail.as_mut(), etapes.next());
        let pas = if econome {
            let Ok(pas) = tokio::time::timeout(TRANCHE, pas).await else {
                tokio::time::sleep(PAUSE).await;
                continue;
            };
            pas
        } else {
            pas.await
        };
        match pas {
            Either::Left((fin, _)) => return Pas::Fin(fin),
            Either::Right((Some(etape), _)) => return Pas::Etape(etape),
            Either::Right((None, _)) => {}
        }
        return Pas::Fin(travail.await);
    }
}

/// Un refus que l'interface sait expliquer.
fn refus(code: &str, detail: impl std::fmt::Display) -> Erreur {
    Erreur::Autre(format!("{code} {detail}"))
}

fn refus_de_l_autre(raison: &LoginFailureReason) -> Erreur {
    match raison {
        LoginFailureReason::UserCancelled => refus("M_SION_QR_REFUSE", "refusé sur l'autre appareil"),
        LoginFailureReason::AuthorizationExpired => refus("M_SION_QR_EXPIRE", "autorisation expirée"),
        LoginFailureReason::UnsupportedProtocol => refus("M_SION_QR_SERVEUR", "connexion par QR non gérée"),
        autre => refus("M_SION_QR_ECHEC", autre),
    }
}

fn erreur_ordinateur(e: QRCodeLoginError) -> Erreur {
    match e {
        QRCodeLoginError::NotFound => refus("M_SION_QR_EXPIRE", e),
        QRCodeLoginError::LoginFailure { reason, .. } => refus_de_l_autre(&reason),
        QRCodeLoginError::SecureChannel(SecureChannelError::InvalidCheckCode) => refus("M_SION_QR_CODE", "code incorrect"),
        QRCodeLoginError::OAuth(DeviceAuthorizationOAuthError::NoDeviceAuthorizationEndpoint) => refus("M_SION_QR_SERVEUR", "connexion par QR non gérée"),
        QRCodeLoginError::OAuth(ref oauth) => match oauth.as_request_token_error() {
            Some(DeviceCodeErrorResponseType::AccessDenied) => refus("M_SION_QR_REFUSE", "refusé sur la page du serveur"),
            Some(DeviceCodeErrorResponseType::ExpiredToken) => refus("M_SION_QR_EXPIRE", "autorisation expirée"),
            _ => refus("M_SION_QR_ECHEC", e),
        },
        e => refus("M_SION_QR_ECHEC", e),
    }
}

fn erreur_telephone(e: QRCodeGrantLoginError) -> Erreur {
    match e {
        QRCodeGrantLoginError::MissingSecretsBackup(_) => refus("M_SION_QR_NON_VERIFIE", "cet appareil n'a pas les clés du compte"),
        QRCodeGrantLoginError::NoSupportedProtocols | QRCodeGrantLoginError::UnsupportedProtocol(_) => refus("M_SION_QR_SERVEUR", e),
        QRCodeGrantLoginError::NotFound => refus("M_SION_QR_EXPIRE", e),
        QRCodeGrantLoginError::LoginFailure { reason } => refus_de_l_autre(&reason),
        e => refus("M_SION_QR_ECHEC", e),
    }
}

/// QR code d'un ordinateur qui veut se connecter ; tout autre est refusé avant
/// de toucher au réseau.
fn lire_qr(octets: &[u8]) -> Resultat<QrCodeData> {
    let qr = QrCodeData::from_bytes(octets).map_err(|e| refus("M_SION_QR_ILLISIBLE", e))?;
    match qr.intent() {
        QrCodeIntent::Login => Ok(qr),
        QrCodeIntent::Reciprocate => Err(refus("M_SION_QR_ILLISIBLE", "ce QR code vient d'un appareil déjà connecté")),
    }
}

/// Code de contrôle tel que la personne l'écrit : deux chiffres, rien d'autre.
fn lire_code(texte: &str) -> Option<u8> {
    let texte = texte.trim();
    (texte.len() == 2 && texte.bytes().all(|b| b.is_ascii_digit())).then(|| texte.parse().ok()).flatten()
}

/// Le serveur accepte-t-il d'héberger la rencontre ? Un serveur muet ne doit
/// pas retarder l'affichage du QR code.
async fn heberge_la_rencontre(serveur: &str) -> bool {
    let question = async {
        let base = adresse_serveur(serveur).await.ok()?;
        let url = format!("{base}/_matrix/client/unstable/io.element.msc4388/rendezvous");
        let reponse = http("GET", &url, None, None).await.ok()?;
        (reponse.status == 200).then(|| reponse.corps.get("create_available").and_then(Value::as_bool)).flatten()
    };
    tokio::time::timeout(DELAI_RENCONTRE, question).await.ok().flatten() == Some(true)
}

/// Le premier de la liste qui répond présent, tous interrogés à la fois.
async fn choisir_rencontre(serveurs: &[String]) -> Option<&String> {
    let presents = futures_util::future::join_all(serveurs.iter().map(|s| heberge_la_rencontre(s))).await;
    serveurs.iter().zip(presents).find_map(|(serveur, present)| present.then_some(serveur))
}

impl CoeurMatrix {
    /// Affiche un QR code et attend qu'un téléphone déjà connecté l'autorise.
    /// `rencontres` : serveurs essayés dans l'ordre comme point de rencontre.
    pub async fn entrer_par_qr(&self, rencontres: &[String]) -> Resultat<()> {
        Box::pin(self.entrer_par_qr_(rencontres)).await
    }

    async fn entrer_par_qr_(&self, rencontres: &[String]) -> Resultat<()> {
        self.passage.annuler();
        let _magasins = self.passage.magasins.lock().await;
        drop(self.repartir_a_neuf().await?);
        let phrase = session::phrase_aleatoire()?;
        let mut ouvert: Option<Client> = None;
        let travail = async {
            let rencontre = choisir_rencontre(rencontres).await.ok_or_else(|| refus("M_SION_QR_RENCONTRE", "aucun serveur de rencontre joignable"))?;
            let client = ouvert.insert(self.construire_oauth(rencontre, &phrase).await?).clone();
            self.attendre_le_telephone(&client).await?;
            Ok(client)
        };
        let resultat = self.passage.annulable(travail).await;
        self.passage.code_qr.lock().unwrap().take();
        match resultat {
            Ok(client) => self.ouvrir_session_autorisee(client, phrase).await,
            Err(e) => {
                // Autorisé puis interrompu : l'appareil ne reste pas au compte.
                if let Some(client) = ouvert.as_ref().filter(|c| c.session_meta().is_some()) {
                    let _ = client.logout().await;
                }
                self.abandonner_connexion(ouvert, &e).await;
                Err(e)
            }
        }
    }

    async fn attendre_le_telephone(&self, client: &Client) -> Resultat<()> {
        let presentation: ClientRegistrationData = presentation_client(vec![OAuthGrantType::DeviceCode])?.into();
        loop {
            let mut connexion = client.oauth().login_with_qr_code(Some(&presentation)).generate();
            connexion.with_msc4388_support();
            let mut etapes = pin!(connexion.subscribe_to_progress());
            let mut connexion = connexion.into_future();
            let fin_du_qr = tokio::time::Instant::now() + RENOUVELLEMENT;
            let (mut affiche, mut scanne) = (false, false);
            let resultat = loop {
                let pas = avancer(connexion.as_mut(), etapes.as_mut(), affiche && !scanne);
                let pas = if scanne { pas.await } else {
                    match tokio::time::timeout_at(fin_du_qr, pas).await {
                        Ok(pas) => pas,
                        Err(_) => break Err(QRCodeLoginError::NotFound),
                    }
                };
                let etape = match pas {
                    Pas::Fin(resultat) => break resultat,
                    Pas::Etape(etape) => etape,
                };
                self.passage.suivre(match etape {
                    LoginProgress::Starting => continue,
                    LoginProgress::EstablishingSecureChannel(GeneratedQrProgress::QrReady(qr)) => {
                        affiche = true;
                        SuiviEntree::Qr { octets: qr.to_bytes() }
                    }
                    LoginProgress::EstablishingSecureChannel(GeneratedQrProgress::QrScanned(envoi)) => {
                        scanne = true;
                        *self.passage.code_qr.lock().unwrap() = Some(envoi);
                        SuiviEntree::QrCode
                    }
                    LoginProgress::WaitingForToken { user_code } => SuiviEntree::QrAutorisation { code: user_code },
                    LoginProgress::SyncingSecrets | LoginProgress::Done => SuiviEntree::QrFinalisation,
                });
            };
            match resultat {
                Ok(()) => return Ok(()),
                // Personne n'a scanné à temps : un nouveau QR remplace l'ancien.
                Err(QRCodeLoginError::NotFound) if !scanne => {}
                Err(e) => return Err(erreur_ordinateur(e)),
            }
        }
    }

    /// Code à deux chiffres lu sur le téléphone. `false` s'il est mal formé ou
    /// si aucun ordinateur ne l'attend ; un code faux arrête la connexion.
    pub async fn envoyer_code_qr(&self, code: &str) -> bool {
        let Some(code) = lire_code(code) else { return false };
        let envoi: Option<CheckCodeSender> = self.passage.code_qr.lock().unwrap().take();
        match envoi {
            Some(envoi) => envoi.send(code).await.is_ok(),
            None => false,
        }
    }

    pub fn suivi_autorisation(&self) -> watch::Receiver<SuiviAutorisation> {
        self.autorisation.suivi.subscribe()
    }

    /// Abandonne l'autorisation en cours ; elle rend [`Erreur::Annulee`].
    pub fn annuler_autorisation(&self) {
        self.autorisation.annulations.send_modify(|n| *n += 1);
    }

    /// Connecte l'ordinateur dont on vient de scanner le QR code. Rend la main
    /// quand il a reçu les clés du compte.
    pub async fn autoriser_par_qr(&self, octets: &[u8]) -> Resultat<()> {
        Box::pin(self.autoriser_par_qr_(octets)).await
    }

    async fn autoriser_par_qr_(&self, octets: &[u8]) -> Resultat<()> {
        let client = self.client().await.ok_or(Erreur::PasDeSession)?;
        let qr = lire_qr(octets)?;
        self.annuler_autorisation();
        let mut annulations = self.autorisation.annulations.subscribe();
        let _seule = self.autorisation.seule.lock().await;
        self.autorisation.suivi.send_replace(SuiviAutorisation::Rencontre);
        let resultat = match select(pin!(self.mener_autorisation(&client, &qr)), pin!(annulations.changed())).await {
            Either::Left((resultat, _)) => resultat,
            Either::Right(_) => Err(Erreur::Annulee),
        };
        self.autorisation.suivi.send_replace(SuiviAutorisation::Repos);
        resultat
    }

    async fn mener_autorisation(&self, client: &Client, qr: &QrCodeData) -> Resultat<()> {
        let oauth = client.oauth();
        let accord = oauth.grant_login_with_qr_code().scan(qr);
        let mut etapes = pin!(accord.subscribe_to_progress());
        let mut accord = accord.into_future();
        let mut econome = false;
        loop {
            let etape = match avancer(accord.as_mut(), etapes.as_mut(), econome).await {
                Pas::Fin(resultat) => return resultat.map_err(erreur_telephone),
                Pas::Etape(etape) => etape,
            };
            let suivi = match etape {
                GrantLoginProgress::Starting => continue,
                GrantLoginProgress::EstablishingSecureChannel(p) => SuiviAutorisation::Code { code: format!("{:02}", p.check_code) },
                GrantLoginProgress::WaitingForAuth { verification_uri, continuation_sender } => {
                    if adresse_web(verification_uri.as_str()).is_none() {
                        let _ = continuation_sender.cancel().await;
                        return Err(refus("M_SION_QR_ECHEC", "le serveur donne une adresse d'autorisation invalide"));
                    }
                    // Accord de principe : la vraie décision se prend sur la page.
                    let _ = continuation_sender.confirm().await;
                    SuiviAutorisation::Page { url: verification_uri.into() }
                }
                GrantLoginProgress::SyncingSecrets | GrantLoginProgress::Done => SuiviAutorisation::Finalisation,
            };
            // Code à recopier, page à accepter : la personne prend son temps.
            econome = suivi != SuiviAutorisation::Finalisation;
            self.autorisation.suivi.send_replace(suivi);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Dix secondes d'attente d'une personne : pas plus d'une requête par tour.
    #[tokio::test]
    async fn attente_econome() {
        let requetes = std::cell::Cell::new(0);
        let sdk = async {
            loop {
                requetes.set(requetes.get() + 1);
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        };
        let sdk: Pin<&mut dyn Future<Output = ()>> = pin!(sdk);
        let etapes = pin!(futures_util::stream::pending::<()>());
        let _ = tokio::time::timeout(Duration::from_millis(8500), avancer(sdk, etapes, true)).await;
        assert_eq!(requetes.get(), 3);
    }

    #[test]
    fn code_de_controle() {
        assert_eq!(lire_code("07"), Some(7));
        assert_eq!(lire_code(" 47 "), Some(47));
        for faux in ["", "4", "470", "4a", "+4", "-1", "٤٧"] {
            assert_eq!(lire_code(faux), None, "{faux}");
        }
    }

    #[test]
    fn refuse_un_qr_etranger() {
        for octets in [&b"MATRIX"[..], b"https://join.sionchat.fr/#/x", b""] {
            let erreur = lire_qr(octets).unwrap_err().to_string();
            assert!(erreur.starts_with("M_SION_QR_ILLISIBLE"), "{erreur}");
        }
    }

    #[test]
    fn refus_expliques() {
        let texte = |e: Erreur| e.to_string().split(' ').next().unwrap().to_owned();
        assert_eq!(texte(erreur_ordinateur(QRCodeLoginError::NotFound)), "M_SION_QR_EXPIRE");
        assert_eq!(texte(erreur_ordinateur(QRCodeLoginError::SecureChannel(SecureChannelError::InvalidCheckCode))), "M_SION_QR_CODE");
        assert_eq!(texte(erreur_telephone(QRCodeGrantLoginError::MissingSecretsBackup(None))), "M_SION_QR_NON_VERIFIE");
        assert_eq!(texte(erreur_telephone(QRCodeGrantLoginError::NoSupportedProtocols)), "M_SION_QR_SERVEUR");
        let annule = QRCodeGrantLoginError::LoginFailure { reason: LoginFailureReason::UserCancelled };
        assert_eq!(texte(erreur_telephone(annule)), "M_SION_QR_REFUSE");
    }
}
