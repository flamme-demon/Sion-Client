//! Politique pure de la relance « navigateur » de l'import vidéo.
//!
//! Aucun accès disque, réseau ou trousseau ici : ce module valide les choix
//! explicites de l'utilisateur (site, navigateur, profil), construit les
//! arguments `yt-dlp` correspondants et reconnaît les erreurs connues. La
//! découverte des profils vit dans `browser_profiles.rs` : elle ne fait que
//! proposer des dossiers, que ce module revalide avant tout envoi.
//!
//! Seuls quatre sites ouvrent la relance : Instagram, TikTok, Facebook et X.
//! Un lien n'y part avec des cookies qu'une fois reconstruit sous sa forme
//! canonique (hôte exact, chemin validé, aucun paramètre ni fragment, sauf
//! l'identifiant d'une vidéo Facebook `watch`). Les redirections internes
//! décidées par ces services ne sont ni suivies ni garanties par Sion.
use reqwest::Url;
use std::path::{Component, Path};

/// Identifiants `--cookies-from-browser` acceptés. `brave`, `chrome`,
/// `chromium`, `edge` et `vivaldi` partagent le moteur Chromium mais gardent
/// des identifiants et des profils distincts : on ne les fusionne jamais.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Browser {
    Firefox,
    Chrome,
    Brave,
    Vivaldi,
    Chromium,
    Edge,
}

impl Browser {
    pub(crate) const ALL: [Browser; 6] = [
        Browser::Firefox,
        Browser::Chrome,
        Browser::Brave,
        Browser::Vivaldi,
        Browser::Chromium,
        Browser::Edge,
    ];

    pub(crate) fn id(self) -> &'static str {
        match self {
            Browser::Firefox => "firefox",
            Browser::Chrome => "chrome",
            Browser::Brave => "brave",
            Browser::Vivaldi => "vivaldi",
            Browser::Chromium => "chromium",
            Browser::Edge => "edge",
        }
    }

    pub(crate) fn from_id(id: &str) -> Option<Browser> {
        Browser::ALL.into_iter().find(|browser| browser.id() == id)
    }

    /// Nom affiché, identique dans les deux langues.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Browser::Firefox => "Firefox",
            Browser::Chrome => "Chrome",
            Browser::Brave => "Brave",
            Browser::Vivaldi => "Vivaldi",
            Browser::Chromium => "Chromium",
            Browser::Edge => "Edge",
        }
    }

    /// Moteur Chromium : sous Windows, ses cookies récents sont chiffrés
    /// d'une façon que yt-dlp ne sait pas lire (chiffrement lié à l'appli).
    pub(crate) fn chromium(self) -> bool {
        self != Browser::Firefox
    }
}

/// Sites dont un refus de connexion ouvre le choix du navigateur. Chacun a
/// sa propre mémoire du profil utilisé (`Preferences::video_sites`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum Site {
    Instagram,
    TikTok,
    Facebook,
    X,
}

impl Site {
    pub(crate) const ALL: [Site; 4] = [Site::Instagram, Site::TikTok, Site::Facebook, Site::X];

    pub(crate) fn id(self) -> &'static str {
        match self {
            Site::Instagram => "instagram",
            Site::TikTok => "tiktok",
            Site::Facebook => "facebook",
            Site::X => "x",
        }
    }

    #[cfg(test)]
    pub(crate) fn from_id(id: &str) -> Option<Site> {
        Site::ALL.into_iter().find(|site| site.id() == id)
    }

    /// Nom affiché, identique dans les deux langues.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Site::Instagram => "Instagram",
            Site::TikTok => "TikTok",
            Site::Facebook => "Facebook",
            Site::X => "X",
        }
    }

    /// Extracteurs yt-dlp du site, tels qu'ils préfixent une erreur
    /// (`ERROR: [TikTok] …`), en minuscules.
    fn extractors(self) -> &'static [&'static str] {
        match self {
            Site::Instagram => &["instagram"],
            Site::TikTok => &["tiktok", "vm.tiktok"],
            Site::Facebook => &["facebook", "facebook:reel"],
            Site::X => &["twitter"],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ProfileError;

#[derive(Clone, PartialEq, Eq)]
enum Profile {
    /// Nom simple, résolu par yt-dlp dans le dossier du navigateur.
    Name(String),
    /// Dossier absolu du profil : découvert par Sion ou collé par
    /// l'utilisateur. yt-dlp le lit tel quel.
    Dir(String),
}

/// Source de cookies explicitement choisie, pour un site. Le profil reste
/// privé : son `Debug` ne contient jamais son nom ni son dossier, et il n'est
/// ni journalisé ni affiché dans un message d'erreur.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct BrowserAccess {
    site: Site,
    browser: Browser,
    profile: Option<Profile>,
}

impl std::fmt::Debug for BrowserAccess {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("BrowserAccess")
            .field("site", &self.site)
            .field("browser", &self.browser)
            .field("profile", &self.profile.as_ref().map(|_| "[masqué]"))
            .finish()
    }
}

impl BrowserAccess {
    /// `None` (ou une chaîne vide) signifie « profil par défaut de yt-dlp » :
    /// yt-dlp prend alors la base de cookies la plus récente du navigateur,
    /// sans garantie que ce soit celle de la fenêtre ouverte. Une saisie avec
    /// `/` ou `\` est un dossier, qui doit être absolu ; sinon c'est un simple
    /// nom portable : ni `:`, ni `+`, ni composant de traversée, ni caractère
    /// de contrôle.
    pub(crate) fn new(
        site: Site,
        browser: Browser,
        typed: Option<&str>,
    ) -> Result<Self, ProfileError> {
        let Some(typed) = typed.map(str::trim).filter(|typed| !typed.is_empty()) else {
            return Ok(Self {
                site,
                browser,
                profile: None,
            });
        };
        let profile = if typed.contains(['/', '\\']) {
            Profile::Dir(valid_dir(typed)?)
        } else {
            Profile::Name(valid_name(typed)?)
        };
        Ok(Self {
            site,
            browser,
            profile: Some(profile),
        })
    }

    /// Dossier d'un profil découvert (`browser_profiles`).
    pub(crate) fn with_dir(site: Site, browser: Browser, dir: &Path) -> Result<Self, ProfileError> {
        let dir = dir.to_str().ok_or(ProfileError)?;
        Ok(Self {
            site,
            browser,
            profile: Some(Profile::Dir(valid_dir(dir)?)),
        })
    }

    pub(crate) fn site(&self) -> Site {
        self.site
    }

    pub(crate) fn browser(&self) -> Browser {
        self.browser
    }

    /// Nom ou dossier validé, tel qu'il est retenu pour ce site.
    pub(crate) fn profile(&self) -> Option<&str> {
        self.profile.as_ref().map(|profile| match profile {
            Profile::Name(name) => name.as_str(),
            Profile::Dir(dir) => dir.as_str(),
        })
    }

    /// Dossier absolu du profil, s'il a été désigné par son dossier.
    pub(crate) fn dir(&self) -> Option<&Path> {
        match &self.profile {
            Some(Profile::Dir(dir)) => Some(Path::new(dir)),
            _ => None,
        }
    }

    /// Valeur exacte passée à `--cookies-from-browser`, sans syntaxe de
    /// trousseau (`+KEYRING`) ni conteneur (`::CONTAINER`).
    pub(crate) fn source(&self) -> String {
        match self.profile() {
            Some(profile) => format!("{}:{profile}", self.browser.id()),
            None => self.browser.id().to_owned(),
        }
    }

    /// Options ajoutées uniquement pour une relance explicitement consentie.
    /// Le cache yt-dlp est désactivé pour cet essai.
    pub(crate) fn arguments(&self) -> Vec<String> {
        vec![
            "--no-cache-dir".to_owned(),
            "--cookies-from-browser".to_owned(),
            self.source(),
        ]
    }
}

fn valid_name(profile: &str) -> Result<String, ProfileError> {
    if profile.chars().count() > 64
        || profile == "."
        || profile == ".."
        || profile.starts_with('.')
        || profile.ends_with('.')
        || profile.contains("..")
        || !profile.chars().all(|character| {
            character.is_alphanumeric() || matches!(character, ' ' | '-' | '_' | '.')
        })
    {
        return Err(ProfileError);
    }
    Ok(profile.to_owned())
}

/// Dossier absolu, sans `..`, sans `::` (séparateur de conteneur pour
/// yt-dlp), sans `$` ni `%` (yt-dlp développerait des variables) et sans
/// caractère de contrôle.
fn valid_dir(dir: &str) -> Result<String, ProfileError> {
    let path = Path::new(dir);
    if !path.is_absolute()
        || dir.chars().count() > 1024
        || dir != dir.trim()
        || dir.contains("::")
        || dir
            .chars()
            .any(|character| character.is_control() || matches!(character, '$' | '%'))
        // `components` efface les `.` intérieurs : les segments bruts comptent.
        || dir.split(['/', '\\']).any(|segment| segment == "." || segment == "..")
        || path
            .components()
            .any(|component| matches!(component, Component::ParentDir | Component::CurDir))
    {
        return Err(ProfileError);
    }
    Ok(dir.to_owned())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UrlRejection {
    Malformed,
    Insecure,
    Credentials,
    Port,
    Host,
    Path,
}

/// HTTPS sur le port 443, sans identifiants ni blanc ni caractère de contrôle.
fn https_url(value: &str) -> Result<Url, UrlRejection> {
    let value = value.trim();
    if value.is_empty()
        || value
            .chars()
            .any(|character| character.is_control() || character.is_whitespace())
        || value.contains('\\')
    {
        return Err(UrlRejection::Malformed);
    }
    let url = Url::parse(value).map_err(|_| UrlRejection::Malformed)?;
    if url.scheme() != "https" {
        return Err(UrlRejection::Insecure);
    }
    // Refuse aussi un userinfo vide (`https://@hôte/...`) : `Url` ne permet
    // pas de distinguer ce cas de l'absence d'identifiants.
    let authority = value
        .split_once("://")
        .map(|(_, rest)| rest.split(['/', '?', '#']).next().unwrap_or(rest))
        .unwrap_or("");
    if authority.contains('@') || !url.username().is_empty() || url.password().is_some() {
        return Err(UrlRejection::Credentials);
    }
    if url.port_or_known_default() != Some(443) {
        return Err(UrlRejection::Port);
    }
    Ok(url)
}

/// Segments du chemin, relus sans normaliser les segments vides : `/reel//x/`
/// ou `//reel/x/` ne deviennent pas une publication valide par effet de
/// bord. Une seule barre finale est admise, puis tous les segments doivent
/// être non vides.
fn segments(url: &Url) -> Result<Vec<&str>, UrlRejection> {
    let path = url.path();
    let path = path.strip_suffix('/').unwrap_or(path);
    let path = path.strip_prefix('/').ok_or(UrlRejection::Path)?;
    let segments: Vec<&str> = path.split('/').collect();
    if segments.iter().any(|segment| segment.is_empty()) {
        return Err(UrlRejection::Path);
    }
    Ok(segments)
}

fn token(value: &str, max: usize) -> bool {
    !value.is_empty()
        && value.len() <= max
        && value
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_'))
}

fn digits(value: &str) -> bool {
    !value.is_empty() && value.len() <= 25 && value.chars().all(|c| c.is_ascii_digit())
}

/// Accepte uniquement une vidéo d'un des quatre sites, en HTTPS, sur un hôte
/// exact et avec un chemin reconnu. Aucune redirection, aucun sous-domaine
/// arbitraire, aucun identifiant dans l'URL et aucun port non standard. La
/// valeur rendue est l'URL canonique reconstruite depuis l'hôte et le chemin
/// validés : un paramètre de partage ou une URL injectée ne peut donc pas
/// accompagner la source de cookies.
pub(crate) fn site_video_url(value: &str) -> Result<(Site, String), UrlRejection> {
    let url = https_url(value)?;
    let host = url.host_str().ok_or(UrlRejection::Host)?;
    let parts = segments(&url)?;
    let path = |ok: bool, canonical: String| if ok { Ok(canonical) } else { Err(UrlRejection::Path) };
    match host {
        "instagram.com" | "www.instagram.com" | "m.instagram.com" => {
            // `reels` reste `reels` pour conserver la forme acceptée par
            // l'extracteur.
            let ok = parts.len() == 2 && matches!(parts[0], "p" | "reel" | "reels") && token(parts[1], 64);
            path(ok, format!("https://www.instagram.com/{}/{}/", parts[0], parts.get(1).unwrap_or(&"")))
                .map(|url| (Site::Instagram, url))
        }
        "tiktok.com" | "www.tiktok.com" | "m.tiktok.com" => {
            let canonical = match parts.as_slice() {
                [user, kind @ ("video" | "photo"), id] if tiktok_user(user) && digits(id) => {
                    Some(format!("https://www.tiktok.com/{user}/{kind}/{id}"))
                }
                ["t", code] if token(code, 32) => Some(format!("https://www.tiktok.com/t/{code}/")),
                _ => None,
            };
            canonical.map(|url| (Site::TikTok, url)).ok_or(UrlRejection::Path)
        }
        "vm.tiktok.com" | "vt.tiktok.com" => match parts.as_slice() {
            [code] if token(code, 32) => Ok((Site::TikTok, format!("https://{host}/{code}/"))),
            _ => Err(UrlRejection::Path),
        },
        "facebook.com" | "www.facebook.com" | "m.facebook.com" | "web.facebook.com" => {
            let canonical = match parts.as_slice() {
                ["reel", id] if digits(id) => Some(format!("https://www.facebook.com/reel/{id}/")),
                ["watch"] => url
                    .query_pairs()
                    .find(|(key, _)| key == "v")
                    .filter(|(_, id)| digits(id))
                    .map(|(_, id)| format!("https://www.facebook.com/watch/?v={id}")),
                [page, "videos", id] if facebook_page(page) && digits(id) => {
                    Some(format!("https://www.facebook.com/{page}/videos/{id}/"))
                }
                ["share", kind @ ("v" | "r"), code] if token(code, 32) => {
                    Some(format!("https://www.facebook.com/share/{kind}/{code}/"))
                }
                _ => None,
            };
            canonical.map(|url| (Site::Facebook, url)).ok_or(UrlRejection::Path)
        }
        "fb.watch" => match parts.as_slice() {
            [code] if token(code, 32) => Ok((Site::Facebook, format!("https://fb.watch/{code}/"))),
            _ => Err(UrlRejection::Path),
        },
        "x.com" | "www.x.com" | "mobile.x.com" | "twitter.com" | "www.twitter.com"
        | "mobile.twitter.com" => {
            let ok = |user: &str, id: &str| x_user(user) && digits(id);
            let canonical = match parts.as_slice() {
                [user, "status", id] if ok(user, id) => Some((user, id)),
                [user, "status", id, "video" | "photo", n] if ok(user, id) && digits(n) => {
                    Some((user, id))
                }
                _ => None,
            };
            canonical
                .map(|(user, id)| (Site::X, format!("https://x.com/{user}/status/{id}")))
                .ok_or(UrlRejection::Path)
        }
        _ => Err(UrlRejection::Host),
    }
}

/// `@nom` TikTok : lettres, chiffres, `_` et `.` (ni `.` seul ni `..`).
fn tiktok_user(value: &str) -> bool {
    value.strip_prefix('@').is_some_and(|name| {
        !name.is_empty()
            && name.len() <= 64
            && !name.contains("..")
            && name
                .chars()
                .all(|character| character.is_ascii_alphanumeric() || matches!(character, '_' | '.'))
    })
}

/// Page Facebook (`/<page>/videos/<id>`) : lettres, chiffres, `.`, `-`.
fn facebook_page(value: &str) -> bool {
    value.len() <= 80
        && !value.contains("..")
        && !value.starts_with('.')
        && value
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '.' | '-' | '_'))
        && !matches!(value, "watch" | "reel" | "share" | "login" | "groups")
}

/// Compte X (`i` pour les liens sans compte) : 1 à 15 lettres, chiffres, `_`.
fn x_user(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 15
        && value
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || character == '_')
}

/// Instagram seul, pour les essais historiques de ce module.
#[cfg(test)]
pub(crate) fn instagram_video_url(value: &str) -> Result<String, UrlRejection> {
    match site_video_url(value)? {
        (Site::Instagram, url) => Ok(url),
        _ => Err(UrlRejection::Host),
    }
}

/// URL canonique pour une source de cookies déjà consentie : le lien doit
/// être du même site que celui pour lequel le navigateur a été choisi.
pub(crate) fn authorized_url(value: &str, access: &BrowserAccess) -> Result<String, UrlRejection> {
    match site_video_url(value)? {
        (site, url) if site == access.site => Ok(url),
        _ => Err(UrlRejection::Host),
    }
}

/// Normalise les apostrophes typographiques que les messages d'extracteur
/// peuvent employer, puis compare en minuscules ASCII.
fn normalized_error(stderr: &str) -> String {
    stderr
        .to_ascii_lowercase()
        .replace('\u{2018}', "'")
        .replace('\u{2019}', "'")
        .replace('\u{02bc}', "'")
}

/// Chaînes stables des extracteurs Instagram de yt-dlp qui signalent un accès
/// refusé ou une connexion nécessaire. Comparaison insensible à la casse.
///
/// Le refus d'audience « This content isn't available to everyone: It can't be
/// seen by certain audiences. » n'est reconnu que sur une ligne d'extracteur
/// `[Instagram]`, afin qu'une page d'un autre domaine ou un 403 générique ne
/// soit jamais classé comme un besoin de connexion.
fn instagram_login_required(stderr: &str) -> bool {
    let message = normalized_error(stderr);
    let instagram = message.contains("[instagram]");
    [
        "login required",
        "log in to access",
        "login page",
        "locked behind the login",
        "registered users who follow",
        "rate-limit for accessing posts anonymously",
        "content is unreachable",
        "empty media response",
        "http error 401",
    ]
    .iter()
    .any(|marker| message.contains(marker))
        || (instagram
            && (message.contains("this content isn't available to everyone")
                || message.contains("it can't be seen by certain audiences")))
}

/// Marqueurs d'une connexion requise sur une ligne d'extracteur TikTok,
/// Facebook ou X. `raise_login_required` de yt-dlp ajoute toujours le
/// conseil `--cookies-from-browser` ; les autres couvrent les messages
/// propres à chaque extracteur.
const LOGIN_MARKERS: [&str; 8] = [
    "--cookies-from-browser",
    "login",
    "log in",
    "log into",
    "registered users",
    "requires authentication",
    "not authorized to view",
    "sign in",
];

/// X répond aux visiteurs sans compte par une « pierre tombale » muette pour
/// un tweet sensible, protégé ou à visibilité limitée ; yt-dlp (2026.12
/// compris) la traduit en « No video could be found in this tweet », comme
/// pour un tweet qui n'a vraiment pas de vidéo. Les deux cas sont
/// indiscernables sans compte : Sion propose la connexion en le disant.
pub(crate) fn maybe_hidden(site: Site, stderr: &str) -> bool {
    site == Site::X
        && normalized_error(stderr).lines().any(|line| {
            line.contains("[twitter]") && line.contains("no video could be found in this tweet")
        })
}

/// Le site a refusé faute de connexion. Hors Instagram, seule une ligne
/// d'erreur de son propre extracteur compte : une page d'un autre domaine ou
/// un 403 générique n'ouvre jamais le choix du navigateur.
pub(crate) fn login_required(site: Site, stderr: &str) -> bool {
    if site == Site::Instagram {
        return instagram_login_required(stderr);
    }
    if maybe_hidden(site, stderr) {
        return true;
    }
    normalized_error(stderr).lines().any(|line| {
        site.extractors()
            .iter()
            .any(|extractor| line.contains(&format!("[{extractor}]")))
            && LOGIN_MARKERS.iter().any(|marker| line.contains(marker))
    })
}

/// Le lien est d'un des quatre sites et l'erreur dit qu'il faut s'y connecter.
pub(crate) fn site_login_required(url: &str, stderr: &str) -> Option<Site> {
    site_video_url(url)
        .ok()
        .map(|(site, _)| site)
        .filter(|site| login_required(*site, stderr))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FailureKind {
    /// Base de cookies verrouillée par le navigateur ouvert (Windows).
    Locked,
    /// Trousseau du système fermé ou cookies indéchiffrables.
    Keyring,
    /// Profil ou base de cookies introuvable ou illisible.
    Profile,
    /// Le site refuse encore : ce profil n'y est pas connecté.
    Access,
    /// Toujours pas de vidéo dans ce tweet : profil non connecté à X, ou
    /// tweet sans vidéo.
    Hidden,
    Other,
}

/// Classe une sortie d'erreur authentifiée sans jamais la retourner.
pub(crate) fn failure_kind(site: Site, stderr: &str) -> FailureKind {
    let message = normalized_error(stderr);
    let any = |markers: &[&str]| markers.iter().any(|marker| message.contains(marker));
    if any(&["could not copy chrome cookie database", "database is locked"]) {
        FailureKind::Locked
    } else if any(&["keyring", "secret service", "kwallet", "dpapi", "decrypt"]) {
        FailureKind::Keyring
    } else if any(&[
        "could not find",
        "couldn't find",
        "unable to find",
        "does not exist",
        "no such file",
        "permission denied",
        "could not read",
        "cannot read",
        "profile not found",
        "cookie database",
    ]) {
        FailureKind::Profile
    } else if maybe_hidden(site, stderr) {
        FailureKind::Hidden
    } else if login_required(site, stderr) {
        FailureKind::Access
    } else {
        FailureKind::Other
    }
}

/// Message localisé et fixe d'un échec authentifié : il ne cite que le site et
/// le navigateur, jamais le profil, un chemin ni le stderr de yt-dlp.
pub(crate) fn failure_message(stderr: &str, access: &BrowserAccess) -> String {
    let values = [
        ("browser", access.browser.label().to_owned()),
        ("site", access.site.label().to_owned()),
    ];
    let key = match failure_kind(access.site, stderr) {
        FailureKind::Locked => "gpui.videoSites.failLocked",
        FailureKind::Keyring => "gpui.videoSites.failKeyring",
        FailureKind::Profile => "gpui.videoSites.failProfile",
        FailureKind::Access | FailureKind::Hidden if cfg!(windows) && access.browser.chromium() => {
            "gpui.videoSites.failWindowsChromium"
        }
        FailureKind::Access => "gpui.videoSites.failAccess",
        FailureKind::Hidden => "gpui.videoSites.failHidden",
        FailureKind::Other => return crate::i18n::t("extVideo.browserImportFailed").to_owned(),
    };
    crate::i18n::args(key, &values)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_identifiers_are_canonical_and_distinct() {
        let ids: Vec<&str> = Browser::ALL.iter().map(|browser| browser.id()).collect();
        assert_eq!(
            ids,
            ["firefox", "chrome", "brave", "vivaldi", "chromium", "edge"]
        );
        let unique: std::collections::HashSet<&str> = ids.iter().copied().collect();
        assert_eq!(unique.len(), ids.len());
        assert_eq!(Browser::Chrome.label(), "Chrome");
        assert_eq!(Browser::Brave.label(), "Brave");
        assert_eq!(Browser::Vivaldi.label(), "Vivaldi");
        assert_eq!(Browser::from_id("edge"), Some(Browser::Edge));
        assert_eq!(Site::from_id("tiktok"), Some(Site::TikTok));
        assert_eq!(Site::from_id("youtube"), None);
    }

    #[test]
    fn default_profile_is_explicit_and_requested_profile_is_unchanged() {
        let default = BrowserAccess::new(Site::Instagram, Browser::Firefox, None).unwrap();
        assert_eq!(default.source(), "firefox");
        assert_eq!(
            default.arguments(),
            ["--no-cache-dir", "--cookies-from-browser", "firefox"]
        );

        let named = BrowserAccess::new(Site::Instagram, Browser::Chrome, Some("Profile  1")).unwrap();
        assert_eq!(named.source(), "chrome:Profile  1");
        assert_eq!(
            named.arguments(),
            [
                "--no-cache-dir",
                "--cookies-from-browser",
                "chrome:Profile  1"
            ]
        );

        // Espaces de bord retirés, casse et espaces internes conservés.
        let trimmed = BrowserAccess::new(Site::Instagram, Browser::Brave, Some("  Jean-Luc  ")).unwrap();
        assert_eq!(trimmed.source(), "brave:Jean-Luc");
        let vivaldi = BrowserAccess::new(Site::TikTok, Browser::Vivaldi, Some("Profil 2")).unwrap();
        assert_eq!(vivaldi.source(), "vivaldi:Profil 2");
        assert_eq!(vivaldi.site(), Site::TikTok);
        assert_eq!(vivaldi.profile(), Some("Profil 2"));
        assert_eq!(vivaldi.dir(), None);
    }

    #[test]
    fn profile_names_reject_relative_paths_keyrings_controls_and_confusables() {
        for invalid in [
            ".",
            "..",
            ".hidden",
            "profile.",
            "a/b",
            "a\\b",
            "../Profil 1",
            "Profil:1",
            "firefox+gnomekeyring",
            "Profil::conteneur",
            "~/profil",
            "profil\n1",
            "profil\u{202e}1",
            "profil\u{2215}1",
            "profil\u{2044}1",
            "profil／1",
            &"a".repeat(65),
        ] {
            assert!(
                BrowserAccess::new(Site::Instagram, Browser::Chrome, Some(invalid)).is_err(),
                "profil accepté à tort : {invalid:?}"
            );
        }
        assert!(BrowserAccess::new(Site::Instagram, Browser::Chrome, Some("   ")).is_ok());
    }

    #[cfg(unix)]
    #[cfg(unix)]
    #[test]
    fn absolute_profile_folders_are_passed_as_paths_and_validated() {
        let dir = "/home/moi/.config/mozilla/firefox/x8k2l9ab.default-release";
        let typed = BrowserAccess::new(Site::Instagram, Browser::Firefox, Some(dir)).unwrap();
        assert_eq!(typed.source(), format!("firefox:{dir}"));
        assert_eq!(typed.dir(), Some(Path::new(dir)));
        let found =
            BrowserAccess::with_dir(Site::X, Browser::Chrome, Path::new("/home/moi/.config/google-chrome/Profile 2"))
                .unwrap();
        assert_eq!(found.source(), "chrome:/home/moi/.config/google-chrome/Profile 2");
        for invalid in [
            "/home/moi/../root/.mozilla",
            "/home/moi/./profil",
            "/home/$USER/profil",
            "/home/%USERNAME%/profil",
            "/home/moi/profil::conteneur",
            "/home/moi/pro\nfil",
            "relatif/profil",
            "C:\\Users\\moi",
        ] {
            assert!(
                BrowserAccess::new(Site::Instagram, Browser::Firefox, Some(invalid)).is_err(),
                "dossier accepté à tort : {invalid:?}"
            );
            assert!(
                BrowserAccess::with_dir(Site::Instagram, Browser::Firefox, Path::new(invalid)).is_err(),
                "dossier découvert accepté à tort : {invalid:?}"
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn windows_profile_folders_are_passed_as_paths_and_validated() {
        let dir = r"C:\Users\moi\AppData\Roaming\Mozilla\Firefox\Profiles\x8k2l9ab.default-release";
        let typed = BrowserAccess::new(Site::Instagram, Browser::Firefox, Some(dir)).unwrap();
        assert_eq!(typed.source(), format!("firefox:{dir}"));
        assert_eq!(typed.dir(), Some(Path::new(dir)));
        let found = BrowserAccess::with_dir(
            Site::X,
            Browser::Edge,
            Path::new(r"C:\Users\moi\AppData\Local\Microsoft\Edge\User Data\Profile 2"),
        )
        .unwrap();
        assert_eq!(
            found.source(),
            r"edge:C:\Users\moi\AppData\Local\Microsoft\Edge\User Data\Profile 2"
        );
        for invalid in [
            r"C:\Users\moi\..\admin\profil",
            r"C:\Users\moi\.\profil",
            r"C:\Users\$env\profil",
            r"C:\Users\%USERNAME%\profil",
            r"C:\Users\moi\profil::conteneur",
            "C:\\Users\\pro\nfil",
            r"relatif\profil",
            "/home/moi/profil",
        ] {
            assert!(
                BrowserAccess::new(Site::Instagram, Browser::Firefox, Some(invalid)).is_err(),
                "dossier accepté à tort : {invalid:?}"
            );
        }
    }

    #[test]
    fn debug_never_contains_the_profile_name() {
        let access = BrowserAccess::new(Site::Instagram, Browser::Chrome, Some("Profil secret")).unwrap();
        let debug = format!("{access:?}");
        assert!(!debug.contains("Profil secret"), "{debug}");
        assert!(debug.contains("[masqué]"), "{debug}");
    }

    #[test]
    fn instagram_urls_require_https_exact_host_and_post_or_reel_shape() {
        for (valid, canonical) in [
            (
                "https://www.instagram.com/reel/Df0CSfGAJev/",
                "https://www.instagram.com/reel/Df0CSfGAJev/",
            ),
            (
                "https://instagram.com/p/ABC_12-3/",
                "https://www.instagram.com/p/ABC_12-3/",
            ),
            (
                "https://m.instagram.com/reels/Abc123/?igsh=abc",
                "https://www.instagram.com/reels/Abc123/",
            ),
            (
                "https://www.instagram.com/p/Abc/#comments",
                "https://www.instagram.com/p/Abc/",
            ),
            (
                "https://www.instagram.com:443/p/Abc/",
                "https://www.instagram.com/p/Abc/",
            ),
            (
                "  https://www.instagram.com/reel/Abc  ",
                "https://www.instagram.com/reel/Abc/",
            ),
            (
                "https://www.instagram.com/reels/Abc/?next=https://evil.test/#fragment",
                "https://www.instagram.com/reels/Abc/",
            ),
            (
                "https://www.instagram.com/reel/Abc?share_id=tracking",
                "https://www.instagram.com/reel/Abc/",
            ),
        ] {
            assert_eq!(
                instagram_video_url(valid),
                Ok(canonical.to_owned()),
                "URL Instagram mal canonisée : {valid:?}"
            );
        }
        for invalid in [
            "not a url",
            "",
            "https://",
            "http://www.instagram.com/reel/Abc/",
            "ftp://www.instagram.com/reel/Abc/",
            "https://sion.test/reel/Abc/",
            "https://www.youtube.com/watch?v=Abc",
            "https://user@www.instagram.com/reel/Abc/",
            "https://user:pass@www.instagram.com/reel/Abc/",
            "https://@www.instagram.com/reel/Abc/",
            "https://www.instagram.com:8443/reel/Abc/",
            "https://www.instagram.com:80/reel/Abc/",
            "https://www.instagram.com.evil.test/reel/Abc/",
            "https://evilinstagram.test/reel/Abc/",
            "https://***@evil.test/reel/Abc/",
            "https://www.instagram.com./reel/Abc/",
            "https://www.instagram.com/redirect?next=https://evil.test/",
            "https://www.instagram.com/accounts/login/",
            "https://www.instagram.com/",
            "https://www.instagram.com/reel/",
            "https://www.instagram.com/reel/Abc/extra/",
            "https://www.instagram.com/explore/Abc/",
            "https://www.instagram.com/reel/Abc%2Fdef/",
            "https://www.instagram.com/reel/Abc;extra/",
            "https://www.instagram.com/reel/Ab c/",
            "https://www.instagram.com/reel/Ab\\c/",
            "https://www.instagram.com//reel/Abc/",
            "https://www.instagram.com/reel//Abc/",
            "https://www.instagram.com/reel/Abc//",
            "https://www.instagram.com/reel/Abc///",
            "https://www.instagram.com/reels//Abc/",
            "https://www.instagram.com/reel/..//",
        ] {
            assert!(
                instagram_video_url(invalid).is_err(),
                "URL refusée acceptée à tort : {invalid:?}"
            );
        }
    }

    #[test]
    fn tiktok_facebook_and_x_links_are_canonical_and_scoped_to_their_site() {
        for (valid, site, canonical) in [
            (
                "https://www.tiktok.com/@compte.officiel/video/7441203396152?is_from_webapp=1",
                Site::TikTok,
                "https://www.tiktok.com/@compte.officiel/video/7441203396152",
            ),
            (
                "https://m.tiktok.com/@a_b/photo/123/",
                Site::TikTok,
                "https://www.tiktok.com/@a_b/photo/123",
            ),
            ("https://vm.tiktok.com/ZMabc12/", Site::TikTok, "https://vm.tiktok.com/ZMabc12/"),
            ("https://vt.tiktok.com/ZSxyz", Site::TikTok, "https://vt.tiktok.com/ZSxyz/"),
            ("https://www.tiktok.com/t/ZTabc/", Site::TikTok, "https://www.tiktok.com/t/ZTabc/"),
            (
                "https://www.facebook.com/reel/1234567890?mibextid=x",
                Site::Facebook,
                "https://www.facebook.com/reel/1234567890/",
            ),
            (
                "https://m.facebook.com/watch/?v=987654321&ref=sharing",
                Site::Facebook,
                "https://www.facebook.com/watch/?v=987654321",
            ),
            (
                "https://web.facebook.com/une.page/videos/55555/",
                Site::Facebook,
                "https://www.facebook.com/une.page/videos/55555/",
            ),
            (
                "https://www.facebook.com/share/v/1AbCdEf/",
                Site::Facebook,
                "https://www.facebook.com/share/v/1AbCdEf/",
            ),
            ("https://fb.watch/qWeRtY12/", Site::Facebook, "https://fb.watch/qWeRtY12/"),
            (
                "https://twitter.com/Compte_1/status/1790000000000000000?s=20",
                Site::X,
                "https://x.com/Compte_1/status/1790000000000000000",
            ),
            (
                "https://x.com/i/status/42/video/1",
                Site::X,
                "https://x.com/i/status/42",
            ),
        ] {
            assert_eq!(
                site_video_url(valid),
                Ok((site, canonical.to_owned())),
                "lien mal canonisé : {valid:?}"
            );
        }
        for invalid in [
            "http://www.tiktok.com/@a/video/1",
            "https://www.tiktok.com/a/video/1",
            "https://www.tiktok.com/@a/video/abc",
            "https://www.tiktok.com/@../video/1",
            "https://www.tiktok.com/@a/video/1/extra",
            "https://tiktok.com.evil.test/@a/video/1",
            "https://vm.tiktok.com/",
            "https://vm.tiktok.com/a/b/",
            "https://www.facebook.com/watch/?v=abc",
            "https://www.facebook.com/watch/",
            "https://www.facebook.com/login/videos/1/",
            "https://www.facebook.com/profile.php?id=1",
            "https://www.facebook.com/share/p/1AbC/",
            "https://l.facebook.com/l.php?u=https://evil.test/",
            "https://x.com/compte/likes",
            "https://x.com/un_nom_beaucoup_trop_long/status/1",
            "https://x.com/compte/status/1/analytics",
            "https://www.youtube.com/watch?v=abc",
        ] {
            assert!(site_video_url(invalid).is_err(), "lien accepté à tort : {invalid:?}");
        }
    }

    #[test]
    fn a_consented_browser_only_reaches_links_of_its_own_site() {
        let access = BrowserAccess::new(Site::TikTok, Browser::Firefox, None).unwrap();
        assert_eq!(
            authorized_url("https://www.tiktok.com/@a/video/1", &access),
            Ok("https://www.tiktok.com/@a/video/1".to_owned())
        );
        assert!(authorized_url("https://www.instagram.com/reel/Abc/", &access).is_err());
        assert!(authorized_url("https://evil.test/@a/video/1", &access).is_err());
    }

    #[test]
    fn known_instagram_login_errors_are_recognised() {
        for stderr in [
            // Capture exacte du refus d'audience (identifiant synthétique).
            "ERROR: [Instagram] SyntheticReel1: This content isn't available to everyone: It can't be seen by certain audiences.",
            // Variante d'apostrophe typographique raisonnable.
            "ERROR: [Instagram] SyntheticReel1: This content isn\u{2019}t available to everyone: It can\u{2019}t be seen by certain audiences.",
            "ERROR: [Instagram] Df0CSfGAJev: Requested content is not available, rate-limit reached or login required. Use --cookies-from-browser or --cookies",
            "ERROR: [Instagram] Abc: You need to log in to access this content",
            "ERROR: [Instagram] Abc: The webpage request was redirected to the login page",
            "ERROR: [Instagram] Abc: Main webpage is locked behind the login page",
            "ERROR: [Instagram] Abc: This content is only available for registered users who follow this account",
            "ERROR: [Instagram] Abc: Instagram sent an empty media response",
            "HTTP Error 401: Unauthorized",
        ] {
            assert!(login_required(Site::Instagram, stderr), "{stderr:?}");
        }
        for unrelated in [
            "network is unreachable",
            "HTTP Error 403: Forbidden",
            "ERROR: [OtherSite] This content isn't available to everyone: It can't be seen by certain audiences.",
            "ERROR: [Instagram] request failed with status code 403",
        ] {
            assert!(!login_required(Site::Instagram, unrelated), "{unrelated:?}");
        }
    }

    #[test]
    fn tiktok_facebook_and_x_login_errors_need_their_own_extractor() {
        for (site, stderr) in [
            (Site::TikTok, "ERROR: [TikTok] 7441203396152: TikTok is requiring login for access to this content. Use --cookies-from-browser or --cookies for the authentication."),
            (Site::TikTok, "ERROR: [TikTok] 1: This post may not be comfortable for some audiences. Log in for access"),
            (Site::TikTok, "ERROR: [vm.tiktok] ZMabc: You do not have permission to view this post. Log into an account that has access"),
            (Site::Facebook, "ERROR: [facebook] 98765: This video is only available for registered users. Use --cookies-from-browser or --cookies for the authentication."),
            (Site::Facebook, "ERROR: [facebook:reel] 1: You must log in to continue"),
            (Site::X, "ERROR: [twitter] 1790000000000000000: NSFW tweet requires authentication. Use --cookies-from-browser or --cookies for the authentication."),
            (Site::X, "ERROR: [twitter] 1: You are not authorized to view this protected tweet"),
            // Pierre tombale muette de X pour un visiteur sans compte.
            (Site::X, "ERROR: [twitter] 2134728555065991668: No video could be found in this tweet"),
        ] {
            assert!(login_required(site, stderr), "{stderr:?}");
        }
        for (site, stderr) in [
            (Site::TikTok, "ERROR: [instagram] Abc: login required"),
            (Site::TikTok, "ERROR: [generic] login page detected"),
            (Site::Facebook, "HTTP Error 401: Unauthorized"),
            (Site::X, "ERROR: [twitter] 1: Unable to download JSON metadata: HTTP Error 404"),
            (Site::X, "ERROR: [twitter] 1: Requested tweet is unavailable"),
            (Site::TikTok, "ERROR: [twitter] 1: No video could be found in this tweet"),
            (Site::X, "ERROR: [generic] No video could be found in this tweet"),
        ] {
            assert!(!login_required(site, stderr), "{stderr:?}");
        }
        let hidden = "WARNING: x\nERROR: [twitter] 1: No video could be found in this tweet";
        assert!(maybe_hidden(Site::X, hidden));
        assert!(!maybe_hidden(Site::X, "ERROR: [twitter] 1: NSFW tweet requires authentication"));
        assert_eq!(site_login_required("https://x.com/a/status/1?s=20", hidden), Some(Site::X));
        assert_eq!(
            site_login_required(
                "https://x.com/a/status/1",
                "ERROR: [twitter] 1: NSFW tweet requires authentication"
            ),
            Some(Site::X)
        );
        assert_eq!(
            site_login_required("https://www.youtube.com/watch?v=a", "ERROR: [youtube] a: Sign in to confirm"),
            None
        );
    }

    #[test]
    fn authenticated_failures_are_classified_without_echoing_the_output() {
        let secret = "SION_COOKIE_SECRET_9f3a";
        for (stderr, kind) in [
            (format!("ERROR: could not find chrome profile: {secret}"), FailureKind::Profile),
            (format!("ERROR: could not find firefox cookies database in '/x/{secret}'"), FailureKind::Profile),
            (format!("ERROR: Could not copy Chrome cookie database. {secret}"), FailureKind::Locked),
            (format!("ERROR: failed to decrypt with DPAPI {secret}"), FailureKind::Keyring),
            (format!("WARNING: failed to read from keyring {secret}"), FailureKind::Keyring),
            (format!("ERROR: login required; cookie={secret}"), FailureKind::Access),
            (
                format!("ERROR: [Instagram] SyntheticReel1: This content isn't available to everyone: It can't be seen by certain audiences. cookie={secret}"),
                FailureKind::Access,
            ),
            (format!("ERROR: broken pipe {secret}"), FailureKind::Other),
        ] {
            assert_eq!(failure_kind(Site::Instagram, &stderr), kind, "{stderr}");
        }
        assert_eq!(
            failure_kind(Site::X, &format!("ERROR: [twitter] 1: No video could be found in this tweet {secret}")),
            FailureKind::Hidden
        );
        assert_eq!(
            failure_kind(Site::X, "ERROR: [twitter] 1: NSFW tweet requires authentication"),
            FailureKind::Access
        );
        let tweet = BrowserAccess::new(Site::X, Browser::Firefox, Some("Profil secret")).unwrap();
        let message = failure_message(&format!("ERROR: [twitter] 1: No video could be found in this tweet {secret}"), &tweet);
        assert!(!message.contains(secret) && !message.contains("Profil secret"), "{message}");
        assert_ne!(message, failure_message("ERROR: [twitter] 1: NSFW tweet requires authentication", &tweet));
        let access = BrowserAccess::new(Site::Instagram, Browser::Firefox, Some("Profil secret")).unwrap();
        for stderr in [
            format!("ERROR: could not find firefox profile {secret}"),
            format!("ERROR: login required {secret}"),
            format!("ERROR: broken pipe {secret}"),
        ] {
            let message = failure_message(&stderr, &access);
            assert!(!message.contains(secret) && !message.contains("Profil secret"), "{message}");
            assert!(!message.is_empty() && !message.starts_with("gpui."), "{message}");
        }
    }
}
