//! Entrer sur un serveur : ce qu'il propose pour se connecter et pour créer un
//! compte, puis le chemin choisi mené jusqu'à la session ouverte. Commun à
//! l'ordinateur et à Android.
//!
//! - **Sonde** ([`CoeurMatrix::sonder_entrees`]) : un serveur annonce plusieurs
//!   suites d'étapes d'inscription. Sion en tire des *portes*, une par façon
//!   d'entrer réellement différente : une suite dont les exigences contiennent
//!   celles d'une autre n'apporte rien et disparaît (Synapse propose par
//!   exemple l'e-mail facultatif à côté de l'inscription libre).
//! - **Inscription** ([`CoeurMatrix::inscrire`]) : les étapes passent dans un
//!   ordre fixe, le token en DERNIER. Continuwuity le consomme dès qu'il lui
//!   est présenté : un captcha raté ensuite brûlerait l'invitation.
//! - **Navigateur** ([`CoeurMatrix::entrer_par_navigateur`]) : OAuth 2.0
//!   (Matrix Authentication Service, Continuwuity) ou SSO classique (Synapse).
//!   La page rend la main à Sion par une adresse locale sur ordinateur, par
//!   un lien d'application sur Android.
//!
//! Tout ce qui attend une personne (lien d'un e-mail, page web) est annulable
//! et publié dans [`SuiviEntree`]. Aucun jeton, code ni mot de passe n'est
//! journalisé.
use std::collections::BTreeMap;
use std::future::Future;
use std::pin::pin;
use std::time::Duration;

use futures_util::future::{select, Either};
use matrix_sdk::authentication::oauth::registration::{ApplicationType, ClientMetadata, Localized, OAuthGrantType};
use matrix_sdk::reqwest::Url;
use matrix_sdk::ruma::api::client::discovery::get_authorization_server_metadata::v1::{
    AccountManagementActionData, DeviceDeleteData, Prompt,
};
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::OwnedDeviceId;
use matrix_sdk::Client;
use serde::Serialize;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::{oneshot, watch, Mutex, Notify};

use crate::gestion::{adresse_serveur, http, ReponseServeur};
use crate::session;
use crate::{CoeurMatrix, Erreur, Resultat};

/// Étape du token d'inscription (spec Matrix 1.2).
const ETAPE_TOKEN: &str = "m.login.registration_token";
/// Étape vide qui clôt une suite.
const ETAPE_FACTICE: &str = "m.login.dummy";
const ETAPE_CAPTCHA: &str = "m.login.recaptcha";
const ETAPE_COURRIEL: &str = "m.login.email.identity";
const ETAPE_CONDITIONS: &str = "m.login.terms";

/// Longueur minimale d'un mot de passe créé ou changé dans Sion, quel que soit
/// le serveur (Continuwuity n'a aucune règle). Jamais opposée à la connexion.
pub const LONGUEUR_MOT_DE_PASSE: usize = 8;
/// Page d'accueil du client annoncée aux serveurs OAuth. Les adresses de
/// retour doivent en découler (nom de domaine inversé).
const PAGE_CLIENT: &str = "https://join.sionchat.fr/";
/// Adresse de retour d'Android (`AndroidManifest.xml`).
pub const RETOUR_APPLICATION: &str = "fr.sionchat.join.sion:/retour";
/// Une question facultative (version, règles…) ne retarde pas l'écran.
const DELAI_FACULTATIF: Duration = Duration::from_secs(6);
/// Relecture d'une étape qui dépend de la personne (e-mail, captcha).
const PAUSE_ETAPE: Duration = Duration::from_millis(if cfg!(test) { 40 } else { 3000 });
/// Passé ce délai, le serveur a oublié l'essai.
const DELAI_PERSONNE: Duration = Duration::from_secs(3600);

// ── Ce que le serveur propose ───────────────────────────────────────────────

/// Fournisseur de compte annoncé par le serveur (Keycloak, GitHub…).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Fournisseur {
    /// `None` : le serveur délègue sans dire à qui.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nom: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EntreeConnexion {
    pub mot_de_passe: bool,
    /// Page de connexion du serveur (OAuth 2.0), sans mot de passe dans Sion.
    pub navigateur: bool,
    pub fournisseurs: Vec<Fournisseur>,
}

/// Ce qu'une porte demande en plus de l'identifiant et du mot de passe.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Exigences {
    pub jeton: bool,
    pub courriel: bool,
    pub captcha: bool,
    pub conditions: bool,
}

impl Exigences {
    /// `None` : la suite contient une étape que Sion ne mène pas (SMS…).
    fn de_la_suite(suite: &Value) -> Option<Self> {
        let mut exigences = Self::default();
        for etape in suite.get("stages")?.as_array()? {
            match etape.as_str()? {
                ETAPE_FACTICE => {}
                ETAPE_TOKEN => exigences.jeton = true,
                ETAPE_COURRIEL => exigences.courriel = true,
                ETAPE_CAPTCHA => exigences.captcha = true,
                ETAPE_CONDITIONS => exigences.conditions = true,
                _ => return None,
            }
        }
        Some(exigences)
    }

    fn incluses_dans(self, autre: Self) -> bool {
        (!self.jeton || autre.jeton)
            && (!self.courriel || autre.courriel)
            && (!self.captcha || autre.captcha)
            && (!self.conditions || autre.conditions)
    }

    fn nombre(self) -> usize {
        [self.jeton, self.courriel, self.captcha, self.conditions].into_iter().filter(|e| *e).count()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum GenrePorte {
    /// Lien ou token donné par un admin.
    Invitation,
    /// Un identifiant et un mot de passe suffisent.
    Libre,
    Courriel,
    Captcha,
    /// Le compte se crée sur la page du serveur (OAuth 2.0).
    Navigateur,
    /// Le compte se crée à la première connexion par un fournisseur (SSO).
    Fournisseur,
}

/// Une façon de créer un compte.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Porte {
    pub genre: GenrePorte,
    #[serde(flatten)]
    pub exigences: Exigences,
}

impl Porte {
    fn formulaire(exigences: Exigences) -> Self {
        let genre = if exigences.jeton {
            GenrePorte::Invitation
        } else if exigences.courriel {
            GenrePorte::Courriel
        } else if exigences.captcha {
            GenrePorte::Captcha
        } else {
            GenrePorte::Libre
        };
        Self { genre, exigences }
    }

    fn page(genre: GenrePorte) -> Self {
        Self { genre, exigences: Exigences::default() }
    }
}

/// Pourquoi aucune porte n'est ouverte.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Refus {
    /// Le serveur n'accepte pas de nouveau compte. Continuwuity répond aussi
    /// cela quand il ne reste aucun token valable.
    Fermee,
    /// Il en accepte, par une étape que Sion ne mène pas.
    EtapeInconnue,
}

/// Règles de mot de passe à la création et au changement : celles de Sion et
/// celles du serveur (`password_policy`, Synapse) réunies.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PolitiqueMotDePasse {
    pub longueur: usize,
    pub chiffre: bool,
    pub symbole: bool,
    pub minuscule: bool,
    pub majuscule: bool,
}

impl Default for PolitiqueMotDePasse {
    fn default() -> Self {
        Self { longueur: LONGUEUR_MOT_DE_PASSE, chiffre: false, symbole: false, minuscule: false, majuscule: false }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RegleMotDePasse {
    Longueur,
    Chiffre,
    Symbole,
    Minuscule,
    Majuscule,
}

impl PolitiqueMotDePasse {
    fn lire(corps: &Value) -> Self {
        let exige = |cle: &str| corps.get(cle).and_then(Value::as_bool).unwrap_or(false);
        let longueur = corps.get("m.minimum_length").and_then(Value::as_u64).unwrap_or(0) as usize;
        Self {
            longueur: longueur.max(LONGUEUR_MOT_DE_PASSE),
            chiffre: exige("m.require_digit"),
            symbole: exige("m.require_symbol"),
            minuscule: exige("m.require_lowercase"),
            majuscule: exige("m.require_uppercase"),
        }
    }

    /// Chaque règle en vigueur, et si ce mot de passe la respecte.
    pub fn verifier(&self, mot_de_passe: &str) -> Vec<(RegleMotDePasse, bool)> {
        let contient = |test: fn(char) -> bool| mot_de_passe.chars().any(test);
        let mut regles = vec![(RegleMotDePasse::Longueur, mot_de_passe.chars().count() >= self.longueur)];
        if self.chiffre {
            regles.push((RegleMotDePasse::Chiffre, contient(|c| c.is_ascii_digit())));
        }
        if self.symbole {
            regles.push((RegleMotDePasse::Symbole, contient(|c| !c.is_alphanumeric())));
        }
        if self.minuscule {
            regles.push((RegleMotDePasse::Minuscule, contient(char::is_lowercase)));
        }
        if self.majuscule {
            regles.push((RegleMotDePasse::Majuscule, contient(char::is_uppercase)));
        }
        regles
    }

    pub fn accepte(&self, mot_de_passe: &str) -> bool {
        self.verifier(mot_de_passe).iter().all(|(_, ok)| *ok)
    }
}

/// Un document à accepter, dans les langues où le serveur le publie.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Document {
    pub langues: BTreeMap<String, TexteDocument>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TexteDocument {
    pub nom: String,
    pub url: String,
}

impl Document {
    /// Version dans la langue demandée, sinon en anglais, sinon la première.
    pub fn pour(&self, langue: &str) -> Option<&TexteDocument> {
        self.langues.get(langue).or_else(|| self.langues.get("en")).or_else(|| self.langues.values().next())
    }
}

/// Tout ce que l'écran d'entrée doit savoir d'un serveur.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entrees {
    pub joignable: bool,
    /// « Continuwuity 26.11.1 », lu sur la version de fédération.
    pub logiciel: Option<String>,
    pub connexion: EntreeConnexion,
    pub portes: Vec<Porte>,
    /// Renseigné seulement sans aucune porte.
    pub refus: Option<Refus>,
    /// Domaine de la page de connexion du serveur (`account.matrix.org`).
    pub page: Option<String>,
    pub politique: PolitiqueMotDePasse,
    pub conditions: Vec<Document>,
}

/// Portes ouvertes par les suites d'étapes, l'invitation d'abord.
fn portes_formulaire(suites: &Value, captcha_possible: bool) -> Vec<Porte> {
    let mut retenues: Vec<Exigences> = Vec::new();
    for suite in suites.as_array().into_iter().flatten() {
        let Some(exigences) = Exigences::de_la_suite(suite) else { continue };
        if (exigences.captcha && !captcha_possible) || retenues.iter().any(|r| r.incluses_dans(exigences)) {
            continue;
        }
        retenues.retain(|r| !exigences.incluses_dans(*r));
        retenues.push(exigences);
    }
    retenues.sort_by_key(|e| !e.jeton);
    retenues.into_iter().map(Porte::formulaire).collect()
}

fn demande_un_captcha(suites: &Value) -> bool {
    suites
        .as_array()
        .into_iter()
        .flatten()
        .any(|suite| suite["stages"].as_array().is_some_and(|etapes| etapes.iter().any(|e| e == ETAPE_CAPTCHA)))
}

/// Seule une page web s'ouvre depuis une adresse donnée par un serveur.
pub(crate) fn adresse_web(texte: &str) -> Option<Url> {
    Url::parse(texte).ok().filter(|url| matches!(url.scheme(), "https" | "http") && url.host_str().is_some())
}

fn lire_conditions(params: &Value) -> Vec<Document> {
    let documents = params.get(ETAPE_CONDITIONS).and_then(|c| c.get("policies")).and_then(Value::as_object);
    documents
        .into_iter()
        .flat_map(|documents| documents.values())
        .filter_map(|document| {
            let langues: BTreeMap<_, _> = document
                .as_object()?
                .iter()
                .filter_map(|(langue, texte)| {
                    let url = adresse_web(texte.get("url")?.as_str()?)?.to_string();
                    let nom = texte.get("name").and_then(Value::as_str).unwrap_or(&url).to_owned();
                    Some((langue.clone(), TexteDocument { nom, url }))
                })
                .collect();
            (!langues.is_empty()).then_some(Document { langues })
        })
        .collect()
}

/// Ce que `auth_metadata` dit du serveur d'autorisation.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct PageServeur {
    domaine: Option<String>,
    creation: bool,
}

fn lire_page(corps: &Value) -> Option<PageServeur> {
    let autorisation = adresse_web(corps.get("authorization_endpoint")?.as_str()?)?;
    let creation = corps["prompt_values_supported"].as_array().is_some_and(|valeurs| valeurs.iter().any(|v| v == "create"));
    Some(PageServeur { domaine: autorisation.host_str().map(str::to_owned), creation })
}

/// Connexions possibles d'après `/login` et la page OAuth du serveur. Un
/// serveur qui délègue ses comptes l'annonce sur son SSO : c'est sa page qui
/// compte alors, le reste n'est là que pour les anciens clients.
fn lire_connexion(corps: &Value, page: Option<&PageServeur>) -> EntreeConnexion {
    let suites = corps["flows"].as_array().map(Vec::as_slice).unwrap_or_default();
    let mot_de_passe = suites.iter().any(|s| s["type"] == "m.login.password");
    let sso = suites.iter().find(|s| s["type"] == "m.login.sso");
    let deleguee = sso.is_some_and(|s| {
        ["oauth_aware_preferred", "org.matrix.msc3824.delegated_oidc_compatibility", "delegated_oidc_compatibility"]
            .iter()
            .any(|cle| s[*cle] == true)
    });
    if page.is_some() && (deleguee || !mot_de_passe) {
        return EntreeConnexion { mot_de_passe: false, navigateur: true, fournisseurs: Vec::new() };
    }
    let fournisseurs = sso.map(|sso| {
        let annonces: Vec<Fournisseur> = sso["identity_providers"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|f| {
                let id = f["id"].as_str()?.to_owned();
                let nom = f["name"].as_str().map(str::trim).filter(|n| !n.is_empty()).map(str::to_owned);
                Some(Fournisseur { nom: nom.or_else(|| Some(id.clone())), id: Some(id) })
            })
            .collect();
        if annonces.is_empty() { vec![Fournisseur { id: None, nom: None }] } else { annonces }
    });
    EntreeConnexion { mot_de_passe, navigateur: false, fournisseurs: fournisseurs.unwrap_or_default() }
}

/// « Continuwuity 0.5.0 » depuis `{"server": {"name", "version"}}`.
fn logiciel_serveur(corps: &Value) -> Option<String> {
    let nom = corps["server"]["name"].as_str().map(str::trim).filter(|n| !n.is_empty())?;
    Some(match corps["server"]["version"].as_str().map(str::trim).filter(|v| !v.is_empty()) {
        Some(version) => format!("{nom} {version}"),
        None => nom.to_owned(),
    })
}

/// Question facultative : une absence ou une lenteur vaut « ne dit rien ».
async fn facultatif(methode: &str, url: String, corps: Option<Value>) -> Option<ReponseServeur> {
    tokio::time::timeout(DELAI_FACULTATIF, http(methode, &url, None, corps.as_ref())).await.ok()?.ok()
}

fn si_ok(reponse: Option<ReponseServeur>) -> Option<Value> {
    reponse.filter(|r| r.status == 200).map(|r| r.corps)
}

async fn page_du_serveur(base: &str) -> Option<PageServeur> {
    let stable = facultatif("GET", format!("{base}/_matrix/client/v1/auth_metadata"), None).await?;
    if stable.status == 200 {
        return lire_page(&stable.corps);
    }
    let ancien = format!("{base}/_matrix/client/unstable/org.matrix.msc2965/auth_metadata");
    lire_page(&si_ok(facultatif("GET", ancien, None).await)?)
}

/// Étapes d'inscription (`POST /register` sans authentification). Un serveur
/// qui limite la cadence est redemandé une fois : le dire fermé serait faux.
async fn etapes_annoncees(base: &str) -> Option<ReponseServeur> {
    let url = format!("{base}/_matrix/client/v3/register");
    let demande = || facultatif("POST", url.clone(), Some(json!({ "kind": "user" })));
    let reponse = demande().await?;
    if reponse.status != 429 {
        return Some(reponse);
    }
    let attente = reponse.corps["retry_after_ms"].as_u64().unwrap_or(1000).min(3000);
    tokio::time::sleep(Duration::from_millis(attente)).await;
    demande().await
}

fn page_de_secours(base: &str, etape: &str, session: &str) -> Option<Url> {
    let url = format!("{base}/_matrix/client/v3/auth/{etape}/fallback/web");
    Url::parse_with_params(&url, &[("session", session)]).ok()
}

/// Le captcha se passe sur la page de secours du serveur : Continuwuity n'en a
/// pas, Synapse si.
async fn captcha_faisable(base: &str, session: &str) -> bool {
    let Some(url) = page_de_secours(base, ETAPE_CAPTCHA, session) else { return false };
    facultatif("GET", url.into(), None).await.is_some_and(|r| r.status == 200)
}

async fn sonder(serveur: &str) -> Entrees {
    let Ok(base) = adresse_serveur(serveur).await else { return Entrees::default() };
    if !matches!(http("GET", &format!("{base}/_matrix/client/versions"), None, None).await, Ok(r) if r.status == 200) {
        return Entrees::default();
    }
    let (version, connexions, etapes, page, politique) = futures_util::join!(
        facultatif("GET", format!("{base}/_matrix/federation/v1/version"), None),
        facultatif("GET", format!("{base}/_matrix/client/v3/login"), None),
        etapes_annoncees(&base),
        page_du_serveur(&base),
        facultatif("GET", format!("{base}/_matrix/client/v3/password_policy"), None),
    );
    // `/login` muet : le mot de passe reste proposé, le serveur tranchera.
    let connexion = match si_ok(connexions) {
        Some(corps) => lire_connexion(&corps, page.as_ref()),
        None => EntreeConnexion { mot_de_passe: true, ..EntreeConnexion::default() },
    };
    let (suites, params, session) = match etapes {
        Some(r) if r.status == 401 || r.corps.get("flows").is_some() => (
            r.corps.get("flows").cloned().unwrap_or(Value::Null),
            r.corps.get("params").cloned().unwrap_or(Value::Null),
            r.corps["session"].as_str().unwrap_or_default().to_owned(),
        ),
        _ => (Value::Null, Value::Null, String::new()),
    };
    let captcha = demande_un_captcha(&suites) && captcha_faisable(&base, &session).await;
    let mut portes = portes_formulaire(&suites, captcha);
    if !connexion.fournisseurs.is_empty() {
        portes.push(Porte::page(GenrePorte::Fournisseur));
    }
    // La page du serveur ne sert que si rien ne se fait dans Sion : les
    // serveurs hybrides (Continuwuity) proposent les deux.
    if portes.is_empty() && page.as_ref().is_some_and(|p| p.creation) {
        portes.push(Porte::page(GenrePorte::Navigateur));
    }
    let refus = portes.is_empty().then(|| {
        if suites.as_array().is_some_and(|s| !s.is_empty()) { Refus::EtapeInconnue } else { Refus::Fermee }
    });
    Entrees {
        joignable: true,
        logiciel: si_ok(version).as_ref().and_then(logiciel_serveur),
        connexion,
        portes,
        refus,
        page: page.and_then(|p| p.domaine),
        politique: si_ok(politique).map_or_else(PolitiqueMotDePasse::default, |c| PolitiqueMotDePasse::lire(&c)),
        conditions: lire_conditions(&params),
    }
}

// ── Identifiant ─────────────────────────────────────────────────────────────

/// Partie locale d'un compte à créer : « @Léa:serveur » → « léa », « Narkow »
/// → « narkow ». Les claviers de téléphone mettent une majuscule au début, que
/// le serveur refuse (M_INVALID_USERNAME).
pub fn nom_inscription(identifiant: &str) -> String {
    identifiant.trim().trim_start_matches('@').split(':').next().unwrap_or_default().to_lowercase()
}

/// Caractères refusés dans un nouvel identifiant (spec, « user identifiers »),
/// une fois chacun, dans l'ordre de saisie.
pub fn caracteres_refuses(nom: &str) -> Vec<char> {
    let mut refuses = Vec::new();
    for c in nom.chars() {
        let permis = c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '=' | '-' | '/' | '+');
        if !permis && !refuses.contains(&c) {
            refuses.push(c);
        }
    }
    refuses
}

/// Une adresse e-mail a l'air complète. Volontairement large (`+`, points,
/// accents, sous-domaines) : c'est le lien reçu qui la vérifie.
pub fn courriel_complet(adresse: &str) -> bool {
    let adresse = adresse.trim();
    let Some((nom, domaine)) = adresse.split_once('@') else { return false };
    let morceaux: Vec<&str> = domaine.split('.').collect();
    !nom.is_empty()
        && !adresse.chars().any(char::is_whitespace)
        && !domaine.contains('@')
        && morceaux.len() >= 2
        && morceaux.iter().all(|m| !m.is_empty())
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Disponibilite {
    Libre,
    Pris,
    /// Refusé par une règle propre au serveur.
    Refuse { message: String },
    /// Le serveur n'a pas su répondre : l'inscription tranchera.
    Inconnue,
}

fn lire_disponibilite(r: &ReponseServeur) -> Disponibilite {
    match r.corps.get("errcode").and_then(Value::as_str) {
        Some("M_USER_IN_USE" | "M_EXCLUSIVE") => Disponibilite::Pris,
        Some("M_INVALID_USERNAME") => {
            Disponibilite::Refuse { message: r.corps["error"].as_str().unwrap_or("M_INVALID_USERNAME").to_owned() }
        }
        None if r.status == 200 && r.corps["available"] == true => Disponibilite::Libre,
        _ => Disponibilite::Inconnue,
    }
}

async fn demander_disponibilite(base: &str, nom: &str) -> Resultat<ReponseServeur> {
    let url = Url::parse_with_params(&format!("{base}/_matrix/client/v3/register/available"), &[("username", nom)])
        .map_err(|e| Erreur::Autre(e.to_string()))?;
    http("GET", url.as_str(), None, None).await
}

/// Réponse de `/register/available` : un refus explicite (nom pris, mal formé,
/// réservé) arrête l'inscription avant le token ; un serveur qui ne connaît
/// pas la route laisse l'inscription trancher.
fn nom_disponible(r: &ReponseServeur) -> Resultat<()> {
    match r.corps.get("errcode").and_then(Value::as_str) {
        Some(code @ ("M_USER_IN_USE" | "M_INVALID_USERNAME" | "M_EXCLUSIVE" | "M_FORBIDDEN")) => Err(Erreur::Autre(format!(
            "{code} {}",
            r.corps.get("error").and_then(Value::as_str).unwrap_or("nom refusé")
        ))),
        _ => Ok(()),
    }
}

// ── Création du compte, étape par étape ─────────────────────────────────────

/// Ce que la personne a rempli pour créer son compte.
#[derive(Clone, Default)]
pub struct DemandeInscription {
    pub identifiant: String,
    pub mot_de_passe: String,
    pub jeton: Option<String>,
    pub courriel: Option<String>,
    pub conditions_acceptees: bool,
}

impl DemandeInscription {
    pub fn par_jeton(identifiant: &str, mot_de_passe: &str, jeton: &str) -> Self {
        Self {
            identifiant: identifiant.to_owned(),
            mot_de_passe: mot_de_passe.to_owned(),
            jeton: Some(jeton.to_owned()),
            ..Self::default()
        }
    }
}

/// Réponse à une étape.
#[derive(Clone, Debug, PartialEq)]
enum Issue {
    /// Compte créé.
    Cree,
    /// Étape admise, il en reste.
    Suite { session: String, suites: Value, faites: Vec<String> },
    Refus { code: String, message: String },
}

impl Issue {
    /// 200 = compte créé, 401 + session sans erreur = étape suivante. Un 401
    /// qui porte `errcode` est une étape refusée (spec, User-Interactive
    /// Authentication) ; le reste est une erreur.
    fn lire(r: &ReponseServeur) -> Self {
        let code = r.corps.get("errcode").and_then(Value::as_str);
        match (r.status, r.corps.get("session").and_then(Value::as_str), code) {
            (200, _, _) => Self::Cree,
            (401, Some(session), None) => Self::Suite {
                session: session.to_owned(),
                suites: r.corps.get("flows").cloned().unwrap_or(Value::Null),
                faites: r.corps["completed"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect(),
            },
            _ => Self::Refus {
                code: code.unwrap_or("M_UNKNOWN").to_owned(),
                message: r.corps.get("error").and_then(Value::as_str).unwrap_or("inscription refusée").to_owned(),
            },
        }
    }

    /// Session de l'étape suivante, `None` si le compte est créé.
    fn suivante(self) -> Resultat<Option<String>> {
        match self {
            Self::Cree => Ok(None),
            Self::Suite { session, .. } => Ok(Some(session)),
            Self::Refus { code, message } => Err(Erreur::Autre(format!("{code} {message}"))),
        }
    }
}

/// Suite à mener avec ce que la personne a donné : celle qui s'en sert le
/// plus, puis la plus courte.
fn choisir_suite(suites: &Value, demande: &DemandeInscription) -> Option<Exigences> {
    let (jeton, courriel) = (demande.jeton.is_some(), demande.courriel.is_some());
    suites
        .as_array()?
        .iter()
        .filter_map(Exigences::de_la_suite)
        .filter(|e| (!e.jeton || jeton) && (!e.courriel || courriel) && (!e.conditions || demande.conditions_acceptees))
        .min_by_key(|e| (e.jeton != jeton, e.courriel != courriel, e.captcha, e.nombre()))
}

/// L'étape de l'e-mail attend encore que la personne ouvre le lien.
fn courriel_en_attente(code: &str) -> bool {
    matches!(code, "M_UNAUTHORIZED" | "M_THREEPID_AUTH_FAILED" | "M_THREEPID_NOT_FOUND" | "M_LIMIT_EXCEEDED")
}

/// Token refusé : Continuwuity répond M_FORBIDDEN, Synapse M_UNAUTHORIZED,
/// que rien ne distinguerait d'un autre refus.
fn refus_du_token(e: Erreur) -> Erreur {
    match e {
        Erreur::Autre(texte) if texte.starts_with("M_FORBIDDEN") || texte.starts_with("M_UNAUTHORIZED") => {
            Erreur::Autre(format!("M_INVALID_TOKEN {}", texte.split_once(' ').map_or("", |(_, message)| message)))
        }
        autre => autre,
    }
}

struct Inscription<'a> {
    base: String,
    corps: Value,
    passage: &'a Passage,
}

impl Inscription<'_> {
    async fn etape(&self, auth: Option<Value>) -> Resultat<Issue> {
        let mut corps = self.corps.clone();
        if let Some(auth) = auth {
            corps["auth"] = auth;
        }
        let r = http("POST", &format!("{}/_matrix/client/v3/register", self.base), None, Some(&corps)).await?;
        Ok(Issue::lire(&r))
    }

    /// Fait envoyer (ou renvoyer) l'e-mail ; rend l'identifiant de l'essai.
    async fn envoyer_courriel(&self, adresse: &str, secret: &str, essai: u32) -> Resultat<String> {
        let corps = json!({ "client_secret": secret, "email": adresse, "send_attempt": essai });
        let url = format!("{}/_matrix/client/v3/register/email/requestToken", self.base);
        let r = http("POST", &url, None, Some(&corps)).await?;
        match r.corps["sid"].as_str() {
            Some(sid) if r.status == 200 => Ok(sid.to_owned()),
            _ => Err(Erreur::Autre(format!(
                "{} {}",
                r.corps["errcode"].as_str().unwrap_or("M_UNKNOWN"),
                r.corps["error"].as_str().unwrap_or("e-mail non envoyé")
            ))),
        }
    }

    async fn confirmer_courriel(&self, adresse: &str, session: &str) -> Resultat<Option<String>> {
        let secret = session::phrase_aleatoire()?;
        let mut envois = 1;
        let mut sid = self.envoyer_courriel(adresse, &secret, envois).await?;
        let suivi = |envois| SuiviEntree::Courriel { adresse: adresse.to_owned(), envois };
        self.passage.suivi.send_replace(suivi(envois));
        loop {
            if let Either::Right(_) = select(pin!(tokio::time::sleep(PAUSE_ETAPE)), pin!(self.passage.renvois.notified())).await {
                match self.envoyer_courriel(adresse, &secret, envois + 1).await {
                    Ok(nouveau) => {
                        sid = nouveau;
                        envois += 1;
                        self.passage.suivi.send_replace(suivi(envois));
                    }
                    Err(e) => log::warn!("[Sion][matrix] e-mail d'inscription non renvoyé : {e}"),
                }
                continue;
            }
            let preuve = json!({ "sid": sid, "client_secret": secret });
            let auth = json!({ "type": ETAPE_COURRIEL, "threepid_creds": preuve, "session": session });
            match self.etape(Some(auth)).await {
                Ok(Issue::Refus { code, .. }) if courriel_en_attente(&code) => {}
                Ok(issue) => return issue.suivante(),
                // Coupure passagère : la personne est peut-être dans sa boîte mail.
                Err(e) => log::warn!("[Sion][matrix] e-mail d'inscription, relecture impossible : {e}"),
            }
        }
    }

    async fn passer_captcha(&self, session: &str) -> Resultat<Option<String>> {
        let url = page_de_secours(&self.base, ETAPE_CAPTCHA, session)
            .ok_or_else(|| Erreur::Autre("page du captcha introuvable".into()))?;
        self.passage.suivi.send_replace(SuiviEntree::Page { url: url.into(), motif: MotifPage::Captcha });
        loop {
            tokio::time::sleep(PAUSE_ETAPE).await;
            match self.etape(Some(json!({ "session": session }))).await {
                Ok(Issue::Suite { faites, .. }) if !faites.iter().any(|e| e == ETAPE_CAPTCHA) => {}
                Ok(Issue::Refus { code, .. }) if code == "M_LIMIT_EXCEEDED" => {}
                Ok(issue) => return issue.suivante(),
                Err(e) => log::warn!("[Sion][matrix] captcha, relecture impossible : {e}"),
            }
        }
    }

    async fn mener(&self, demande: &DemandeInscription) -> Resultat<()> {
        let premiere = self.etape(None).await?;
        let (session, suites) = match premiere {
            Issue::Suite { session, suites, .. } => (session, suites),
            // Continuwuity ferme l'inscription quand plus aucun token ne vaut.
            autre if demande.jeton.is_some() => return autre.suivante().map(|_| ()).map_err(refus_du_token),
            autre => return autre.suivante().map(|_| ()),
        };
        let Some(exigences) = choisir_suite(&suites, demande) else {
            return Err(Erreur::Autre("M_SION_ETAPES le serveur a changé ses conditions d'inscription".into()));
        };
        if demande.jeton.is_some() && !exigences.jeton {
            return Err(Erreur::Autre("M_INVALID_TOKEN le serveur ne prend plus de token".into()));
        }
        let mut session = Some(session);
        if let (true, Some(s)) = (exigences.conditions, session.clone()) {
            session = self.etape(Some(json!({ "type": ETAPE_CONDITIONS, "session": s }))).await?.suivante()?;
        }
        if let (true, Some(s), Some(adresse)) = (exigences.courriel, session.clone(), demande.courriel.as_deref()) {
            session = self.confirmer_courriel(adresse.trim(), &s).await?;
        }
        if let (true, Some(s)) = (exigences.captcha, session.clone()) {
            session = self.passer_captcha(&s).await?;
        }
        if let (true, Some(s), Some(jeton)) = (exigences.jeton, session.clone(), demande.jeton.as_deref()) {
            let auth = json!({ "type": ETAPE_TOKEN, "token": jeton.trim(), "session": s });
            session = self.etape(Some(auth)).await?.suivante().map_err(refus_du_token)?;
        }
        if let Some(s) = session {
            if self.etape(Some(json!({ "type": ETAPE_FACTICE, "session": s }))).await?.suivante()?.is_some() {
                return Err(Erreur::Autre("inscription incomplète : étapes inattendues".into()));
            }
        }
        Ok(())
    }
}

// ── Suivi, annulation et retour du navigateur ───────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MotifPage {
    Connexion,
    Inscription,
    Captcha,
}

/// Où en est l'entrée quand elle attend la personne.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum SuiviEntree {
    #[default]
    Repos,
    /// Page à ouvrir dans le navigateur. L'adresse ne se journalise pas.
    Page { url: String, motif: MotifPage },
    /// Lien envoyé ; `envois` compte l'original et les renvois.
    Courriel { adresse: String, envois: u32 },
    /// QR code à scanner avec un téléphone déjà connecté (`connexion_qr`).
    Qr { octets: Vec<u8> },
    /// Scanné : le code à deux chiffres du téléphone est attendu.
    QrCode,
    /// La personne accepte sur la page ouverte par le téléphone, qui peut
    /// montrer ce `code` : il doit être le même.
    QrAutorisation { code: String },
    /// Accepté : session et clés arrivent.
    QrFinalisation,
}

struct RetourAttendu {
    /// Aléa propre à Sion, pour le SSO dont le protocole n'en a pas : sans
    /// lui, une page web pourrait connecter Sion au compte d'un autre.
    suivi: Option<String>,
    envoi: oneshot::Sender<String>,
}

#[derive(Default)]
pub(crate) struct Passage {
    suivi: watch::Sender<SuiviEntree>,
    annulations: watch::Sender<u64>,
    renvois: Notify,
    retour: std::sync::Mutex<Option<RetourAttendu>>,
    /// Tenu tant qu'une page OAuth attend : son client a déjà ouvert les
    /// magasins SQLite, qu'une autre connexion devra effacer.
    pub(crate) magasins: Mutex<()>,
    /// Attend le code lu sur le téléphone (`connexion_qr`).
    pub(crate) code_qr: std::sync::Mutex<Option<matrix_sdk::authentication::oauth::qrcode::CheckCodeSender>>,
}

impl Passage {
    fn attendre_retour(&self, suivi: Option<String>) -> oneshot::Receiver<String> {
        let (envoi, reception) = oneshot::channel();
        *self.retour.lock().unwrap() = Some(RetourAttendu { suivi, envoi });
        reception
    }

    pub(crate) fn suivre(&self, etape: SuiviEntree) {
        self.suivi.send_replace(etape);
    }

    pub(crate) fn annuler(&self) {
        self.annulations.send_modify(|n| *n += 1);
    }

    /// Mène `travail`, sauf annulation ou abandon par la personne.
    pub(crate) async fn annulable<T>(&self, travail: impl Future<Output = Resultat<T>>) -> Resultat<T> {
        let mut annulations = self.annulations.subscribe();
        // Un renvoi demandé pendant un essai précédent ne vaut plus.
        let _ = futures_util::FutureExt::now_or_never(self.renvois.notified());
        let borne = tokio::time::timeout(DELAI_PERSONNE, travail);
        let resultat = match select(pin!(borne), pin!(annulations.changed())).await {
            Either::Left((Ok(resultat), _)) => resultat,
            Either::Left((Err(_), _)) => Err(Erreur::Autre("M_SION_DELAI délai dépassé".into())),
            Either::Right(_) => Err(Erreur::Annulee),
        };
        self.retour.lock().unwrap().take();
        self.suivi.send_replace(SuiviEntree::Repos);
        resultat
    }
}

/// Par où entrer sur la page du serveur.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EntreeNavigateur {
    /// OAuth 2.0 ; `creer` ouvre directement la création de compte.
    Serveur { creer: bool },
    /// SSO classique, avec ou sans fournisseur choisi dans Sion.
    Fournisseur { id: Option<String>, creer: bool },
}

/// Par où la page rend la main à Sion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Retour {
    /// Adresse locale (ordinateur) ; `titre` et `texte` s'affichent dans le
    /// navigateur une fois l'entrée faite.
    Local { titre: String, texte: String },
    /// Lien de l'application (Android), transmis par
    /// [`CoeurMatrix::recevoir_retour`].
    Application,
}

/// Écoute locale : une seule adresse, une seule réponse utile, puis fermée.
struct EcouteLocale {
    adresse: Url,
    tache: tokio::task::JoinHandle<()>,
}

impl Drop for EcouteLocale {
    fn drop(&mut self) {
        self.tache.abort();
    }
}

fn echapper_html(texte: &str) -> String {
    texte.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Page montrée au retour. Le script retire le code de l'adresse, qui sinon
/// resterait dans l'historique du navigateur.
fn page_de_retour(titre: &str, texte: &str) -> String {
    let (titre, texte) = (echapper_html(titre), echapper_html(texte));
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\">\
         <meta name=\"color-scheme\" content=\"dark\"><title>{titre}</title><style>body{{margin:0;min-height:100vh;display:flex;\
         flex-direction:column;align-items:center;justify-content:center;gap:8px;background:#111318;color:#e2e2e6;\
         font:16px/1.5 system-ui,sans-serif;text-align:center;padding:24px;box-sizing:border-box}}h1{{margin:0;font-size:24px}}\
         p{{margin:0;color:#c3c6cf}}</style></head><body><h1>{titre}</h1><p>{texte}</p>\
         <script>history.replaceState(null,\"\",\"/\")</script></body></html>"
    )
}

/// Cible de la première ligne d'une requête (`GET /?code=… HTTP/1.1`), si
/// c'est bien le retour attendu.
fn cible_du_retour<'a>(ligne: &'a str, chemin: &str) -> Option<&'a str> {
    let mut morceaux = ligne.split_ascii_whitespace();
    let (methode, cible) = (morceaux.next()?, morceaux.next()?);
    let (page, requete) = cible.split_once('?')?;
    let utile = requete.split('&').any(|p| ["code=", "error=", "loginToken="].iter().any(|cle| p.starts_with(cle)));
    (methode == "GET" && page == chemin && utile).then_some(cible)
}

async fn repondre_au_navigateur(mut flux: tokio::net::TcpStream, chemin: &str, page: &str) -> Option<String> {
    let mut lu = Vec::new();
    let mut tampon = [0u8; 2048];
    while !lu.windows(4).any(|f| f == b"\r\n\r\n") {
        let n = flux.read(&mut tampon).await.ok()?;
        if n == 0 || lu.len() > 16 * 1024 {
            return None;
        }
        lu.extend_from_slice(&tampon[..n]);
    }
    let texte = String::from_utf8_lossy(&lu);
    let cible = cible_du_retour(texte.lines().next()?, chemin).map(str::to_owned);
    let (statut, corps) = if cible.is_some() { ("200 OK", page) } else { ("404 Not Found", "") };
    let reponse = format!(
        "HTTP/1.1 {statut}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\n\
         Referrer-Policy: no-referrer\r\nConnection: close\r\n\r\n{corps}",
        corps.len()
    );
    let _ = flux.write_all(reponse.as_bytes()).await;
    let _ = flux.shutdown().await;
    cible
}

async fn ecouter_retour(chemin: String, page: String, envoi: oneshot::Sender<String>) -> Resultat<EcouteLocale> {
    let ecoute = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let origine = format!("http://{}", ecoute.local_addr()?);
    let adresse = Url::parse(&format!("{origine}{chemin}")).map_err(|e| Erreur::Autre(e.to_string()))?;
    let tache = tokio::spawn(async move {
        // Les navigateurs ouvrent des connexions d'avance, sans rien demander :
        // chacune est servie à part, aucune ne retient les suivantes.
        let (trouve, mut trouvees) = tokio::sync::mpsc::channel(1);
        let mut connexions = tokio::task::JoinSet::new();
        let cible = loop {
            let accueil = pin!(ecoute.accept());
            match select(accueil, pin!(trouvees.recv())).await {
                Either::Left((Ok((flux, _)), _)) => {
                    let (chemin, page, trouve) = (chemin.clone(), page.clone(), trouve.clone());
                    connexions.spawn(async move {
                        let delai = Duration::from_secs(30);
                        if let Ok(Some(cible)) = tokio::time::timeout(delai, repondre_au_navigateur(flux, &chemin, &page)).await {
                            let _ = trouve.send(cible).await;
                        }
                    });
                }
                Either::Left((Err(e), _)) => {
                    log::warn!("[Sion][matrix] écoute locale : {e}");
                    tokio::time::sleep(Duration::from_millis(200)).await;
                }
                Either::Right((cible, _)) => break cible,
            }
        };
        if let Some(cible) = cible {
            let _ = envoi.send(format!("{origine}{cible}"));
        }
    });
    Ok(EcouteLocale { adresse, tache })
}

/// Présentation de Sion à un serveur OAuth. L'adresse locale s'annonce sans
/// port : le vrai, tiré à chaque fois, est accepté à l'usage (RFC 8252).
pub(crate) fn presentation_client(entrees: Vec<OAuthGrantType>) -> Resultat<Raw<ClientMetadata>> {
    let accueil = Url::parse(PAGE_CLIENT).map_err(|e| Erreur::Autre(e.to_string()))?;
    let mut client = ClientMetadata::new(
        ApplicationType::Native,
        entrees,
        Localized::new(accueil, []),
    );
    client.client_name = Some(Localized::new("Sion".to_owned(), []));
    Ok(Raw::new(&client)?)
}

fn parametre(url: &Url, cle: &str) -> Option<String> {
    url.query_pairs().find(|(nom, _)| nom == cle).map(|(_, valeur)| valeur.into_owned())
}

/// Refus donné par la page elle-même (« annuler », compte bloqué…).
fn refus_de_la_page(retour: &Url) -> Option<Erreur> {
    let code = parametre(retour, "error")?;
    let detail = parametre(retour, "error_description").unwrap_or(code);
    Some(Erreur::Autre(format!("M_SION_NAVIGATEUR {}", detail.chars().take(200).collect::<String>())))
}

/// Ce que la personne veut faire de son compte sur la page du serveur.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActionCompte {
    /// Profil et mot de passe.
    Profil,
    SupprimerAppareil(String),
    SupprimerCompte,
}

impl CoeurMatrix {
    /// Ce qu'un serveur propose pour entrer. Ne rend jamais d'erreur : un
    /// serveur muet est `joignable: false`.
    pub async fn sonder_entrees(serveur: &str) -> Entrees {
        Box::pin(sonder(serveur)).await
    }

    /// L'identifiant est-il encore libre ? Une panne vaut « on ne sait pas ».
    pub async fn verifier_nom(serveur: &str, nom: &str) -> Disponibilite {
        let Ok(base) = adresse_serveur(serveur).await else { return Disponibilite::Inconnue };
        match demander_disponibilite(&base, nom).await {
            Ok(r) => lire_disponibilite(&r),
            Err(_) => Disponibilite::Inconnue,
        }
    }

    /// Validité d'un token d'inscription avant de créer le compte
    /// (`m.login.registration_token/validity`). Une erreur veut dire « pas
    /// vérifiable ici » : l'inscription tranchera.
    pub async fn jeton_inscription_valide(serveur: &str, jeton: &str) -> Resultat<bool> {
        let base = adresse_serveur(serveur).await?;
        let url = format!("{base}/_matrix/client/v1/register/m.login.registration_token/validity");
        let url = Url::parse_with_params(&url, &[("token", jeton)]).map_err(|e| Erreur::Autre(e.to_string()))?;
        let r = http("GET", url.as_str(), None, None).await?;
        match (r.status, r.corps.get("valid").and_then(Value::as_bool)) {
            (200, Some(valide)) => Ok(valide),
            _ => Err(Erreur::Autre(format!(
                "{} {}",
                r.corps.get("errcode").and_then(Value::as_str).unwrap_or("M_UNKNOWN"),
                r.corps.get("error").and_then(Value::as_str).unwrap_or("vérification indisponible")
            ))),
        }
    }

    /// Règles de mot de passe du serveur de la session en cours.
    pub async fn politique_mot_de_passe(&self) -> PolitiqueMotDePasse {
        let Some(client) = self.client().await else { return PolitiqueMotDePasse::default() };
        let base = client.homeserver().to_string();
        let url = format!("{}/_matrix/client/v3/password_policy", base.trim_end_matches('/'));
        si_ok(facultatif("GET", url, None).await).map_or_else(PolitiqueMotDePasse::default, |c| PolitiqueMotDePasse::lire(&c))
    }

    /// Entrée en attente d'une personne : page à ouvrir, e-mail à confirmer.
    pub fn suivi_entree(&self) -> watch::Receiver<SuiviEntree> {
        self.passage.suivi.subscribe()
    }

    /// Abandonne l'entrée en cours ; elle rend [`Erreur::Annulee`].
    pub fn annuler_entree(&self) {
        self.passage.annuler();
    }

    pub fn renvoyer_courriel(&self) {
        self.passage.renvois.notify_one();
    }

    /// Lien d'application reçu du navigateur. `false` si aucune entrée ne
    /// l'attend.
    pub fn recevoir_retour(&self, lien: &str) -> bool {
        let Some(url) = lien.starts_with(RETOUR_APPLICATION).then(|| Url::parse(lien).ok()).flatten() else { return false };
        let mut garde = self.passage.retour.lock().unwrap();
        let attendu = garde.as_ref().is_some_and(|r| r.suivi.is_none() || r.suivi == parametre(&url, "suivi"));
        attendu && garde.take().is_some_and(|r| r.envoi.send(lien.to_owned()).is_ok())
    }

    /// Crée un compte puis ouvre une session comme nouvel appareil.
    /// L'inscription elle-même n'en crée pas (`inhibit_login`) : elle
    /// laisserait un appareil orphelin.
    pub async fn inscrire(&self, serveur: &str, demande: DemandeInscription) -> Resultat<()> {
        Box::pin(self.inscrire_(serveur, demande)).await
    }

    async fn inscrire_(&self, serveur: &str, demande: DemandeInscription) -> Resultat<()> {
        let nom = nom_inscription(&demande.identifiant);
        let creation = async {
            if demande.mot_de_passe.chars().count() < LONGUEUR_MOT_DE_PASSE {
                return Err(Erreur::Autre("M_PASSWORD_TOO_SHORT mot de passe trop court".into()));
            }
            let base = adresse_serveur(serveur).await?;
            // Continuwuity consomme le token avant de vérifier le nom : un nom
            // pris ou mal formé brûlerait l'invitation sans créer de compte.
            if let Ok(r) = demander_disponibilite(&base, &nom).await {
                nom_disponible(&r)?;
            }
            let corps = json!({ "username": nom, "password": demande.mot_de_passe, "inhibit_login": true });
            Inscription { base, corps, passage: &self.passage }.mener(&demande).await
        };
        self.passage.annulable(creation).await?;
        self.connecter(serveur, &nom, &demande.mot_de_passe).await
    }

    /// Entre par la page du serveur ou d'un fournisseur, et revient avec une
    /// session ouverte.
    pub async fn entrer_par_navigateur(&self, serveur: &str, entree: EntreeNavigateur, retour: Retour) -> Resultat<()> {
        match entree {
            EntreeNavigateur::Serveur { creer } => Box::pin(self.entrer_par_oauth(serveur, creer, retour)).await,
            EntreeNavigateur::Fournisseur { id, creer } => {
                Box::pin(self.entrer_par_fournisseur(serveur, id.as_deref(), creer, retour)).await
            }
        }
    }

    /// Prépare le retour : l'adresse à donner à la page, ce qui la fait
    /// revenir, et l'écoute locale à garder ouverte.
    async fn preparer_retour(&self, retour: Retour, suivi: Option<String>) -> Resultat<(Url, oneshot::Receiver<String>, Option<EcouteLocale>)> {
        match retour {
            Retour::Local { titre, texte } => {
                let (envoi, reception) = oneshot::channel();
                let chemin = suivi.map_or_else(|| "/".to_owned(), |s| format!("/{s}"));
                let ecoute = ecouter_retour(chemin, page_de_retour(&titre, &texte), envoi).await?;
                Ok((ecoute.adresse.clone(), reception, Some(ecoute)))
            }
            Retour::Application => {
                let adresse = match &suivi {
                    Some(suivi) => Url::parse_with_params(RETOUR_APPLICATION, &[("suivi", suivi)]),
                    None => Url::parse(RETOUR_APPLICATION),
                }
                .map_err(|e| Erreur::Autre(e.to_string()))?;
                Ok((adresse, self.passage.attendre_retour(suivi), None))
            }
        }
    }

    async fn retour_de_la_page(&self, url: String, creer: bool, reception: oneshot::Receiver<String>) -> Resultat<Url> {
        if adresse_web(&url).is_none() {
            return Err(Erreur::Autre("le serveur donne une adresse de connexion invalide".into()));
        }
        let motif = if creer { MotifPage::Inscription } else { MotifPage::Connexion };
        self.passage.suivi.send_replace(SuiviEntree::Page { url, motif });
        let retour = reception.await.map_err(|_| Erreur::Annulee)?;
        let retour = Url::parse(&retour).map_err(|_| Erreur::Autre("retour du navigateur illisible".into()))?;
        match refus_de_la_page(&retour) {
            Some(refus) => Err(refus),
            None => Ok(retour),
        }
    }

    async fn entrer_par_fournisseur(&self, serveur: &str, id: Option<&str>, creer: bool, retour: Retour) -> Resultat<()> {
        let attente = async {
            let base = adresse_serveur(serveur).await?;
            let suivi = session::phrase_aleatoire()?;
            let (adresse, reception, _ecoute) = self.preparer_retour(retour, Some(suivi)).await?;
            let mut page = Url::parse(&format!("{base}/_matrix/client/v3/login/sso/redirect")).map_err(|e| Erreur::Autre(e.to_string()))?;
            if let Some(id) = id {
                page.path_segments_mut().map_err(|()| Erreur::Autre("adresse de serveur invalide".into()))?.push(id);
            }
            page.query_pairs_mut()
                .append_pair("redirectUrl", adresse.as_str())
                .append_pair("action", if creer { "register" } else { "login" });
            let retour = self.retour_de_la_page(page.into(), creer, reception).await?;
            parametre(&retour, "loginToken").ok_or_else(|| Erreur::Autre("le navigateur est revenu sans autorisation".into()))
        };
        let jeton = self.passage.annulable(attente).await?;
        self.connecter_par_jeton(serveur, &jeton).await
    }

    async fn entrer_par_oauth(&self, serveur: &str, creer: bool, retour: Retour) -> Resultat<()> {
        // Une page restée ouverte d'un essai précédent tient les magasins.
        self.passage.annuler();
        let _magasins = self.passage.magasins.lock().await;
        drop(self.repartir_a_neuf().await?);
        let phrase = session::phrase_aleatoire()?;
        let mut ouvert: Option<Client> = None;
        let attente = async {
            let client = ouvert.insert(self.construire_oauth(serveur, &phrase).await?).clone();
            let (adresse, reception, _ecoute) = self.preparer_retour(retour, None).await?;
            let mut annoncee = adresse.clone();
            // Refusé seulement par les adresses sans hôte, qui n'ont pas de port.
            let _ = annoncee.set_port(None);
            let mut page = client.oauth().login(adresse, None, Some(presentation_client(vec![OAuthGrantType::AuthorizationCode { redirect_uris: vec![annoncee] }])?.into()), None);
            if creer {
                page = page.prompt(vec![Prompt::Create]);
            }
            let page = page.build().await.map_err(|e| Erreur::Autre(format!("M_SION_NAVIGATEUR {e}")))?;
            let retour = self.retour_de_la_page(page.url.into(), creer, reception).await?;
            Ok((client, retour))
        };
        match self.passage.annulable(attente).await {
            Ok((client, retour)) => self.ouvrir_session_oauth(client, retour, phrase).await,
            Err(e) => {
                self.abandonner_connexion(ouvert, &e).await;
                Err(e)
            }
        }
    }

    /// Page du serveur pour gérer ce compte, quand la session est passée par
    /// le navigateur : son mot de passe et ses appareils n'existent que là.
    /// `None` pour une session par mot de passe.
    pub async fn page_compte(&self, action: ActionCompte) -> Resultat<Option<String>> {
        Box::pin(self.page_compte_(action)).await
    }

    async fn page_compte_(&self, action: ActionCompte) -> Resultat<Option<String>> {
        let client: Client = self.client().await.ok_or(Erreur::PasDeSession)?;
        if client.oauth().client_id().is_none() {
            return Ok(None);
        }
        let page = client.oauth().server_metadata().await.map_err(|e| Erreur::Autre(e.to_string()))?;
        let appareil: OwnedDeviceId;
        let action = match action {
            ActionCompte::Profil => AccountManagementActionData::Profile,
            ActionCompte::SupprimerCompte => AccountManagementActionData::AccountDeactivate,
            ActionCompte::SupprimerAppareil(id) => {
                appareil = OwnedDeviceId::from(id);
                AccountManagementActionData::DeviceDelete(DeviceDeleteData::new(&appareil))
            }
        };
        page.account_management_url_with_action(action)
            .filter(|url| matches!(url.scheme(), "https" | "http"))
            .map(|url| Some(url.to_string()))
            .ok_or_else(|| Erreur::Autre("M_SION_PAGE_COMPTE le serveur ne donne pas de page de gestion du compte".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex as Verrou};

    fn suites(etapes: &[&[&str]]) -> Value {
        Value::Array(etapes.iter().map(|e| json!({ "stages": e })).collect())
    }

    fn genres(suites: &Value, captcha: bool) -> Vec<GenrePorte> {
        portes_formulaire(suites, captcha).into_iter().map(|p| p.genre).collect()
    }

    #[test]
    fn une_porte_par_facon_d_entrer_vraiment_differente() {
        use GenrePorte::*;
        assert_eq!(genres(&suites(&[&[ETAPE_TOKEN]]), false), [Invitation]);
        assert_eq!(genres(&suites(&[&[ETAPE_FACTICE]]), false), [Libre]);
        // Synapse ajoute l'e-mail et le SMS facultatifs à l'inscription libre.
        let facultatifs = suites(&[&[ETAPE_FACTICE], &[ETAPE_COURRIEL], &["m.login.msisdn"], &["m.login.msisdn", ETAPE_COURRIEL]]);
        assert_eq!(genres(&facultatifs, false), [Libre]);
        // Libre et token : le token n'apporte rien.
        assert_eq!(genres(&suites(&[&[ETAPE_TOKEN], &[ETAPE_FACTICE]]), false), [Libre]);
        // Continuwuity avec ses deux suites : l'invitation passe devant.
        assert_eq!(genres(&suites(&[&[ETAPE_CONDITIONS, ETAPE_COURRIEL], &[ETAPE_TOKEN]]), false), [Invitation, Courriel]);
        // SMS obligatoire : Sion ne sait pas faire.
        assert_eq!(genres(&suites(&[&["m.login.msisdn"]]), true), []);
        assert_eq!(genres(&Value::Null, true), []);
        assert_eq!(genres(&json!([{ "autre": 1 }]), true), []);
    }

    #[test]
    fn le_captcha_ne_compte_que_si_le_serveur_a_une_page_pour_lui() {
        let captcha = suites(&[&[ETAPE_CAPTCHA, ETAPE_CONDITIONS, ETAPE_FACTICE]]);
        assert_eq!(genres(&captcha, false), []);
        let porte = portes_formulaire(&captcha, true)[0];
        assert_eq!(porte.genre, GenrePorte::Captcha);
        assert!(porte.exigences.conditions && !porte.exigences.jeton);
        let avec_token = suites(&[&[ETAPE_CAPTCHA], &[ETAPE_TOKEN]]);
        assert_eq!(genres(&avec_token, false), [GenrePorte::Invitation]);
        assert_eq!(genres(&avec_token, true), [GenrePorte::Invitation, GenrePorte::Captcha]);
    }

    #[test]
    fn la_suite_menee_se_sert_de_ce_que_la_personne_a_donne() {
        let deux = suites(&[&[ETAPE_CONDITIONS, ETAPE_COURRIEL], &[ETAPE_TOKEN]]);
        let jeton = DemandeInscription::par_jeton("neo", "x", "t");
        assert_eq!(choisir_suite(&deux, &jeton), Some(Exigences { jeton: true, ..Default::default() }));
        let courriel = DemandeInscription { courriel: Some("neo@exemple.org".into()), conditions_acceptees: true, ..Default::default() };
        assert_eq!(choisir_suite(&deux, &courriel), Some(Exigences { courriel: true, conditions: true, ..Default::default() }));
        // Conditions non acceptées : rien ne part en son nom.
        assert_eq!(choisir_suite(&deux, &DemandeInscription { conditions_acceptees: false, ..courriel }), None);
        assert_eq!(choisir_suite(&deux, &DemandeInscription::default()), None);
        // Token donné à un serveur qui offre aussi une suite plus courte.
        let mixte = suites(&[&[ETAPE_FACTICE], &[ETAPE_TOKEN, ETAPE_FACTICE]]);
        assert!(choisir_suite(&mixte, &jeton).unwrap().jeton);
    }

    #[test]
    fn la_connexion_suit_ce_que_le_serveur_annonce() {
        let mdp = json!({ "type": "m.login.password" });
        let page = PageServeur { domaine: Some("account.matrix.org".into()), creation: true };
        // Continuwuity hybride (sionchat.fr) : le mot de passe reste dans Sion.
        let hybride = json!({ "flows": [mdp, { "type": "m.login.application_service" }, { "type": "m.login.token", "get_login_token": true }] });
        assert_eq!(lire_connexion(&hybride, Some(&page)), EntreeConnexion { mot_de_passe: true, ..Default::default() });
        // matrix.org : comptes délégués, la page du serveur seule.
        let delegue = json!({ "flows": [mdp, { "type": "m.login.sso", "oauth_aware_preferred": true, "identity_providers": [] }] });
        assert_eq!(lire_connexion(&delegue, Some(&page)), EntreeConnexion { navigateur: true, ..Default::default() });
        // Continuwuity exclusif : plus de mot de passe du tout.
        assert!(lire_connexion(&json!({ "flows": [] }), Some(&page)).navigateur);
        // Synapse et ses fournisseurs, à côté du mot de passe.
        let synapse = json!({ "flows": [mdp, { "type": "m.login.sso", "identity_providers": [
            { "id": "oidc-keycloak", "name": "Keycloak" }, { "id": "oidc-github", "name": " " }, { "name": "sans id" }
        ] }] });
        let connexion = lire_connexion(&synapse, None);
        assert!(connexion.mot_de_passe && !connexion.navigateur);
        let noms: Vec<_> = connexion.fournisseurs.iter().map(|f| f.nom.as_deref().unwrap()).collect();
        assert_eq!(noms, ["Keycloak", "oidc-github"]);
        let cas = lire_connexion(&json!({ "flows": [{ "type": "m.login.sso" }] }), None);
        assert_eq!(cas.fournisseurs, [Fournisseur { id: None, nom: None }]);
    }

    #[test]
    fn conditions_et_page_du_serveur_ne_donnent_que_des_adresses_web() {
        let params = json!({ ETAPE_CONDITIONS: { "policies": {
            "confidentialite": { "version": "1", "en": { "name": "Terms", "url": "https://hs/en" }, "fr": { "name": "Conditions", "url": "https://hs/fr" } },
            "piege": { "version": "1", "en": { "name": "Terms", "url": "javascript:alert(1)" } }
        } } });
        let documents = lire_conditions(&params);
        assert_eq!(documents.len(), 1);
        assert_eq!(documents[0].pour("fr").unwrap().nom, "Conditions");
        assert_eq!(documents[0].pour("de").unwrap().url, "https://hs/en");
        assert!(lire_conditions(&Value::Null).is_empty());
        assert_eq!(lire_page(&json!({ "authorization_endpoint": "file:///etc/passwd" })), None);
        let page = lire_page(&json!({ "authorization_endpoint": "https://account.matrix.org/authorize", "prompt_values_supported": ["login", "create"] }));
        assert_eq!(page, Some(PageServeur { domaine: Some("account.matrix.org".into()), creation: true }));
        let hybride = lire_page(&json!({ "authorization_endpoint": "https://sionchat.fr/a", "prompt_values_supported": [] }));
        assert!(!hybride.unwrap().creation);
    }

    #[test]
    fn les_regles_de_mot_de_passe_sont_celles_de_sion_et_du_serveur() {
        let sion = PolitiqueMotDePasse::lire(&json!({}));
        assert_eq!(sion, PolitiqueMotDePasse::default());
        assert!(!sion.accepte("1234567") && sion.accepte("12345678"));
        assert!(sion.accepte("éàüöéàüö"), "les caractères comptent, pas les octets");
        assert!(!sion.accepte("éàüö"));
        // Un serveur plus souple ne descend pas sous le minimum de Sion.
        assert_eq!(PolitiqueMotDePasse::lire(&json!({ "m.minimum_length": 4 })).longueur, 8);
        let strict = PolitiqueMotDePasse::lire(&json!({
            "m.minimum_length": 12, "m.require_digit": true, "m.require_symbol": true, "m.require_lowercase": true, "m.require_uppercase": true
        }));
        assert!(strict.accepte("Matrice-verte-42"));
        let manques: Vec<_> = strict.verifier("matrice").into_iter().filter(|(_, ok)| !ok).map(|(r, _)| r).collect();
        use RegleMotDePasse::*;
        assert_eq!(manques, [Longueur, Chiffre, Symbole, Majuscule]);
    }

    #[test]
    fn identifiant_et_courriel_sont_controles_avant_l_envoi() {
        assert_eq!(nom_inscription(" Narkowmob "), "narkowmob");
        assert_eq!(nom_inscription("@Lea:sionchat.fr"), "lea");
        assert!(caracteres_refuses("neo._=-/+42").is_empty());
        assert_eq!(caracteres_refuses("néo né É"), ['é', ' ', 'É']);
        for bon in ["neo@exemple.org", "neo+sion@mail.exemple.co.uk", "o'neil.a-b@exemple.org", "néo@exemplé.fr", " neo@exemple.org "] {
            assert!(courriel_complet(bon), "{bon}");
        }
        for mauvais in ["", "neo", "neo@", "@exemple.org", "neo@exemple", "neo@exemple.", "neo@.org", "n eo@exemple.org", "a@b@exemple.org"] {
            assert!(!courriel_complet(mauvais), "{mauvais}");
        }
    }

    fn reponse(status: u16, corps: Value) -> ReponseServeur {
        ReponseServeur { status, corps }
    }

    #[test]
    fn un_nom_refuse_arrete_l_inscription_avant_le_token() {
        assert!(nom_disponible(&reponse(200, json!({ "available": true }))).is_ok());
        for code in ["M_USER_IN_USE", "M_INVALID_USERNAME", "M_EXCLUSIVE"] {
            let refus = nom_disponible(&reponse(400, json!({ "errcode": code, "error": "non" })));
            assert!(matches!(refus, Err(Erreur::Autre(ref t)) if t.starts_with(code)), "{code}");
        }
        // Route inconnue ou limite de débit : l'inscription tranchera.
        assert!(nom_disponible(&reponse(404, json!({ "errcode": "M_UNRECOGNIZED" }))).is_ok());
        assert!(nom_disponible(&reponse(429, json!({ "errcode": "M_LIMIT_EXCEEDED" }))).is_ok());
        assert_eq!(lire_disponibilite(&reponse(200, json!({ "available": true }))), Disponibilite::Libre);
        assert_eq!(lire_disponibilite(&reponse(400, json!({ "errcode": "M_USER_IN_USE" }))), Disponibilite::Pris);
        assert_eq!(lire_disponibilite(&reponse(429, json!({ "errcode": "M_LIMIT_EXCEEDED" }))), Disponibilite::Inconnue);
        assert_eq!(lire_disponibilite(&reponse(502, Value::Null)), Disponibilite::Inconnue);
    }

    #[test]
    fn une_etape_refusee_n_ouvre_pas_l_etape_suivante() {
        assert_eq!(Issue::lire(&reponse(200, json!({}))), Issue::Cree);
        let suite = json!({ "flows": [{ "stages": [ETAPE_TOKEN] }], "session": "s", "completed": ["m.login.terms"] });
        assert!(matches!(Issue::lire(&reponse(401, suite)), Issue::Suite { session, faites, .. } if session == "s" && faites == ["m.login.terms"]));
        // Token déjà servi : 401 avec session ET errcode.
        let refus = json!({ "errcode": "M_FORBIDDEN", "error": "Invalid registration token", "session": "s", "flows": [] });
        let refus = Issue::lire(&reponse(401, refus)).suivante();
        assert!(matches!(refus.map_err(refus_du_token), Err(Erreur::Autre(t)) if t == "M_INVALID_TOKEN Invalid registration token"));
        assert!(Issue::lire(&reponse(403, json!({ "errcode": "M_FORBIDDEN" }))).suivante().is_err());
        // Un nom pris au même moment ne se fait pas passer pour un token usé.
        assert!(matches!(refus_du_token(Erreur::Autre("M_USER_IN_USE pris".into())), Erreur::Autre(t) if t == "M_USER_IN_USE pris"));
    }

    // ── Face à un serveur factice ──────────────────────────────────────────

    type Requete = (String, String, Value);

    /// Serveur HTTP minimal : `repondre` reçoit méthode, chemin et corps.
    async fn serveur(repondre: impl Fn(&str, &str, &Value) -> (u16, Value) + Send + Sync + 'static) -> (String, Arc<Verrou<Vec<Requete>>>) {
        let ecoute = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", ecoute.local_addr().unwrap());
        let journal: Arc<Verrou<Vec<Requete>>> = Arc::default();
        let (repondre, notes) = (Arc::new(repondre), journal.clone());
        tokio::spawn(async move {
            loop {
                let (mut flux, _) = ecoute.accept().await.unwrap();
                let (repondre, notes) = (repondre.clone(), notes.clone());
                tokio::spawn(async move {
                    let mut lu = Vec::new();
                    let mut tampon = [0u8; 4096];
                    let (entete, corps) = loop {
                        let n = flux.read(&mut tampon).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        lu.extend_from_slice(&tampon[..n]);
                        let texte = String::from_utf8_lossy(&lu).into_owned();
                        let Some((entete, corps)) = texte.split_once("\r\n\r\n") else { continue };
                        let attendu = entete
                            .lines()
                            .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap()))
                            .unwrap_or(0);
                        if corps.len() >= attendu {
                            break (entete.to_owned(), corps.to_owned());
                        }
                    };
                    let mut ligne = entete.lines().next().unwrap().split(' ');
                    let (methode, chemin) = (ligne.next().unwrap().to_owned(), ligne.next().unwrap().to_owned());
                    let corps: Value = serde_json::from_str(&corps).unwrap_or(Value::Null);
                    let (statut, sortie) = repondre(&methode, &chemin, &corps);
                    notes.lock().unwrap().push((methode, chemin, corps));
                    let sortie = sortie.to_string();
                    let _ = flux
                        .write_all(format!("HTTP/1.1 {statut} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{sortie}", sortie.len()).as_bytes())
                        .await;
                });
            }
        });
        (base, journal)
    }

    fn etapes_passees(journal: &Verrou<Vec<Requete>>) -> Vec<String> {
        let journal = journal.lock().unwrap();
        journal.iter().filter_map(|(_, _, corps)| corps["auth"]["type"].as_str().map(str::to_owned)).collect()
    }

    #[tokio::test]
    async fn la_sonde_reunit_les_reponses_du_serveur() {
        let (base, _) = serveur(|methode, chemin, _| match (methode, chemin) {
            (_, "/_matrix/client/versions") => (200, json!({ "versions": ["v1.11"] })),
            (_, "/_matrix/federation/v1/version") => (200, json!({ "server": { "name": "Synapse", "version": "1.150.0" } })),
            (_, "/_matrix/client/v3/login") => (200, json!({ "flows": [{ "type": "m.login.password" }] })),
            ("POST", "/_matrix/client/v3/register") => (401, json!({
                "session": "s1", "flows": [{ "stages": [ETAPE_CAPTCHA, ETAPE_CONDITIONS, ETAPE_COURRIEL] }],
                "params": { ETAPE_CONDITIONS: { "policies": { "p": { "en": { "name": "Terms", "url": "https://hs/terms" } } } } }
            })),
            (_, "/_matrix/client/v3/password_policy") => (200, json!({ "m.minimum_length": 12 })),
            (_, "/_matrix/client/v3/auth/m.login.recaptcha/fallback/web?session=s1") => (200, json!({})),
            _ => (404, json!({ "errcode": "M_UNRECOGNIZED" })),
        })
        .await;
        let entrees = CoeurMatrix::sonder_entrees(&base).await;
        assert!(entrees.joignable && entrees.connexion.mot_de_passe && entrees.refus.is_none());
        assert_eq!(entrees.logiciel.as_deref(), Some("Synapse 1.150.0"));
        assert_eq!(entrees.portes, [Porte { genre: GenrePorte::Courriel, exigences: Exigences { jeton: false, courriel: true, captcha: true, conditions: true } }]);
        assert_eq!(entrees.politique.longueur, 12);
        assert_eq!(entrees.conditions.len(), 1);
        // La forme que lit Android.
        let v = serde_json::to_value(&entrees).unwrap();
        assert_eq!(v["portes"][0], json!({ "genre": "courriel", "jeton": false, "courriel": true, "captcha": true, "conditions": true }));
        assert_eq!(v["connexion"], json!({ "motDePasse": true, "navigateur": false, "fournisseurs": [] }));
        assert_eq!(v["conditions"][0]["langues"]["en"]["url"], "https://hs/terms");
    }

    #[tokio::test]
    async fn la_sonde_distingue_ferme_page_du_serveur_etape_inconnue_et_injoignable() {
        let sonder = |creation: bool, inscription: (u16, Value)| async move {
            let (base, _) = serveur(move |_, chemin, _| match chemin {
                "/_matrix/client/versions" => (200, json!({ "versions": ["v1.15"] })),
                "/_matrix/client/v3/register" => inscription.clone(),
                "/_matrix/client/v3/login" => (200, json!({ "flows": [{ "type": "m.login.password" }] })),
                "/_matrix/client/v1/auth_metadata" => {
                    (200, json!({ "authorization_endpoint": "https://compte.exemple.org/a", "prompt_values_supported": if creation { json!(["create"]) } else { json!([]) } }))
                }
                _ => (404, json!({})),
            })
            .await;
            CoeurMatrix::sonder_entrees(&base).await
        };
        let refus = || (403, json!({ "errcode": "M_FORBIDDEN" }));
        let ferme = sonder(false, refus()).await;
        assert_eq!((ferme.portes.len(), ferme.refus), (0, Some(Refus::Fermee)));
        // Ce que Sion disait fermé sur matrix.org : le compte s'y crée sur la page.
        let page = sonder(true, refus()).await;
        assert_eq!(page.portes, [Porte::page(GenrePorte::Navigateur)]);
        assert_eq!(page.page.as_deref(), Some("compte.exemple.org"));
        // Hybride : ce qui se fait dans Sion l'emporte.
        let hybride = sonder(true, (401, json!({ "session": "s", "flows": [{ "stages": [ETAPE_TOKEN] }] }))).await;
        assert_eq!(hybride.portes, [Porte::formulaire(Exigences { jeton: true, ..Default::default() })]);
        let sms = sonder(false, (401, json!({ "session": "s", "flows": [{ "stages": ["m.login.msisdn"] }] }))).await;
        assert_eq!(sms.refus, Some(Refus::EtapeInconnue));
        assert!(!CoeurMatrix::sonder_entrees("http://127.0.0.1:1").await.joignable);
    }

    fn inscription<'a>(base: &str, passage: &'a Passage) -> Inscription<'a> {
        Inscription { base: base.to_owned(), corps: json!({ "username": "neo" }), passage }
    }

    #[tokio::test]
    async fn le_token_passe_en_dernier_et_le_mail_attend_son_lien() {
        let essais = Arc::new(Verrou::new(0));
        let compteur = essais.clone();
        let faites: Arc<Verrou<Vec<String>>> = Arc::default();
        let (base, journal) = serveur(move |_, chemin, corps| {
            if chemin.ends_with("/register/email/requestToken") {
                return (200, json!({ "sid": format!("sid-{}", corps["send_attempt"]) }));
            }
            let mut faites = faites.lock().unwrap();
            let suite = |faites: &[String]| json!({ "session": "s", "flows": [{ "stages": [ETAPE_TOKEN, ETAPE_COURRIEL, ETAPE_CONDITIONS] }], "completed": faites });
            match corps["auth"]["type"].as_str() {
                None => {}
                Some(ETAPE_COURRIEL) => {
                    let mut essais = compteur.lock().unwrap();
                    *essais += 1;
                    if *essais < 3 {
                        return (401, json!({ "errcode": "M_THREEPID_AUTH_FAILED", "error": "pas encore", "session": "s" }));
                    }
                    faites.push(ETAPE_COURRIEL.into());
                }
                Some(etape) => faites.push(etape.to_owned()),
            }
            if faites.len() == 3 { (200, json!({ "user_id": "@neo:hs" })) } else { (401, suite(&faites)) }
        })
        .await;
        let passage = Passage::default();
        let suivi = passage.suivi.subscribe();
        let demande = DemandeInscription { courriel: Some(" neo+sion@exemple.org ".into()), conditions_acceptees: true, ..DemandeInscription::par_jeton("neo", "x", "t") };
        inscription(&base, &passage).mener(&demande).await.unwrap();
        assert_eq!(etapes_passees(&journal), [ETAPE_CONDITIONS, ETAPE_COURRIEL, ETAPE_COURRIEL, ETAPE_COURRIEL, ETAPE_TOKEN]);
        assert_eq!(*suivi.borrow(), SuiviEntree::Courriel { adresse: "neo+sion@exemple.org".into(), envois: 1 });
        assert_eq!(*essais.lock().unwrap(), 3);
    }

    #[tokio::test]
    async fn l_email_se_renvoie_et_l_attente_s_annule() {
        let (base, journal) = serveur(|_, chemin, corps| {
            if chemin.ends_with("/requestToken") {
                return (200, json!({ "sid": format!("sid-{}", corps["send_attempt"]) }));
            }
            match corps["auth"]["type"].as_str() {
                None => (401, json!({ "session": "s", "flows": [{ "stages": [ETAPE_COURRIEL] }] })),
                _ => (401, json!({ "errcode": "M_UNAUTHORIZED", "session": "s" })),
            }
        })
        .await;
        let passage = Arc::new(Passage::default());
        let mut suivi = passage.suivi.subscribe();
        let (tenu, adresse) = (passage.clone(), base.clone());
        let tache = tokio::spawn(async move {
            let demande = DemandeInscription { courriel: Some("neo@exemple.org".into()), ..Default::default() };
            tenu.annulable(inscription(&adresse, &tenu).mener(&demande)).await
        });
        suivi.wait_for(|s| matches!(s, SuiviEntree::Courriel { envois: 1, .. })).await.unwrap();
        passage.renvois.notify_one();
        suivi.wait_for(|s| matches!(s, SuiviEntree::Courriel { envois: 2, .. })).await.unwrap();
        passage.annuler();
        assert!(matches!(tache.await.unwrap(), Err(Erreur::Annulee)));
        assert_eq!(*passage.suivi.borrow(), SuiviEntree::Repos);
        let journal = journal.lock().unwrap();
        let envois: Vec<_> = journal.iter().filter(|(_, c, _)| c.ends_with("/requestToken")).map(|(_, _, c)| c["client_secret"].clone()).collect();
        assert_eq!(envois.len(), 2);
        assert_eq!(envois[0], envois[1], "un secret par essai, sans quoi le premier lien ne vaudrait plus");
    }

    #[tokio::test]
    async fn le_captcha_se_termine_quand_la_page_l_a_valide() {
        let lectures = Arc::new(Verrou::new(0));
        let (base, journal) = serveur(move |_, _, corps| {
            let suite = |faites: Value| (401, json!({ "session": "s 1", "flows": [{ "stages": [ETAPE_CAPTCHA, ETAPE_FACTICE] }], "completed": faites }));
            if corps["auth"].is_null() {
                return suite(json!([]));
            }
            if corps["auth"]["type"] == ETAPE_FACTICE {
                return (200, json!({}));
            }
            let mut lectures = lectures.lock().unwrap();
            *lectures += 1;
            suite(if *lectures > 1 { json!([ETAPE_CAPTCHA]) } else { json!([]) })
        })
        .await;
        let passage = Passage::default();
        inscription(&base, &passage).mener(&DemandeInscription::default()).await.unwrap();
        let attendue = format!("{base}/_matrix/client/v3/auth/m.login.recaptcha/fallback/web?session=s+1");
        assert_eq!(*passage.suivi.borrow(), SuiviEntree::Page { url: attendue, motif: MotifPage::Captcha });
        assert_eq!(etapes_passees(&journal), [ETAPE_FACTICE]);
    }

    #[tokio::test]
    async fn un_token_use_se_dit_comme_tel() {
        // Continuwuity ferme tout quand il ne reste aucun token valable.
        let (base, _) = serveur(|_, _, _| (403, json!({ "errcode": "M_FORBIDDEN", "error": "not accepting registrations" }))).await;
        let passage = Passage::default();
        let jeton = inscription(&base, &passage).mener(&DemandeInscription::par_jeton("neo", "x", "t")).await;
        assert!(matches!(jeton, Err(Erreur::Autre(t)) if t.starts_with("M_INVALID_TOKEN ")));
        let sans = inscription(&base, &passage).mener(&DemandeInscription::default()).await;
        assert!(matches!(sans, Err(Erreur::Autre(t)) if t.starts_with("M_FORBIDDEN ")));
        let (base, _) = serveur(|_, _, _| (401, json!({ "session": "s", "flows": [{ "stages": [ETAPE_COURRIEL] }] }))).await;
        let change = inscription(&base, &passage).mener(&DemandeInscription::default()).await;
        assert!(matches!(change, Err(Erreur::Autre(t)) if t.starts_with("M_SION_ETAPES ")));
    }

    fn coeur(dossier: &std::path::Path) -> CoeurMatrix {
        CoeurMatrix::nouveau(dossier.to_path_buf(), "Sion test", Arc::new(crate::CoffreMemoire::default()))
    }

    #[tokio::test]
    async fn un_mot_de_passe_trop_court_n_atteint_pas_le_serveur() {
        let (base, journal) = serveur(|_, _, _| (500, Value::Null)).await;
        let dossier = tempfile::tempdir().unwrap();
        let refus = coeur(dossier.path()).inscrire(&base, DemandeInscription::par_jeton("neo", "1234567", "t")).await;
        assert!(matches!(refus, Err(Erreur::Autre(t)) if t.starts_with("M_PASSWORD_TOO_SHORT")));
        assert!(journal.lock().unwrap().is_empty());
    }

    #[test]
    fn seul_le_retour_attendu_est_pris_dans_une_requete() {
        assert_eq!(cible_du_retour("GET /?code=a&state=b HTTP/1.1", "/"), Some("/?code=a&state=b"));
        assert_eq!(cible_du_retour("GET /?error=access_denied HTTP/1.1", "/"), Some("/?error=access_denied"));
        assert_eq!(cible_du_retour("GET /abc?loginToken=x HTTP/1.1", "/abc"), Some("/abc?loginToken=x"));
        for autre in ["GET /favicon.ico HTTP/1.1", "GET / HTTP/1.1", "GET /?autre=1 HTTP/1.1", "POST /?code=a HTTP/1.1", "GET /faux?loginToken=x HTTP/1.1", ""] {
            assert_eq!(cible_du_retour(autre, "/abc"), None, "{autre}");
        }
        assert_eq!(cible_du_retour("GET /?loginToken=x HTTP/1.1", "/abc"), None);
        let page = page_de_retour("<b>", "a & \"b\"");
        assert!(page.contains("&lt;b&gt;") && page.contains("a &amp; &quot;b&quot;") && page.contains("replaceState"));
    }

    #[tokio::test]
    async fn l_ecoute_locale_ignore_le_reste_et_rend_l_adresse_complete() {
        let (envoi, reception) = oneshot::channel();
        let ecoute = ecouter_retour("/".into(), page_de_retour("Fini", "Reviens dans Sion"), envoi).await.unwrap();
        let adresse = ecoute.adresse.clone();
        // Connexion d'avance d'un navigateur, muette : elle ne bloque rien.
        let _muette = tokio::net::TcpStream::connect(("127.0.0.1", adresse.port().unwrap())).await.unwrap();
        let icone = http("GET", &format!("{adresse}favicon.ico"), None, None).await.unwrap();
        assert_eq!(icone.status, 404);
        let retour = matrix_sdk::reqwest::get(format!("{adresse}?code=abc&state=xyz")).await.unwrap();
        assert_eq!(retour.status(), 200);
        assert!(retour.text().await.unwrap().contains("Reviens dans Sion"));
        assert_eq!(reception.await.unwrap(), format!("{adresse}?code=abc&state=xyz"));
    }

    #[tokio::test]
    async fn un_lien_de_retour_qui_n_est_pas_le_notre_est_ignore() {
        let dossier = tempfile::tempdir().unwrap();
        let c = coeur(dossier.path());
        assert!(!c.recevoir_retour("fr.sionchat.join.sion:/retour?loginToken=vol"), "personne n'attend");
        let attente = c.passage.attendre_retour(Some("alea".into()));
        assert!(!c.recevoir_retour("fr.sionchat.join.sion:/retour?loginToken=vol"));
        assert!(!c.recevoir_retour("fr.sionchat.join.sion:/retour?suivi=autre&loginToken=vol"));
        assert!(!c.recevoir_retour("sion:inscription?suivi=alea&loginToken=vol"));
        let bon = "fr.sionchat.join.sion:/retour?suivi=alea&loginToken=ok";
        assert!(c.recevoir_retour(bon));
        assert_eq!(attente.await.unwrap(), bon);
        assert!(!c.recevoir_retour(bon), "un retour ne sert qu'une fois");
    }

    #[test]
    fn sion_se_presente_sans_port_et_avec_sa_page() {
        let v: Value = serde_json::from_str(presentation_client(vec![OAuthGrantType::AuthorizationCode { redirect_uris: vec![Url::parse("http://127.0.0.1/").unwrap()] }]).unwrap().json().get()).unwrap();
        assert_eq!(v["redirect_uris"], json!(["http://127.0.0.1/"]));
        assert_eq!(v["client_uri"], PAGE_CLIENT);
        assert_eq!(v["application_type"], "native");
        // Domaine inversé de la page, plus un segment : exigé par MAS.
        assert!(RETOUR_APPLICATION.starts_with("fr.sionchat.join.") && !RETOUR_APPLICATION.contains("//"));
        let refus = refus_de_la_page(&Url::parse("http://127.0.0.1/?error=access_denied&error_description=Non").unwrap());
        assert!(matches!(refus, Some(Erreur::Autre(t)) if t == "M_SION_NAVIGATEUR Non"));
    }
}
