//! The Matrix client and its life cycle: sign-in of a new device, session
//! resume, sign-out, and an observable connection state.
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use matrix_sdk::authentication::matrix::MatrixSession;
use matrix_sdk::authentication::oauth::{ClientId, OAuthSession, UserSession};
use matrix_sdk::config::SyncSettings;
use matrix_sdk::encryption::{BackupDownloadStrategy, EncryptionSettings};
use matrix_sdk::ruma::api::error::ErrorKind;
use matrix_sdk::ruma::{OwnedDeviceId, RoomId, UserId};
use matrix_sdk::{AuthSession, Client, SessionChange, SessionMeta, SessionTokens, SqliteStoreConfig};
use serde::Serialize;
use tokio::sync::{watch, Mutex, MutexGuard, RwLock};
use matrix_sdk::media::MediaRetentionPolicy;

use crate::fil::{self, FilSalon, Fils};
use crate::confiance::Confiance;
use crate::entree::Passage;
use crate::fonctions_sion::Sion;
use crate::epingles::ResumeEpingle;
use crate::horloge::Horloge;
use crate::medias::{FormatMedia, Medias, PREFIXE_PAR_DEFAUT};
use crate::salons::Salon;
use crate::session::{self, Secrets, Session, DOSSIER_MAGASIN};
use crate::synchro::{self, Publication};
use crate::voix::Voix;
use crate::{Coffre, Erreur, Resultat};

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "etat", rename_all = "kebab-case")]
pub enum EtatConnexion {
    Deconnecte,
    Connexion,
    Connecte {
        utilisateur: String,
        appareil: String,
        /// Session opened on the page of the server: password and devices are
        /// managed there, not in Sion.
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        navigateur: bool,
    },
    /// Session kept but server unreachable, or sign-in refused.
    Erreur { message: String },
}

pub struct CoeurMatrix {
    dossier: PathBuf,
    nom_appareil: String,
    coffre: Arc<dyn Coffre>,
    client: Mutex<Option<Client>>,
    entretien_medias: RwLock<()>,
    etat: watch::Sender<EtatConnexion>,
    salons: watch::Sender<Vec<Salon>>,
    /// Rooms whose members or roles have just changed (sync).
    membres: tokio::sync::broadcast::Sender<String>,
    pub(crate) horloge: Arc<Horloge>,
    fils: Fils,
    pub(crate) confiance: Arc<Confiance>,
    pub(crate) voix: Arc<Voix>,
    pub(crate) sion: Arc<Sion>,
    /// Sign-in waiting for someone (browser, e-mail): `entree.rs`.
    pub(crate) passage: Passage,
    pub(crate) autorisation: crate::connexion_qr::Autorisation,
    /// Sync loop: it keeps the SQLite stores open, so it must stop BEFORE any
    /// deletion or new sign-in.
    synchro: std::sync::Mutex<Option<tokio::task::JoinHandle<()>>>,
    /// These tasks may hold a clone of the client and must release its stores
    /// before signing out or closing, like the sync.
    pub(crate) observateurs: std::sync::Mutex<Option<Vec<tokio::task::JoinHandle<()>>>>,
}

/// How to sign in: password, or token given by another device.
enum Identification<'a> {
    MotDePasse { identifiant: &'a str, mot_de_passe: &'a str },
    Jeton(&'a str),
}

/// Nothing automatic: the core must never create a new cross-signing identity
/// or a new backup on an account that already has one. Only an explicit setup
/// does.
fn reglages_chiffrement() -> EncryptionSettings {
    EncryptionSettings {
        auto_enable_cross_signing: false,
        backup_download_strategy: BackupDownloadStrategy::Manual,
        auto_enable_backups: false,
    }
}

/// Attempts at reading the keyring when resuming, two seconds apart.
const ESSAIS_COFFRE: u32 = 5;

/// Time given to the closed stores to release their files.
const ATTENTE_MAGASINS: Duration = Duration::from_secs(5);

fn synchro_immediate() -> SyncSettings {
    synchro::reglages(Duration::ZERO)
}

/// The four SQLite databases of the SDK (state, encryption, event cache,
/// media). By default each opens up to 4 connections per physical core, and
/// each connection caches up to 2 MiB of pages for the whole session. Four
/// connections per database at most and 512 KiB of cache each: the system
/// already keeps the file in memory, repeated reads stay fast.
fn config_magasin(chemin: PathBuf, phrase: &str) -> SqliteStoreConfig {
    SqliteStoreConfig::new(chemin)
        .pool_max_size(4)
        .cache_size(512 * 1024)
        .passphrase(Some(phrase))
}

fn politique_medias() -> MediaRetentionPolicy {
    MediaRetentionPolicy::default()
        .with_max_cache_size(Some(250 * 1024 * 1024))
        // Large videos must not be duplicated in full in SQLite and in the
        // cache of the player.
        .with_max_file_size(Some(32 * 1024 * 1024))
        .with_last_access_expiry(Some(Duration::from_secs(24 * 3600)))
        // The worker of Sion cleans up every minute. A single scheduler, so
        // that an explicit purge really waits for the end of the cleaning.
        .with_cleanup_frequency(None)
}

impl CoeurMatrix {
    /// `dossier`: reserved to the core (session + SQLite stores).
    pub fn nouveau(dossier: PathBuf, nom_appareil: impl Into<String>, coffre: Arc<dyn Coffre>) -> Self {
        Self {
            dossier,
            nom_appareil: nom_appareil.into(),
            coffre,
            client: Mutex::new(None),
            entretien_medias: RwLock::new(()),
            etat: watch::Sender::new(EtatConnexion::Deconnecte),
            salons: watch::Sender::new(Vec::new()),
            membres: tokio::sync::broadcast::Sender::new(256),
            horloge: Arc::new(Horloge::default()),
            fils: Fils::nouveau(Arc::new(Medias::nouveau(PREFIXE_PAR_DEFAUT))),
            confiance: Confiance::nouvelle(),
            sion: Sion::nouveau(),
            passage: Passage::default(),
            autorisation: Default::default(),
            voix: Voix::nouvelle(),
            synchro: std::sync::Mutex::new(None),
            observateurs: std::sync::Mutex::new(None),
        }
    }

    /// Prefix of the media URLs (`sion-media://localhost/` by default;
    /// `http://sion-media.localhost/` on Windows and Android).
    pub fn avec_prefixe_medias(mut self, prefixe: impl Into<String>) -> Self {
        self.fils = Fils::nouveau(Arc::new(Medias::nouveau(prefixe)));
        self
    }

    /// Registry of the media served by `sion-media`.
    pub(crate) fn medias(&self) -> &Medias {
        &self.fils.medias
    }

    pub(crate) fn fils(&self) -> &Fils {
        &self.fils
    }

    /// Messages of a room, published at each change.
    pub fn messages(&self) -> tokio::sync::broadcast::Receiver<FilSalon> {
        self.fils.abonner()
    }

    /// Identifier of each room whose memberships or power levels changed in a
    /// sync: tells when to read a cached member list again.
    pub fn membres_modifies(&self) -> tokio::sync::broadcast::Receiver<String> {
        self.membres.subscribe()
    }

    /// Last published version of every thread (initial loading).
    pub fn fils_actuels(&self) -> Vec<FilSalon> {
        self.fils.tous()
    }

    pub(crate) async fn salon(&self, id: &str) -> Resultat<matrix_sdk::Room> {
        let client = self.client().await.ok_or(Erreur::PasDeSession)?;
        let id = RoomId::parse(id).map_err(|e| Erreur::Autre(e.to_string()))?;
        client.get_room(&id).ok_or_else(|| Erreur::Autre(format!("salon inconnu : {id}")))
    }

    /// Loads older messages of a room; returns whether some remain.
    pub async fn charger_historique(&self, salon: &str) -> Resultat<bool> {
        let salon = self.salon(salon).await?;
        // Boxed: see `recursion_limit` in lib.rs.
        Box::pin(self.fils.charger_historique(&salon)).await
    }

    /// Summaries of the pinned messages of a room, newest first.
    pub async fn epingles(&self, salon: &str) -> Resultat<Vec<ResumeEpingle>> {
        let salon = self.salon(salon).await?;
        Ok(Box::pin(self.fils.epingles(&salon)).await)
    }

    /// One message, even outside the loaded thread (preview of a pinned one).
    pub async fn message(&self, salon: &str, evenement: &str) -> Resultat<Option<crate::Message>> {
        let salon = self.salon(salon).await?;
        let id = matrix_sdk::ruma::EventId::parse(evenement).map_err(|e| Erreur::Autre(e.to_string()))?;
        Ok(Box::pin(self.fils.message(&salon, &id)).await)
    }

    /// Read receipt on the last event of the room.
    pub async fn marquer_lu(&self, salon: &str) -> Resultat<()> {
        Box::pin(fil::marquer_lu(&self.salon(salon).await?)).await;
        Ok(())
    }

    /// Content of a media served by `sion-media` (decrypted when needed).
    pub async fn media(&self, cle: &str, vignette: bool) -> Resultat<Vec<u8>> {
        self.media_format(cle, if vignette { FormatMedia::Vignette } else { FormatMedia::Original }).await
    }

    /// Content of a media served by `sion-media`, in the requested format.
    pub async fn media_format(&self, cle: &str, format: FormatMedia) -> Resultat<Vec<u8>> {
        let _lecture = self.entretien_medias.read().await;
        let client = self.client().await.ok_or(Erreur::PasDeSession)?;
        self.fils.medias.contenu(&client, cle, format).await
    }

    pub async fn entretenir_cache_medias(&self) -> Resultat<()> {
        let _exclusif = self.entretien_medias.write().await;
        let Some(client) = self.client().await else { return Ok(()) };
        client.media().clean().await?;
        Ok(())
    }

    /// Waiting for the downloads started before the purge keeps them from
    /// filling the cache again.
    pub async fn vider_cache_medias(&self) -> Resultat<()> {
        let _exclusif = self.entretien_medias.write().await;
        let Some(client) = self.client().await else { return Ok(()) };
        let media = client.media();
        media.set_media_retention_policy(politique_medias().with_max_cache_size(Some(0))).await?;
        let nettoyage = media.clean().await;
        let restauration = media.set_media_retention_policy(politique_medias()).await;
        nettoyage?;
        restauration?;
        Ok(())
    }

    /// List of the joined rooms, published at each change.
    pub fn salons(&self) -> watch::Receiver<Vec<Salon>> {
        self.salons.subscribe()
    }

    pub fn salons_actuels(&self) -> Vec<Salon> {
        self.salons.borrow().clone()
    }

    /// Difference between the local clock and the server, in minutes (0 under 5
    /// min).
    pub fn ecart_horloge_minutes(&self) -> i64 {
        self.horloge.ecart_minutes()
    }

    fn lancer_synchro(&self, client: Client) {
        // MSC4140: when the session opens, `/versions` is read once to know
        // whether the server can write a delayed departure.
        let voix = self.voix.clone();
        let sonde = client.clone();
        tokio::spawn(async move { voix.detecter_differe(&sonde).await; });
        let publication = Publication {
            salons: self.salons.clone(),
            etat: self.etat.clone(),
            horloge: self.horloge.clone(),
            fils: self.fils.clone(),
            rtc: self.voix.evenements(),
            synchronisations: self.voix.synchronisations(),
            membres: self.membres.clone(),
        };
        let tache = synchro::demarrer(client, self.dossier.clone(), publication);
        if let Some(ancienne) = self.synchro.lock().unwrap().replace(tache) {
            ancienne.abort();
        }
    }

    /// Stops the sync loop and waits until it has released the client.
    async fn arreter_synchro(&self) {
        let observateurs = self.observateurs.lock().unwrap().take().unwrap_or_default();
        for observateur in &observateurs { observateur.abort(); }
        for observateur in observateurs { let _ = observateur.await; }
        let tache = self.synchro.lock().unwrap().take();
        if let Some(tache) = tache {
            tache.abort();
            let _ = tache.await;
        }
    }

    /// Closing the application: the session is kept for the next start.
    pub async fn fermer(&self) {
        self.passage.annuler();
        let _magasins = self.passage.magasins.lock().await;
        self.quitter_voix().await;
        self.arreter_synchro().await;
        *self.client.lock().await = None;
    }

    pub fn etat(&self) -> watch::Receiver<EtatConnexion> {
        self.etat.subscribe()
    }

    pub fn etat_actuel(&self) -> EtatConnexion {
        self.etat.borrow().clone()
    }

    pub async fn client(&self) -> Option<Client> {
        self.client.lock().await.clone()
    }

    async fn construire(&self, serveur: &str, phrase: &str, url_connue: bool, oauth: bool) -> Resultat<Client> {
        let constructeur = Client::builder();
        // OAuth tokens only last a few minutes: the SDK renews them by itself.
        // A password session does not need it.
        let constructeur = if oauth { constructeur.handle_refresh_tokens() } else { constructeur };
        let constructeur = if url_connue {
            constructeur.homeserver_url(serveur)
        } else {
            constructeur.server_name_or_homeserver_url(serveur)
        };
        let client = constructeur
            .sqlite_store_with_config_and_cache_path(
                config_magasin(self.dossier.join(DOSSIER_MAGASIN), phrase),
                None::<&Path>,
            )
            .with_encryption_settings(reglages_chiffrement())
            // Shares the history of the keys with someone invited (MSC4268).
            .with_enable_share_history_on_invite(true)
            .build()
            .await?;
        if oauth {
            self.suivre_les_jetons(&client, phrase)?;
        }
        client.media().set_media_retention_policy(politique_medias()).await?;
        client.media().clean().await?;
        self.confiance.brancher(&client);
        self.sion.brancher(&client);
        Ok(client)
    }

    pub(crate) async fn construire_oauth(&self, serveur: &str, phrase: &str) -> Resultat<Client> {
        self.construire(serveur, phrase, false, true).await
    }

    /// The OAuth server replaces the refresh token at each use: the new one is
    /// saved at once, or the next start would present a used token and lose the
    /// session.
    fn suivre_les_jetons(&self, client: &Client, phrase: &str) -> Resultat<()> {
        let (dossier, coffre, phrase) = (self.dossier.clone(), self.coffre.clone(), phrase.to_owned());
        let enregistrer = move |client: Client| {
            // Before the end of the sign-in, or after a sign-out, there is
            // nothing to update: the session must not come back to life.
            if session::presente(&dossier) {
                session_du_client(&client, phrase.clone())?.enregistrer(&dossier, &*coffre)?;
            }
            Ok(())
        };
        // Reading again: only when several programs share the session.
        let relire = |_: Client| Err("session réservée à un seul programme".into());
        Ok(client.set_session_callbacks(Box::new(relire), Box::new(enregistrer))?)
    }

    fn publier_connecte(&self, client: &Client) {
        self.observateurs.lock().unwrap().get_or_insert_with(Vec::new);
        self.etat.send_replace(synchro::connecte(client));
    }

    /// Sign in as a new device with fresh stores, clearing previous local session state.
    pub async fn connecter(&self, serveur: &str, identifiant: &str, mot_de_passe: &str) -> Resultat<()> {
        Box::pin(self.connecter_(serveur, Identification::MotDePasse { identifiant, mot_de_passe })).await
    }

    /// Sign in with an m.login.token obtained from another device's QR code.
    pub async fn connecter_par_jeton(&self, serveur: &str, jeton: &str) -> Resultat<()> {
        Box::pin(self.connecter_(serveur, Identification::Jeton(jeton))).await
    }

    /// Single-use sign-in token for another device (`/login/get_token` in the
    /// specification, ~2 min). Continuwuity first requires the password (UIA,
    /// `m.login.password`), as to delete the account.
    pub async fn jeton_connexion(&self, mot_de_passe: &str) -> Resultat<(String, u64)> {
        Box::pin(self.jeton_connexion_(mot_de_passe)).await
    }

    async fn jeton_connexion_(&self, mot_de_passe: &str) -> Resultat<(String, u64)> {
        use matrix_sdk::ruma::api::client::session::get_login_token;
        let client = self.client().await.ok_or(Erreur::PasDeSession)?;
        let moi = client.user_id().ok_or(Erreur::PasDeSession)?.to_string();
        let premier = Box::pin(std::future::IntoFuture::into_future(client.send(get_login_token::v1::Request::new()))).await;
        let reponse = match premier {
            Ok(r) => r,
            Err(e) => {
                let Some(uia) = e.as_uiaa_response() else { return Err(Erreur::Autre(e.to_string())) };
                let mut auth = serde_json::json!({
                    "type": "m.login.password",
                    "identifier": { "type": "m.id.user", "user": moi },
                    "password": mot_de_passe,
                });
                if let Some(session) = uia.session.clone() {
                    auth["session"] = session.into();
                }
                let mut requete = get_login_token::v1::Request::new();
                requete.auth = Some(serde_json::from_value(auth)?);
                Box::pin(std::future::IntoFuture::into_future(client.send(requete))).await.map_err(|e| Erreur::Autre(e.to_string()))?
            }
        };
        Ok((reponse.login_token, reponse.expires_in.as_millis() as u64))
    }

    async fn connecter_(
        &self,
        serveur: &str,
        identification: Identification<'_>,
    ) -> Resultat<()> {
        self.passage.annuler();
        let _magasins = self.passage.magasins.lock().await;
        let mut garde = self.repartir_a_neuf().await?;
        self.etat.send_replace(EtatConnexion::Connexion);

        let phrase = session::phrase_aleatoire()?;
        let mut client_connecte: Option<Client> = None;
        let resultat = async {
            let client = self.construire(serveur, &phrase, false, false).await?;
            let connexion = match identification {
                Identification::MotDePasse { identifiant, mot_de_passe } => {
                    client.matrix_auth().login_username(identifiant, mot_de_passe)
                }
                Identification::Jeton(jeton) => client.matrix_auth().login_token(jeton),
            };
            connexion.initial_device_display_name(&self.nom_appareil).await?;
            client_connecte = Some(client.clone());
            self.ouvrir_session(&client, phrase).await?;
            Ok::<_, Erreur>(client)
        }
        .await;
        self.conclure(&mut garde, client_connecte, resultat).await
    }

    /// Forgets the previous session and its stores; returns the lock of the
    /// client.
    pub(crate) async fn repartir_a_neuf(&self) -> Resultat<MutexGuard<'_, Option<Client>>> {
        self.quitter_voix().await;
        self.arreter_synchro().await;
        // New session: MSC4140 has to be detected again (another server).
        self.voix.oublier_differe().await;
        let mut garde = self.client.lock().await;
        let ancien = garde.take();
        self.effacer_session(ancien).await?;
        self.salons.send_replace(Vec::new());
        self.fils.vider();
        self.confiance.oublier();
        self.sion.oublier();
        Ok(garde)
    }

    /// Erases the session of this device: secrets, file and stores.
    ///
    /// Windows refuses to delete an open file (Linux accepts), and a read
    /// started by the interface may keep the old client for a while: its stores
    /// are therefore closed by force. Their last connections close in the
    /// background, hence the repeated attempts.
    async fn effacer_session(&self, client: Option<Client>) -> Resultat<()> {
        if let Some(client) = client {
            if let Err(e) = Box::pin(client.pause()).await {
                log::warn!("[Sion][matrix] fermeture des magasins incomplète : {e}");
            }
        }
        let limite = tokio::time::Instant::now() + ATTENTE_MAGASINS;
        loop {
            match session::effacer(&self.dossier, &*self.coffre) {
                Err(_) if tokio::time::Instant::now() < limite => tokio::time::sleep(Duration::from_millis(50)).await,
                fin => return fin,
            }
        }
    }

    async fn ouvrir_session(&self, client: &Client, phrase: String) -> Resultat<()> {
        session_du_client(client, phrase)?.enregistrer(&self.dossier, &*self.coffre)?;
        // Initial sync publishes the new device's keys.
        client.sync_once(synchro_immediate()).await?;
        Ok(())
    }

    /// End of a sign-in through the browser, once the authorisation code is
    /// received.
    pub(crate) async fn ouvrir_session_oauth(&self, client: Client, retour: matrix_sdk::reqwest::Url, phrase: String) -> Resultat<()> {
        self.finir_session_oauth(client, Some(retour), phrase).await
    }

    /// End of a sign-in authorised by another device: the tokens are there.
    pub(crate) async fn ouvrir_session_autorisee(&self, client: Client, phrase: String) -> Resultat<()> {
        self.finir_session_oauth(client, None, phrase).await
    }

    async fn finir_session_oauth(&self, client: Client, retour: Option<matrix_sdk::reqwest::Url>, phrase: String) -> Resultat<()> {
        let mut garde = self.client.lock().await;
        self.etat.send_replace(EtatConnexion::Connexion);
        let mut client_connecte: Option<Client> = None;
        let resultat = async {
            if let Some(retour) = retour {
                client.oauth().finish_login(retour.into()).await?;
            }
            client_connecte = Some(client.clone());
            // The server names the device after the application; this name says
            // which one. Some servers refuse it, harmlessly.
            if let Some(appareil) = client.device_id() {
                let _ = tokio::time::timeout(Duration::from_secs(10), client.rename_device(appareil, &self.nom_appareil)).await;
            }
            self.ouvrir_session(&client, phrase).await?;
            Ok::<_, Erreur>(client)
        }
        .await;
        self.conclure(&mut garde, client_connecte, resultat).await
    }

    /// Sign-in given up or refused: nothing of it stays on disk. `client`: the
    /// one opened for it.
    pub(crate) async fn abandonner_connexion(&self, client: Option<Client>, e: &Erreur) {
        if let Err(e) = self.effacer_session(client).await {
            log::error!("[Sion][matrix] restes d'une connexion abandonnée non effacés : {e}");
        }
        self.etat.send_replace(match e {
            Erreur::Annulee => EtatConnexion::Deconnecte,
            e => EtatConnexion::Erreur { message: e.to_string() },
        });
    }

    async fn conclure(&self, garde: &mut Option<Client>, client_connecte: Option<Client>, resultat: Resultat<Client>) -> Resultat<()> {
        match resultat {
            Ok(client) => {
                log::info!(
                    "[Sion][matrix] connecté : {} (appareil {})",
                    client.user_id().map(|u| u.to_string()).unwrap_or_default(),
                    client.device_id().map(|d| d.to_string()).unwrap_or_default()
                );
                self.publier_connecte(&client);
                self.lancer_synchro(client.clone());
                *garde = Some(client);
                Ok(())
            }
            Err(e) => {
                // If setup fails after sign-in, remove the orphaned server-side device.
                if let Some(client) = &client_connecte {
                    let _ = client.logout().await;
                }
                self.abandonner_connexion(client_connecte, &e).await;
                Err(e)
            }
        }
    }

    /// Resumes the saved session. `Ok(false)` when there is none or it is no
    /// longer valid (revoked token, missing store); offline, the session is
    /// kept and the state becomes an error.
    pub async fn reprendre(&self) -> Resultat<bool> {
        // Idempotent: a running session is not started again. The check happens
        // UNDER the lock, held until the end, so two simultaneous calls cannot
        // both go through.
        let mut garde = self.client.lock().await;
        if garde.is_some() {
            return Ok(true);
        }
        self.arreter_synchro().await;
        // A keyring not ready yet when the desktop session starts (KWallet,
        // GNOME Keyring) gets about ten seconds.
        let mut essais = 0;
        let session = loop {
            match Session::charger(&self.dossier, &*self.coffre) {
                Err(Erreur::CoffreIndisponible(e)) if essais < ESSAIS_COFFRE => {
                    essais += 1;
                    log::warn!("[Sion][matrix] trousseau indisponible ({e}) : nouvel essai {essais}/{ESSAIS_COFFRE}");
                    tokio::time::sleep(Duration::from_secs(2)).await;
                }
                autre => break autre?,
            }
        };
        let Some(s) = session else {
            self.etat.send_replace(EtatConnexion::Deconnecte);
            return Ok(false);
        };
        self.etat.send_replace(EtatConnexion::Connexion);

        let client = self.construire(&s.serveur, &s.secrets.phrase_magasin, true, s.client_oauth.is_some()).await?;
        let utilisateur = UserId::parse(&s.utilisateur).map_err(|e| Erreur::Autre(e.to_string()))?;
        let meta = SessionMeta { user_id: utilisateur, device_id: OwnedDeviceId::from(s.appareil.as_str()) };
        let tokens = SessionTokens {
            access_token: s.secrets.jeton_acces.clone(),
            refresh_token: s.secrets.jeton_rafraichissement.clone(),
        };
        let session: AuthSession = match s.client_oauth {
            Some(id) => OAuthSession { client_id: ClientId::new(id), user: UserSession { meta, tokens } }.into(),
            None => MatrixSession { meta, tokens }.into(),
        };
        let mut jetons = client.subscribe_to_session_changes();
        client.restore_session(session).await?;

        match client.sync_once(synchro_immediate()).await {
            Ok(_) => {
                self.publier_connecte(&client);
                self.lancer_synchro(client.clone());
                *garde = Some(client);
                Ok(true)
            }
            // OAuth: the renewal of the token is refused, which the SDK reports
            // separately.
            Err(e) if matches!(e.client_api_error_kind(), Some(ErrorKind::UnknownToken(_)))
                || matches!(jetons.try_recv(), Ok(SessionChange::UnknownToken(_))) =>
            {
                log::warn!("[Sion][matrix] jeton révoqué : session abandonnée");
                self.effacer_session(Some(client)).await?;
                self.etat.send_replace(EtatConnexion::Deconnecte);
                Ok(false)
            }
            Err(e) => {
                log::warn!("[Sion][matrix] reprise hors ligne : {e}");
                self.etat.send_replace(EtatConnexion::Erreur { message: e.to_string() });
                // The loop retries and becomes connected again when the network is
                // back.
                self.lancer_synchro(client.clone());
                *garde = Some(client);
                Ok(true)
            }
        }
    }

    /// Signing out: the device is deleted on the server, then the session and
    /// the local stores are erased.
    pub async fn deconnecter(&self) -> Resultat<()> {
        self.passage.annuler();
        let _magasins = self.passage.magasins.lock().await;
        self.quitter_voix().await;
        self.arreter_synchro().await;
        let client = self.client.lock().await.take();
        if let Some(client) = &client {
            if let Err(e) = client.logout().await {
                log::warn!("[Sion][matrix] déconnexion côté serveur impossible : {e}");
            }
        }
        self.oublier_session_locale(client).await;
        Ok(())
    }

    /// The session is over on the server: the sign-in screen comes back
    /// whatever happens. A store left on disk is unreadable (its passphrase is
    /// erased first) and the next sign-in deletes it.
    async fn oublier_session_locale(&self, client: Option<Client>) {
        if let Err(e) = self.effacer_session(client).await {
            log::error!("[Sion][matrix] magasins de l'ancienne session non effacés : {e}");
        }
        self.salons.send_replace(Vec::new());
        self.fils.vider();
        self.confiance.oublier();
        self.sion.oublier();
        self.etat.send_replace(EtatConnexion::Deconnecte);
    }

    /// PERMANENT deletion of the account (Matrix deactivation), authenticated
    /// by the password; `effacer` also asks for the sent messages to be erased.
    /// The local session is then forgotten, as when signing out.
    pub async fn supprimer_compte(&self, mot_de_passe: &str, effacer: bool) -> Resultat<()> {
        Box::pin(self.supprimer_compte_(mot_de_passe, effacer)).await
    }

    async fn supprimer_compte_(&self, mot_de_passe: &str, effacer: bool) -> Resultat<()> {
        let client = self.client().await.ok_or(Erreur::PasDeSession)?;
        let moi = client.user_id().ok_or(Erreur::PasDeSession)?.to_string();
        // First call without authentication: the server opens the UIA session
        // (and deletes nothing).
        let session = match Box::pin(client.account().deactivate(None, None, effacer)).await {
            Ok(_) => None,
            Err(e) => match e.as_uiaa_response() {
                Some(uia) => Some(uia.session.clone()),
                None => return Err(e.into()),
            },
        };
        if let Some(session) = session {
            let mut auth = serde_json::json!({
                "type": "m.login.password",
                "identifier": { "type": "m.id.user", "user": moi },
                "password": mot_de_passe,
            });
            if let Some(s) = session {
                auth["session"] = s.into();
            }
            let auth = serde_json::from_value(auth)?;
            // The current call is left while the token is still valid:
            // afterwards, the membership would stay displayed to the others. A
            // wrong password therefore leaves the call, nothing more.
            self.quitter_voix().await;
            Box::pin(client.account().deactivate(None, Some(auth), effacer)).await?;
        }
        log::info!("[Sion][matrix] compte {moi} supprimé (effacement des messages : {effacer})");
        self.quitter_voix().await;
        self.arreter_synchro().await;
        let client = self.client.lock().await.take();
        self.oublier_session_locale(client).await;
        Ok(())
    }
}

/// What must be kept of the open session to resume it.
fn session_du_client(client: &Client, phrase: String) -> Resultat<Session> {
    let meta = client.session_meta().ok_or(Erreur::PasDeSession)?;
    let jetons = client.session_tokens().ok_or(Erreur::PasDeSession)?;
    Ok(Session {
        serveur: client.homeserver().to_string(),
        utilisateur: meta.user_id.to_string(),
        appareil: meta.device_id.to_string(),
        client_oauth: client.oauth().client_id().map(|id| id.to_string()),
        secrets: Secrets {
            jeton_acces: jetons.access_token,
            jeton_rafraichissement: jetons.refresh_token,
            phrase_magasin: phrase,
        },
    })
}

impl Drop for CoeurMatrix {
    fn drop(&mut self) {
        if let Some(taches) = self.observateurs.get_mut().ok().and_then(Option::take) {
            for tache in taches { tache.abort(); }
        }
        if let Some(tache) = self.synchro.get_mut().ok().and_then(Option::take) {
            tache.abort();
        }
    }
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn la_fermeture_attend_la_liberation_des_observateurs_du_sdk() {
        use std::sync::atomic::{AtomicBool, Ordering};
        struct Garde(std::sync::Arc<AtomicBool>);
        impl Drop for Garde { fn drop(&mut self) {self.0.store(true, Ordering::Release);} }
        let dossier = tempfile::tempdir().unwrap();
        let coeur = CoeurMatrix::nouveau(dossier.path().into(), "fixture", std::sync::Arc::new(CoffreMemoire::default()));
        let libere = std::sync::Arc::new(AtomicBool::new(false));
        let drapeau = libere.clone();
        let (pret, attente) = tokio::sync::oneshot::channel();
        let tache = tokio::spawn(async move {
            let _garde = Garde(drapeau);
            let _ = pret.send(());
            std::future::pending::<()>().await;
        });
        attente.await.unwrap();
        *coeur.observateurs.lock().unwrap() = Some(vec![tache]);
        coeur.fermer().await;
        assert!(libere.load(Ordering::Acquire));
        assert!(coeur.observateurs.lock().unwrap().is_none());
    }
    use super::*;
    use crate::CoffreMemoire;

    fn coeur(dossier: &std::path::Path) -> CoeurMatrix {
        CoeurMatrix::nouveau(dossier.to_path_buf(), "Sion test", Arc::new(CoffreMemoire::default()))
    }

    #[tokio::test]
    async fn annuaire_utilise_api_authentifiee_et_rend_des_profils_sans_jeton() {
        use std::io::{BufRead, Read, Write};
        use std::net::TcpListener;
        use matrix_sdk::ruma::api::MatrixVersion;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let serveur = std::thread::spawn(move || {
            let debut = std::time::Instant::now();
            let mut socket = loop {
                match listener.accept() {
                    Ok((socket, _)) => break socket,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock && debut.elapsed() < Duration::from_secs(10) => std::thread::sleep(Duration::from_millis(10)),
                    Err(e) => panic!("requête d'annuaire absente : {e}"),
                }
            };
            socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let mut lecteur = std::io::BufReader::new(&socket);
            let mut ligne = String::new();
            lecteur.read_line(&mut ligne).unwrap();
            assert!(ligne.starts_with("POST /_matrix/client/v3/user_directory/search "));
            let mut longueur = 0;
            let mut authentifie = false;
            loop {
                ligne.clear(); lecteur.read_line(&mut ligne).unwrap();
                if ligne == "\r\n" || ligne.is_empty() { break; }
                let entete = ligne.to_ascii_lowercase();
                if let Some(v) = entete.strip_prefix("content-length:") { longueur = v.trim().parse::<usize>().unwrap(); }
                authentifie |= entete.trim() == "authorization: bearer fictif";
            }
            assert!(authentifie);
            assert!(longueur < 1024);
            let mut corps = vec![0; longueur]; lecteur.read_exact(&mut corps).unwrap();
            assert_eq!(serde_json::from_slice::<serde_json::Value>(&corps).unwrap(), serde_json::json!({ "search_term": "Alice", "limit": 50 }));
            drop(lecteur);
            let reponse = serde_json::json!({ "results": [
                { "user_id": "@alice:example.test", "display_name": "Alice 🐈", "avatar_url": "mxc://example.test/photo" },
                { "user_id": "@ami:ailleurs.test", "display_name": " " }
            ], "limited": true }).to_string();
            write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reponse}", reponse.len()).unwrap();
        });
        let client = Client::builder().homeserver_url(url).server_versions([MatrixVersion::V1_1]).build().await.unwrap();
        client.restore_session(MatrixSession {
            meta: SessionMeta { user_id: UserId::parse("@moi:example.test").unwrap(), device_id: OwnedDeviceId::from("FICTIF") },
            tokens: SessionTokens { access_token: "fictif".into(), refresh_token: None },
        }).await.unwrap();
        let dossier = tempfile::tempdir().unwrap();
        let c = coeur(dossier.path());
        *c.client.lock().await = Some(client);
        let profils = tokio::time::timeout(Duration::from_secs(10), c.rechercher_utilisateurs("  Alice  ")).await.unwrap().unwrap();
        serveur.join().unwrap();
        assert!(profils.limite);
        assert_eq!(profils.utilisateurs[0].display_name, "Alice 🐈");
        assert_eq!(profils.utilisateurs[0].user_id, "@alice:example.test");
        assert!(profils.utilisateurs[0].avatar_url.as_deref().unwrap().contains("sion-media"));
        assert_eq!(profils.utilisateurs[1].display_name, "ami");
        assert!(profils.utilisateurs[1].avatar_url.is_none());
        assert!(!serde_json::to_string(&profils).unwrap().contains("fictif"));
    }

    #[tokio::test]
    async fn la_liste_des_ignores_se_lit_en_local_sans_requete() {
        use std::net::TcpListener;
        use matrix_sdk::ruma::api::MatrixVersion;
        use matrix_sdk::ruma::events::{AnyGlobalAccountDataEvent, GlobalAccountDataEventType};
        use matrix_sdk::ruma::serde::Raw;
        // Any network access would show here: the server accepts no connection.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let client = Client::builder().homeserver_url(url).server_versions([MatrixVersion::V1_1]).build().await.unwrap();
        client.restore_session(MatrixSession {
            meta: SessionMeta { user_id: UserId::parse("@moi:example.test").unwrap(), device_id: OwnedDeviceId::from("FICTIF") },
            tokens: SessionTokens { access_token: "fictif".into(), refresh_token: None },
        }).await.unwrap();
        let dossier = tempfile::tempdir().unwrap();
        let c = coeur(dossier.path());
        *c.client.lock().await = Some(client.clone());
        // Never ignored anyone: empty list, without an error.
        assert!(tokio::time::timeout(Duration::from_secs(5), c.ignores()).await.expect("ignores() attend le serveur").unwrap().is_empty());
        // List received through the sync: read as is, sorted.
        let mut changements = matrix_sdk::StateChanges::default();
        changements.account_data.insert(
            GlobalAccountDataEventType::IgnoredUserList,
            Raw::<AnyGlobalAccountDataEvent>::from_json_string(
                serde_json::json!({ "type": "m.ignored_user_list", "content": { "ignored_users": {
                    "@zoe:example.test": {}, "@abel:example.test": {}
                } } }).to_string(),
            ).unwrap(),
        );
        client.state_store().save_changes(&changements).await.unwrap();
        assert_eq!(c.ignores().await.unwrap(), ["@abel:example.test", "@zoe:example.test"]);
        assert!(listener.accept().is_err(), "ignores() a contacté le serveur");
    }

    #[tokio::test]
    async fn purge_medias_sqlite_preserve_session_et_magasin_de_chiffrement() {
        use matrix_sdk::media::{MediaFormat, MediaRequestParameters, store::IgnoreMediaRetentionPolicy};
        use matrix_sdk::ruma::{OwnedMxcUri, events::room::MediaSource};
        let d = tempfile::tempdir().unwrap();
        let c = coeur(d.path());
        let client = c.construire("https://example.test", "phrase de test", true, false).await.unwrap();
        let request = MediaRequestParameters {
            source: MediaSource::Plain(OwnedMxcUri::from("mxc://example.test/video")),
            format: MediaFormat::File,
        };
        {
            let store = client.media_store().lock().await.unwrap();
            store.add_media_content(&request, vec![7; 4096], IgnoreMediaRetentionPolicy::No).await.unwrap();
            assert!(store.get_media_content(&request).await.unwrap().is_some());
        }
        let session = d.path().join("session.json");
        std::fs::write(&session, b"session test a conserver").unwrap();
        let crypto_path = d.path().join(DOSSIER_MAGASIN).join("matrix-sdk-crypto.sqlite3");
        let crypto = std::fs::read(&crypto_path).unwrap();
        *c.client.lock().await = Some(client.clone());
        c.vider_cache_medias().await.unwrap();
        assert!(client.media_store().lock().await.unwrap().get_media_content(&request).await.unwrap().is_none());
        assert_eq!(client.media().media_retention_policy().await.unwrap(), politique_medias());
        assert_eq!(std::fs::read(&session).unwrap(), b"session test a conserver");
        assert_eq!(std::fs::read(&crypto_path).unwrap(), crypto);
    }

    #[tokio::test]
    async fn la_politique_est_installee_des_la_creation_du_client() {
        let d = tempfile::tempdir().unwrap();
        let c = coeur(d.path());
        let client = c.construire("https://example.test", "phrase de test", true, false).await.unwrap();
        let policy = client.media().media_retention_policy().await.unwrap();
        assert_eq!(policy.max_cache_size, Some(250 * 1024 * 1024));
        assert_eq!(policy.max_file_size, Some(32 * 1024 * 1024));
        assert_eq!(policy.last_access_expiry, Some(Duration::from_secs(24 * 3600)));
    }

    #[tokio::test]
    async fn sans_session_la_reprise_rend_faux_et_l_etat_est_deconnecte() {
        let d = tempfile::tempdir().unwrap();
        let c = coeur(d.path());
        assert!(!c.reprendre().await.unwrap());
        assert_eq!(c.etat_actuel(), EtatConnexion::Deconnecte);
        assert!(c.client().await.is_none());
    }

    #[tokio::test]
    async fn deux_reprises_simultanees_ne_casse_rien() {
        let d = tempfile::tempdir().unwrap();
        let c = Arc::new(coeur(d.path()));
        let (a, b) = tokio::join!(c.reprendre(), c.reprendre());
        assert!(!a.unwrap() && !b.unwrap());
    }

    #[tokio::test]
    async fn reprendre_deux_fois_de_suite_ne_casse_rien() {
        let d = tempfile::tempdir().unwrap();
        let c = coeur(d.path());
        assert!(!c.reprendre().await.unwrap());
        assert!(!c.reprendre().await.unwrap());
        assert_eq!(c.etat_actuel(), EtatConnexion::Deconnecte);
    }

    #[tokio::test]
    async fn la_deconnexion_sans_client_efface_quand_meme() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join(session::FICHIER_SESSION), b"{}").unwrap();
        let c = coeur(d.path());
        c.deconnecter().await.unwrap();
        assert!(!d.path().join(session::FICHIER_SESSION).exists());
        assert_eq!(c.etat_actuel(), EtatConnexion::Deconnecte);
    }

    #[test]
    fn l_etat_se_serialise_pour_l_interface() {
        let etat = EtatConnexion::Connecte { utilisateur: "@a:b".into(), appareil: "X".into(), navigateur: false };
        assert_eq!(
            serde_json::to_string(&etat).unwrap(),
            r#"{"etat":"connecte","utilisateur":"@a:b","appareil":"X"}"#
        );
    }
}
