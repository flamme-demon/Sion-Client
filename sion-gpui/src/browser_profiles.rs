//! Profiles of the browsers present, to offer the right one instead of letting
//! yt-dlp take the most recent cookie database.
//!
//! Only description files are read: `profiles.ini` for Firefox, `Local State`
//! for the Chromium browsers. The cookie databases are never opened: only their
//! modification date serves to tell when the profile was last used. The names,
//! addresses and folders stay private: `Debug` hides them, nothing is logged,
//! and the chosen folder goes through `video_browser::BrowserAccess::with_dir`
//! before reaching yt-dlp.
use crate::sync_ext::LockExt;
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
    /// Absolute folder of the profile, passed as it is to yt-dlp.
    pub dir: PathBuf,
    /// Name shown by the browser (`about:profiles`, Profiles menu).
    pub name: String,
    /// Google account connected to the Chromium profile, if any.
    pub account: Option<String>,
    /// Default Firefox profile.
    pub default: bool,
    /// Last write to the cookie database, in Unix milliseconds.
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

/// Usable profiles of the browser (a cookie database exists), most recently
/// used first. Read again every 20 s at most: the render asks for them at each
/// frame.
pub(crate) fn list(browser: Browser) -> Vec<BrowserProfile> {
    static CACHE: Mutex<Option<HashMap<Browser, (Instant, Vec<BrowserProfile>)>>> = Mutex::new(None);
    let mut cache = CACHE.lock_or_recover();
    let cache = cache.get_or_insert_with(HashMap::new);
    if let Some((read, profiles)) = cache.get(&browser)
        && read.elapsed() < FRESHNESS {
            return profiles.clone();
        }
    let profiles = discover(browser);
    cache.insert(browser, (Instant::now(), profiles.clone()));
    profiles
}

/// The profile of this folder, if it is still among those found.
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
            // On Windows, `profiles.ini` is above `Profiles`, and its relative
            // paths start from its own folder.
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

/// Most recent first; when equal, the default profile then the name.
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

/// Cookie database of the profile, where yt-dlp looks for it.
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

/// Resolved folder (links, `..`, mixed separators of `profiles.ini`). On
/// Windows, `canonicalize` returns `\\?\C:\…`: the usual `C:\…` form is kept,
/// that of the browsers and of yt-dlp.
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

/// `profiles.ini` of Firefox: `[ProfileN]` gives `Name`, `Path` (relative to
/// the folder when `IsRelative=1`) and `Default=1`; an `[Install…]` section
/// gives the default profile of each installation, which wins.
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

/// `Local State` of a Chromium browser: `profile.info_cache` ties the folder of
/// each profile to its name and to the connected account. Without this file,
/// only the `Default` folder is offered.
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
        // A folder name coming from the file must never leave the folder of the
        // browser.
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

/// Interface tests: `SION_GPUI_TEST_BROWSER_PROFILES` describes fictitious profiles,
/// `firefox=Perso,Travail;chrome=Picsou`, the first being the most recent; with
/// `SION_GPUI_TEST_BROWSERS` alone, no profile. Their folders do not exist: the fake yt-dlp
/// receives them as they are.
#[cfg(debug_assertions)]
fn test_profiles(browser: Browser) -> Option<Vec<BrowserProfile>> {
    // Test browsers without described profiles: no profile, never those of the
    // machine that runs the test.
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
        // Old format without an Install section: `Default=1` decides.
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
