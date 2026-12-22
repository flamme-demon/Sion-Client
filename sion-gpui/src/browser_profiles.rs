//! Profils des navigateurs présents, pour proposer le bon au lieu de laisser
//! yt-dlp prendre la base de cookies la plus récente.
//!
//! Seuls des fichiers de description sont lus : `profiles.ini` pour Firefox,
//! `Local State` pour les navigateurs Chromium. Les bases de cookies ne sont
//! jamais ouvertes : seule leur date de modification sert à dire quand le
//! profil a servi pour la dernière fois. Les noms, adresses et dossiers restent
//! privés : `Debug` les masque, rien n'est journalisé, et le dossier choisi
//! repasse par `video_browser::BrowserAccess::with_dir` avant d'atteindre
//! yt-dlp.
use crate::video_browser::Browser;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant, SystemTime},
};

#[derive(Clone, PartialEq)]
pub(crate) struct BrowserProfile {
    pub browser: Browser,
    /// Dossier absolu du profil, passé tel quel à yt-dlp.
    pub dir: PathBuf,
    /// Nom affiché par le navigateur (`about:profiles`, menu Profils).
    pub name: String,
    /// Compte Google connecté au profil Chromium, s'il y en a un.
    pub account: Option<String>,
    /// Profil par défaut de Firefox.
    pub default: bool,
    /// Dernière écriture de la base de cookies, en millisecondes Unix.
    pub used: Option<i64>,
}

impl std::fmt::Debug for BrowserProfile {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("BrowserProfile")
            .field("browser", &self.browser)
            .field("default", &self.default)
            .field("used", &self.used)
            .finish_non_exhaustive()
    }
}

const FRESHNESS: Duration = Duration::from_secs(20);

/// Profils utilisables du navigateur (une base de cookies existe), le plus
/// récemment utilisé d'abord. Relus au plus toutes les 20 s : le rendu les
/// redemande à chaque image.
pub(crate) fn list(browser: Browser) -> Vec<BrowserProfile> {
    static CACHE: Mutex<Option<HashMap<Browser, (Instant, Vec<BrowserProfile>)>>> = Mutex::new(None);
    let mut cache = CACHE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let cache = cache.get_or_insert_with(HashMap::new);
    if let Some((read, profiles)) = cache.get(&browser) {
        if read.elapsed() < FRESHNESS {
            return profiles.clone();
        }
    }
    let profiles = discover(browser);
    cache.insert(browser, (Instant::now(), profiles.clone()));
    profiles
}

/// Le profil de ce dossier, s'il fait toujours partie des profils trouvés.
pub(crate) fn find(browser: Browser, dir: &Path) -> Option<BrowserProfile> {
    list(browser).into_iter().find(|profile| profile.dir == dir)
}

fn discover(browser: Browser) -> Vec<BrowserProfile> {
    #[cfg(debug_assertions)]
    if let Some(profiles) = test_profiles(browser) {
        return profiles;
    }
    let mut profiles = Vec::new();
    for root in crate::browser_presence::data_dirs(browser) {
        let found = if browser == Browser::Firefox {
            // Sous Windows, `profiles.ini` est au-dessus de `Profiles`, et ses
            // chemins relatifs partent de son propre dossier.
            [root.clone(), root.parent().map(Path::to_path_buf).unwrap_or_default()]
                .into_iter()
                .filter(|folder| !folder.as_os_str().is_empty())
                .find_map(|folder| {
                    let text = std::fs::read_to_string(folder.join("profiles.ini")).ok()?;
                    Some(firefox_profiles(&text, &folder))
                })
                .unwrap_or_default()
        } else {
            chromium_profiles(&root)
        };
        for (dir, name, account, default) in found {
            let Some(used) = cookie_database(browser, &dir).map(|file| modified(&file)) else {
                continue;
            };
            let dir = canonical(dir);
            if profiles.iter().any(|profile: &BrowserProfile| profile.dir == dir) {
                continue;
            }
            profiles.push(BrowserProfile {
                browser,
                dir,
                name,
                account,
                default,
                used,
            });
        }
    }
    sort(&mut profiles);
    profiles
}

/// Le plus récent d'abord ; à égalité, le profil par défaut puis le nom.
fn sort(profiles: &mut [BrowserProfile]) {
    profiles.sort_by(|a, b| {
        b.used
            .cmp(&a.used)
            .then(b.default.cmp(&a.default))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
}

fn modified(file: &Path) -> Option<i64> {
    let time = std::fs::metadata(file).and_then(|meta| meta.modified()).ok()?;
    let since = time.duration_since(SystemTime::UNIX_EPOCH).ok()?;
    i64::try_from(since.as_millis()).ok()
}

/// Base de cookies du profil, aux emplacements où yt-dlp la cherche.
fn cookie_database(browser: Browser, dir: &Path) -> Option<PathBuf> {
    let candidates: &[&str] = if browser == Browser::Firefox {
        &["cookies.sqlite"]
    } else {
        &["Network/Cookies", "Cookies"]
    };
    candidates
        .iter()
        .map(|name| dir.join(name))
        .find(|path| path.is_file())
}

/// Dossier résolu (liens, `..`, séparateurs mêlés de `profiles.ini`). Sous
/// Windows, `canonicalize` rend `\\?\C:\…` : la forme usuelle `C:\…` est
/// gardée, celle des navigateurs et de yt-dlp.
fn canonical(dir: PathBuf) -> PathBuf {
    let resolved = std::fs::canonicalize(&dir).unwrap_or(dir);
    #[cfg(windows)]
    if let Some(rest) = resolved.to_str().and_then(|path| path.strip_prefix(r"\\?\")) {
        if rest.as_bytes().get(1) == Some(&b':') {
            return PathBuf::from(rest);
        }
    }
    resolved
}

/// `profiles.ini` de Firefox : `[ProfileN]` donne `Name`, `Path` (relatif au
/// dossier si `IsRelative=1`) et `Default=1` ; une section `[Install…]` donne
/// le profil par défaut de chaque installation, qui l'emporte.
fn firefox_profiles(text: &str, root: &Path) -> Vec<(PathBuf, String, Option<String>, bool)> {
    let mut sections: Vec<(String, HashMap<String, String>)> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if let Some(name) = line.strip_prefix('[').and_then(|line| line.strip_suffix(']')) {
            sections.push((name.to_owned(), HashMap::new()));
        } else if let (Some((key, value)), Some((_, values))) = (line.split_once('='), sections.last_mut()) {
            values.insert(key.trim().to_owned(), value.trim().to_owned());
        }
    }
    let installs: Vec<&str> = sections
        .iter()
        .filter(|(name, _)| name.starts_with("Install"))
        .filter_map(|(_, values)| values.get("Default").map(String::as_str))
        .collect();
    let resolve = |values: &HashMap<String, String>| {
        let path = values.get("Path")?;
        if path.is_empty() {
            return None;
        }
        Some(if values.get("IsRelative").map(String::as_str) == Some("0") {
            PathBuf::from(path)
        } else {
            root.join(path)
        })
    };
    sections
        .iter()
        .filter(|(name, _)| name.starts_with("Profile"))
        .filter_map(|(_, values)| {
            let dir = resolve(values)?;
            let path = values.get("Path").map(String::as_str).unwrap_or_default();
            let default = if installs.is_empty() {
                values.get("Default").map(String::as_str) == Some("1")
            } else {
                installs.contains(&path)
            };
            let name = values
                .get("Name")
                .filter(|name| !name.is_empty())
                .cloned()
                .unwrap_or_else(|| folder_name(&dir));
            Some((dir, name, None, default))
        })
        .collect()
}

/// `Local State` d'un navigateur Chromium : `profile.info_cache` associe le
/// dossier de chaque profil à son nom et au compte connecté. Sans ce fichier,
/// le dossier `Default` seul reste proposé.
fn chromium_profiles(root: &Path) -> Vec<(PathBuf, String, Option<String>, bool)> {
    match std::fs::read(root.join("Local State")) {
        Ok(bytes) => chromium_local_state(&bytes, root),
        Err(_) if root.join("Default").is_dir() => {
            vec![(root.join("Default"), "Default".to_owned(), None, false)]
        }
        Err(_) => Vec::new(),
    }
}

fn chromium_local_state(bytes: &[u8], root: &Path) -> Vec<(PathBuf, String, Option<String>, bool)> {
    let Ok(state) = serde_json::from_slice::<serde_json::Value>(bytes) else {
        return Vec::new();
    };
    let Some(cache) = state["profile"]["info_cache"].as_object() else {
        return Vec::new();
    };
    cache
        .iter()
        // Un nom de dossier venu du fichier ne doit jamais sortir du dossier
        // du navigateur.
        .filter(|(folder, _)| {
            !folder.is_empty()
                && !folder.contains(['/', '\\'])
                && *folder != "."
                && *folder != ".."
                && *folder != "System Profile"
                && *folder != "Guest Profile"
        })
        .map(|(folder, info)| {
            let text = |key: &str| {
                info[key]
                    .as_str()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_owned)
            };
            let name = text("name")
                .or_else(|| text("gaia_name"))
                .unwrap_or_else(|| folder.clone());
            (root.join(folder), name, text("user_name"), false)
        })
        .collect()
}

fn folder_name(dir: &Path) -> String {
    dir.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Essais de l'interface : `SION_GPUI_TEST_BROWSER_PROFILES` décrit des
/// profils fictifs, `firefox=Perso,Travail;chrome=Picsou`, le premier étant
/// le plus récent ; avec `SION_GPUI_TEST_BROWSERS` seul, aucun profil. Leurs dossiers n'existent pas : yt-dlp factice les reçoit
/// tels quels.
#[cfg(debug_assertions)]
fn test_profiles(browser: Browser) -> Option<Vec<BrowserProfile>> {
    // Navigateurs d'essai sans profils décrits : aucun profil, jamais ceux de
    // la machine qui fait tourner l'essai.
    let spec = match std::env::var("SION_GPUI_TEST_BROWSER_PROFILES") {
        Ok(spec) => spec,
        Err(_) if std::env::var("SION_GPUI_TEST_BROWSERS").is_ok_and(|list| !list.is_empty()) => {
            String::new()
        }
        Err(_) => return None,
    };
    let names = spec
        .split(';')
        .filter_map(|entry| entry.split_once('='))
        .find(|(id, _)| id.trim() == browser.id())
        .map(|(_, names)| names)
        .unwrap_or("");
    let now = chrono::Utc::now().timestamp_millis();
    Some(
        names
            .split(',')
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .enumerate()
            .map(|(index, name)| BrowserProfile {
                browser,
                dir: PathBuf::from(format!("/nonexistent-sion-test/{}/{name}", browser.id())),
                name: name.to_owned(),
                account: None,
                default: index == 0 && browser == Browser::Firefox,
                used: Some(now - index as i64 * 86_400_000),
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn firefox_profiles_ini_gives_names_folders_and_the_install_default() {
        let root = Path::new("/home/moi/.config/mozilla/firefox");
        let ini = "[Install4F96D1932A9F858E]\nDefault=Profiles/abcd.default-release\nLocked=1\n\n\
                   [Profile1]\nName=Travail\nIsRelative=1\nPath=Profiles/efgh.travail\nDefault=1\n\n\
                   [Profile0]\nName=default-release\nIsRelative=1\nPath=Profiles/abcd.default-release\n\n\
                   [Profile2]\nName=Ailleurs\nIsRelative=0\nPath=/mnt/data/ffprofil\n\n\
                   [Profile3]\nName=Sans dossier\nIsRelative=1\nPath=\n\n\
                   [General]\nStartWithLastProfile=1\nVersion=2\n";
        let profiles = firefox_profiles(ini, root);
        assert_eq!(
            profiles,
            vec![
                (root.join("Profiles/efgh.travail"), "Travail".to_owned(), None, false),
                (root.join("Profiles/abcd.default-release"), "default-release".to_owned(), None, true),
                (PathBuf::from("/mnt/data/ffprofil"), "Ailleurs".to_owned(), None, false),
            ]
        );
        // Ancien format sans section Install : `Default=1` décide.
        let legacy = firefox_profiles("[Profile0]\nName=Moi\nIsRelative=1\nPath=x.default\nDefault=1\n", root);
        assert_eq!(legacy, vec![(root.join("x.default"), "Moi".to_owned(), None, true)]);
    }

    #[test]
    fn chromium_local_state_names_profiles_and_never_leaves_the_browser_folder() {
        let root = Path::new("/home/moi/.config/google-chrome");
        let state = r#"{"profile":{"last_used":"Profile 1","info_cache":{
            "Default":{"name":"Personne 1","user_name":""},
            "Profile 1":{"name":"Picsou","user_name":"picsou@exemple.fr"},
            "Profile 2":{"name":"","gaia_name":"Boulot"},
            "../evasion":{"name":"Non"},
            "Guest Profile":{"name":"Invité"}
        }}}"#
            .as_bytes();
        let mut profiles = chromium_local_state(state, root);
        profiles.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(
            profiles,
            vec![
                (root.join("Default"), "Personne 1".to_owned(), None, false),
                (root.join("Profile 1"), "Picsou".to_owned(), Some("picsou@exemple.fr".to_owned()), false),
                (root.join("Profile 2"), "Boulot".to_owned(), None, false),
            ]
        );
        assert!(chromium_local_state(b"pas du json", root).is_empty());
    }

    #[test]
    fn profiles_need_a_cookie_database_and_sort_by_last_use() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path();
        std::fs::create_dir_all(root.join("Default/Network")).unwrap();
        std::fs::write(root.join("Default/Network/Cookies"), b"").unwrap();
        std::fs::create_dir_all(root.join("Profile 3")).unwrap();
        std::fs::write(root.join("Profile 3/Cookies"), b"").unwrap();
        std::fs::create_dir_all(root.join("Profile 4")).unwrap();
        assert!(cookie_database(Browser::Chrome, &root.join("Default")).is_some());
        assert!(cookie_database(Browser::Chrome, &root.join("Profile 3")).is_some());
        assert!(cookie_database(Browser::Chrome, &root.join("Profile 4")).is_none());
        assert!(cookie_database(Browser::Firefox, &root.join("Default")).is_none());

        let profile = |name: &str, used: Option<i64>, default: bool| BrowserProfile {
            browser: Browser::Firefox,
            dir: root.join(name),
            name: name.to_owned(),
            account: None,
            default,
            used,
        };
        let mut profiles = vec![
            profile("ancien", Some(1), false),
            profile("jamais", None, false),
            profile("Récent", Some(9), false),
            profile("défaut", Some(1), true),
        ];
        sort(&mut profiles);
        let names: Vec<&str> = profiles.iter().map(|profile| profile.name.as_str()).collect();
        assert_eq!(names, ["Récent", "défaut", "ancien", "jamais"]);
    }

    #[test]
    fn debug_hides_names_accounts_and_folders() {
        let profile = BrowserProfile {
            browser: Browser::Chrome,
            dir: PathBuf::from("/home/secret-dossier/Profile 1"),
            name: "Nom secret".into(),
            account: Some("secret@exemple.fr".into()),
            default: false,
            used: None,
        };
        let debug = format!("{profile:?}");
        for secret in ["secret-dossier", "Nom secret", "secret@exemple.fr"] {
            assert!(!debug.contains(secret), "{debug}");
        }
    }
}
