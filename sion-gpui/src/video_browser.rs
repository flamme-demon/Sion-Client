//! Politique pure de la relance « navigateur » de l'import vidéo du chat.
//!
//! Aucun accès disque, réseau ou trousseau ici : ce module ne fait que
//! valider les choix explicites de l'utilisateur, construire les arguments
//! `yt-dlp` correspondants et reconnaître les erreurs Instagram connues. Les
//! profils de navigateur ne sont jamais découverts ni listés ; un nom saisi
//! est transmis tel quel après validation stricte, ou refusé.
//!
//! La validation d'URL ne porte que sur la valeur soumise : les redirections
//! internes décidées par le service Instagram ne sont ni suivies ni garanties
//! par Sion.
use reqwest::Url;

/// Identifiants `--cookies-from-browser` acceptés. `brave`, `chrome`,
/// `chromium`, `edge` et `vivaldi` partagent le moteur Chromium mais gardent
/// des identifiants et des profils distincts : on ne les fusionne jamais.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ProfileError;

/// Source de cookies explicitement choisie. Le profil reste privé : son
/// `Debug` ne contient jamais son nom, et il n'est ni journalisé ni affiché.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct BrowserAccess {
    browser: Browser,
    profile: Option<String>,
}

impl std::fmt::Debug for BrowserAccess {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("BrowserAccess")
            .field("browser", &self.browser)
            .field("profile", &self.profile.as_ref().map(|_| "[masqué]"))
            .finish()
    }
}

impl BrowserAccess {
    /// `None` (ou une chaîne vide) signifie « profil par défaut de yt-dlp » :
    /// yt-dlp choisit alors lui-même un profil du navigateur, sans garantie
    /// que ce soit celui de la fenêtre actuellement ouverte. Un nom fourni
    /// doit rester un simple nom portable : ni chemin, ni `:`, ni `+`, ni
    /// composant de traversée, ni caractère de contrôle.
    pub(crate) fn new(browser: Browser, profile: Option<&str>) -> Result<Self, ProfileError> {
        let Some(profile) = profile.map(str::trim).filter(|profile| !profile.is_empty()) else {
            return Ok(Self {
                browser,
                profile: None,
            });
        };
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
        Ok(Self {
            browser,
            profile: Some(profile.to_owned()),
        })
    }

    /// Valeur exacte passée à `--cookies-from-browser`, sans syntaxe de
    /// trousseau (`+KEYRING`) ni conteneur (`::CONTAINER`).
    pub(crate) fn source(&self) -> String {
        match &self.profile {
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UrlRejection {
    Malformed,
    Insecure,
    Credentials,
    Port,
    Host,
    Path,
}

/// Accepte uniquement une publication Instagram HTTPS dont l'hôte est exact
/// et dont le chemin est `/p/<code>/`, `/reel/<code>/` ou `/reels/<code>/`.
/// Aucune redirection, aucun sous-domaine arbitraire, aucun identifiant dans
/// l'URL et aucun port non standard. La valeur rendue est l'URL canonique
/// reconstruite depuis l'hôte et le chemin validés : `www.instagram.com`,
/// barre oblique finale et aucun paramètre de partage ni fragment.
pub(crate) fn instagram_video_url(value: &str) -> Result<String, UrlRejection> {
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
    let host = url.host_str().ok_or(UrlRejection::Host)?;
    if !matches!(
        host,
        "instagram.com" | "www.instagram.com" | "m.instagram.com"
    ) {
        return Err(UrlRejection::Host);
    }
    // Le chemin brut est relu sans normaliser les segments vides : `/reel//x/`
    // ou `//reel/x/` ne doivent pas devenir une publication valide par effet
    // de bord. Une seule barre finale est admise, puis tous les segments
    // doivent être non vides.
    let path = url.path();
    let path = path.strip_suffix('/').unwrap_or(path);
    let path = path.strip_prefix('/').ok_or(UrlRejection::Path)?;
    let segments: Vec<&str> = path.split('/').collect();
    if segments.len() != 2
        || segments.iter().any(|segment| segment.is_empty())
        || !matches!(segments[0], "p" | "reel" | "reels")
        || segments[1].len() > 64
        || !segments[1]
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_'))
    {
        return Err(UrlRejection::Path);
    }
    // Hôte canonique et aucun `?`/`#` : un paramètre de partage ou une URL
    // injectée ne peut donc pas accompagner la source de cookies. `reels`
    // reste `reels` pour conserver la forme acceptée par l'extracteur.
    Ok(format!(
        "https://www.instagram.com/{}/{}/",
        segments[0], segments[1]
    ))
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
pub(crate) fn instagram_login_required(stderr: &str) -> bool {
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FailureKind {
    Profile,
    Access,
    Other,
}

impl FailureKind {
    pub(crate) fn key(self) -> &'static str {
        match self {
            FailureKind::Profile => "extVideo.browserProfileUnavailable",
            FailureKind::Access => "extVideo.browserAccessDenied",
            FailureKind::Other => "extVideo.browserImportFailed",
        }
    }
}

/// Classe une sortie d'erreur authentifiée sans jamais la retourner : seuls
/// ces trois messages localisés et fixes peuvent atteindre l'interface.
pub(crate) fn browser_failure_key(stderr: &str) -> &'static str {
    let message = normalized_error(stderr);
    [
        "could not find",
        "couldn't find",
        "unable to find",
        "does not exist",
        "no such file",
        "permission denied",
        "failed to decrypt",
        "decrypt",
        "database is locked",
        "keyring",
        "secret service",
        "could not read",
        "cannot read",
        "profile not found",
        "cookie database",
    ]
    .iter()
    .any(|marker| message.contains(marker))
    .then_some(FailureKind::Profile)
    .or_else(|| instagram_login_required(stderr).then_some(FailureKind::Access))
    .unwrap_or(FailureKind::Other)
    .key()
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
    }

    #[test]
    fn default_profile_is_explicit_and_requested_profile_is_unchanged() {
        let default = BrowserAccess::new(Browser::Firefox, None).unwrap();
        assert_eq!(default.source(), "firefox");
        assert_eq!(
            default.arguments(),
            ["--no-cache-dir", "--cookies-from-browser", "firefox"]
        );

        let named = BrowserAccess::new(Browser::Chrome, Some("Profile  1")).unwrap();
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
        let trimmed = BrowserAccess::new(Browser::Brave, Some("  Jean-Luc  ")).unwrap();
        assert_eq!(trimmed.source(), "brave:Jean-Luc");
        let vivaldi = BrowserAccess::new(Browser::Vivaldi, Some("Profil 2")).unwrap();
        assert_eq!(vivaldi.source(), "vivaldi:Profil 2");
    }

    #[test]
    fn profile_names_reject_paths_keyrings_controls_and_confusables() {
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
            "C:\\Users\\moi",
            "~/profil",
            "profil\n1",
            "profil\u{202e}1",
            "profil\u{2215}1",
            "profil\u{2044}1",
            "profil／1",
            &"a".repeat(65),
        ] {
            assert!(
                BrowserAccess::new(Browser::Chrome, Some(invalid)).is_err(),
                "profil accepté à tort : {invalid:?}"
            );
        }
        assert!(BrowserAccess::new(Browser::Chrome, Some("   ")).is_ok());
    }

    #[test]
    fn debug_never_contains_the_profile_name() {
        let access = BrowserAccess::new(Browser::Chrome, Some("Profil secret")).unwrap();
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
            assert!(instagram_login_required(stderr), "{stderr:?}");
        }
        for unrelated in [
            "network is unreachable",
            "HTTP Error 403: Forbidden",
            "ERROR: [OtherSite] This content isn't available to everyone: It can't be seen by certain audiences.",
            "ERROR: [Instagram] request failed with status code 403",
        ] {
            assert!(!instagram_login_required(unrelated), "{unrelated:?}");
        }
    }

    #[test]
    fn authenticated_failures_only_yield_fixed_localised_keys() {
        let secret = "SION_COOKIE_SECRET_9f3a";
        let profile =
            browser_failure_key(&format!("ERROR: could not find chrome profile: {secret}"));
        assert_eq!(profile, "extVideo.browserProfileUnavailable");
        let denied = browser_failure_key(&format!("ERROR: login required; cookie={secret}"));
        assert_eq!(denied, "extVideo.browserAccessDenied");
        let audience = browser_failure_key(&format!(
            "ERROR: [Instagram] SyntheticReel1: This content isn't available to everyone: It can't be seen by certain audiences. cookie={secret}"
        ));
        assert_eq!(audience, "extVideo.browserAccessDenied");
        let other = browser_failure_key(&format!("ERROR: broken pipe {secret}"));
        assert_eq!(other, "extVideo.browserImportFailed");
        for key in [profile, denied, audience, other] {
            assert!(!key.contains(secret));
            assert!(key.starts_with("extVideo."));
        }
    }
}
