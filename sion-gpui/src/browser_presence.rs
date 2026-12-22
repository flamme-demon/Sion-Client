//! Navigateurs présents sur cet appareil, pour la relance « navigateur » de
//! l'import vidéo : seuls ceux dont yt-dlp trouverait le dossier de données
//! sont proposés, avec l'icône que le système affiche déjà pour eux.
//!
//! Seule l'existence du dossier racine de chaque navigateur est vérifiée ici ;
//! ses profils sont décrits par `browser_profiles.rs` et la politique reste
//! dans `video_browser.rs`. Les icônes viennent du thème d'icônes (Linux) ou de
//! l'exécutable du navigateur (Windows) ; Sion n'en embarque aucune.
use crate::video_browser::Browser;
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PresentBrowser {
    pub browser: Browser,
    /// PNG ou SVG à afficher ; `None` : initiale du navigateur.
    pub icon: Option<PathBuf>,
}

/// Navigateurs installés dont le dossier de données existe, relevés une fois
/// par lancement (le rendu les redemande à chaque image). Si aucun n'est
/// trouvé (installation atypique), tous restent proposés plutôt qu'aucun.
pub(crate) fn present() -> Vec<PresentBrowser> {
    static PRESENT: std::sync::OnceLock<Vec<PresentBrowser>> = std::sync::OnceLock::new();
    PRESENT.get_or_init(detect).clone()
}

fn detect() -> Vec<PresentBrowser> {
    #[cfg(debug_assertions)]
    if let Some(list) = std::env::var("SION_GPUI_TEST_BROWSERS").ok().filter(|list| !list.is_empty()) {
        return list
            .split(',')
            .filter_map(|id| Browser::ALL.into_iter().find(|b| b.id() == id.trim()))
            .map(|browser| PresentBrowser { browser, icon: None })
            .collect();
    }
    let found: Vec<_> = Browser::ALL
        .into_iter()
        .filter(|browser| data_dirs(*browser).iter().any(|dir| dir.is_dir()))
        .filter_map(|browser| {
            let icon = icon(browser);
            // Sous Linux, un profil laissé par un navigateur désinstallé ne
            // compte pas : il faut aussi son programme ou son icône (Flatpak).
            #[cfg(target_os = "linux")]
            if icon.is_none() && !on_path(browser) {
                return None;
            }
            Some(PresentBrowser { browser, icon })
        })
        .collect();
    if found.is_empty() {
        Browser::ALL
            .into_iter()
            .map(|browser| PresentBrowser {
                browser,
                icon: None,
            })
            .collect()
    } else {
        found
    }
}

/// Dossiers de données du navigateur : ceux où yt-dlp cherche ses cookies,
/// plus les installations Flatpak et Snap des navigateurs Chromium, que Sion
/// lui désigne par le dossier exact du profil (`browser_profiles`).
pub(crate) fn data_dirs(browser: Browser) -> Vec<PathBuf> {
    let Some(base) = directories::BaseDirs::new() else {
        return Vec::new();
    };
    #[cfg(windows)]
    {
        let roaming = base.config_dir();
        let local = base.data_local_dir();
        match browser {
            // Mêmes dossiers que yt-dlp, version du Microsoft Store comprise.
            Browser::Firefox => vec![
                roaming.join(r"Mozilla\Firefox\Profiles"),
                local.join(
                    r"Packages\Mozilla.Firefox_n80bbvh6b1yt2\LocalCache\Roaming\Mozilla\Firefox\Profiles",
                ),
            ],
            Browser::Chrome => vec![local.join(r"Google\Chrome\User Data")],
            Browser::Brave => vec![local.join(r"BraveSoftware\Brave-Browser\User Data")],
            Browser::Vivaldi => vec![local.join(r"Vivaldi\User Data")],
            Browser::Chromium => vec![local.join(r"Chromium\User Data")],
            Browser::Edge => vec![local.join(r"Microsoft\Edge\User Data")],
        }
    }
    #[cfg(not(windows))]
    {
        let home = base.home_dir();
        let config = base.config_dir();
        match browser {
            // Mêmes dossiers que yt-dlp (`_firefox_browser_dirs`) : depuis
            // Firefox 147, une nouvelle installation range ses profils dans
            // le dossier de configuration XDG, Flatpak compris.
            Browser::Firefox => vec![
                config.join("mozilla/firefox"),
                home.join(".mozilla/firefox"),
                home.join(".var/app/org.mozilla.firefox/config/mozilla/firefox"),
                home.join(".var/app/org.mozilla.firefox/.mozilla/firefox"),
                home.join("snap/firefox/common/.mozilla/firefox"),
            ],
            Browser::Chrome => vec![
                config.join("google-chrome"),
                home.join(".var/app/com.google.Chrome/config/google-chrome"),
            ],
            Browser::Brave => vec![
                config.join("BraveSoftware/Brave-Browser"),
                home.join(".var/app/com.brave.Browser/config/BraveSoftware/Brave-Browser"),
            ],
            Browser::Vivaldi => vec![
                config.join("vivaldi"),
                home.join(".var/app/com.vivaldi.Vivaldi/config/vivaldi"),
            ],
            Browser::Chromium => vec![
                config.join("chromium"),
                home.join(".var/app/org.chromium.Chromium/config/chromium"),
                home.join("snap/chromium/common/chromium"),
            ],
            Browser::Edge => vec![
                config.join("microsoft-edge"),
                home.join(".var/app/com.microsoft.Edge/config/microsoft-edge"),
            ],
        }
    }
}

/// Icône du thème hicolor (paquet, Flatpak, Snap), la plus proche de 64 px.
#[cfg(target_os = "linux")]
fn icon(browser: Browser) -> Option<PathBuf> {
    let names: &[&str] = match browser {
        Browser::Firefox => &["firefox", "org.mozilla.firefox", "firefox-esr"],
        Browser::Chrome => &["google-chrome", "com.google.Chrome", "google-chrome-stable"],
        Browser::Brave => &["brave-browser", "com.brave.Browser", "brave", "brave-desktop"],
        Browser::Vivaldi => &["vivaldi", "com.vivaldi.Vivaldi", "vivaldi-stable"],
        Browser::Chromium => &["chromium", "org.chromium.Chromium", "chromium-browser"],
        Browser::Edge => &["microsoft-edge", "com.microsoft.Edge", "microsoft-edge-stable"],
    };
    let mut bases = Vec::new();
    if let Some(base) = directories::BaseDirs::new() {
        bases.push(base.data_dir().to_path_buf());
        bases.push(base.data_dir().join("flatpak/exports/share"));
    }
    let system = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|dirs| !dirs.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    bases.extend(system.split(':').filter(|dir| !dir.is_empty()).map(PathBuf::from));
    bases.push("/var/lib/flatpak/exports/share".into());
    bases.push("/var/lib/snapd/desktop".into());
    let mut candidates = Vec::new();
    for size in ["64x64", "48x48", "128x128", "96x96", "256x256", "32x32"] {
        for base in &bases {
            for name in names {
                candidates.push(base.join(format!("icons/hicolor/{size}/apps/{name}.png")));
            }
        }
    }
    for base in &bases {
        for name in names {
            candidates.push(base.join(format!("icons/hicolor/scalable/apps/{name}.svg")));
            candidates.push(base.join(format!("pixmaps/{name}.png")));
            candidates.push(base.join(format!("pixmaps/{name}.svg")));
        }
    }
    candidates.into_iter().find(|path| path.is_file())
}

/// Programme du navigateur dans le PATH.
#[cfg(target_os = "linux")]
fn on_path(browser: Browser) -> bool {
    let programs: &[&str] = match browser {
        Browser::Firefox => &["firefox", "firefox-esr"],
        Browser::Chrome => &["google-chrome", "google-chrome-stable"],
        Browser::Brave => &["brave", "brave-browser"],
        Browser::Vivaldi => &["vivaldi", "vivaldi-stable"],
        Browser::Chromium => &["chromium", "chromium-browser"],
        Browser::Edge => &["microsoft-edge", "microsoft-edge-stable"],
    };
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path)
        .any(|dir| programs.iter().any(|program| dir.join(program).is_file()))
}

/// Icône de l'exécutable du navigateur, convertie une fois en PNG dans le
/// cache de Sion (`cache/browser-icons`).
#[cfg(windows)]
fn icon(browser: Browser) -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let (program_files, program_files_x86, local) =
        (var("ProgramFiles"), var("ProgramFiles(x86)"), var("LOCALAPPDATA"));
    let relative: &[(&Option<PathBuf>, &str)] = match browser {
        Browser::Firefox => &[
            (&program_files, r"Mozilla Firefox\firefox.exe"),
            (&program_files_x86, r"Mozilla Firefox\firefox.exe"),
            (&local, r"Mozilla Firefox\firefox.exe"),
        ],
        Browser::Chrome => &[
            (&program_files, r"Google\Chrome\Application\chrome.exe"),
            (&program_files_x86, r"Google\Chrome\Application\chrome.exe"),
            (&local, r"Google\Chrome\Application\chrome.exe"),
        ],
        Browser::Brave => &[
            (&program_files, r"BraveSoftware\Brave-Browser\Application\brave.exe"),
            (&local, r"BraveSoftware\Brave-Browser\Application\brave.exe"),
        ],
        Browser::Vivaldi => &[
            (&local, r"Vivaldi\Application\vivaldi.exe"),
            (&program_files, r"Vivaldi\Application\vivaldi.exe"),
        ],
        Browser::Chromium => &[(&local, r"Chromium\Application\chrome.exe")],
        Browser::Edge => &[
            (&program_files_x86, r"Microsoft\Edge\Application\msedge.exe"),
            (&program_files, r"Microsoft\Edge\Application\msedge.exe"),
        ],
    };
    let exe = relative
        .iter()
        .filter_map(|(root, path)| root.as_ref().map(|root| root.join(path)))
        .find(|path| path.is_file())?;
    let folder = crate::config::directory().ok()?.join("cache").join("browser-icons");
    std::fs::create_dir_all(&folder).ok()?;
    let png = folder.join(format!("{}.png", browser.id()));
    export_icon(&exe, &png, 64)?;
    Some(png)
}

#[cfg(not(any(target_os = "linux", windows)))]
fn icon(_: Browser) -> Option<PathBuf> {
    None
}

/// Première icône de l'exécutable, à la taille demandée, en PNG RGBA.
#[cfg(windows)]
fn export_icon(exe: &std::path::Path, png: &std::path::Path, size: i32) -> Option<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
        DeleteObject, GetDIBits,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        DestroyIcon, GetIconInfo, HICON, ICONINFO, PrivateExtractIconsW,
    };
    let mut name = [0u16; 260];
    let wide: Vec<u16> = exe.as_os_str().encode_wide().collect();
    if wide.len() >= name.len() {
        return None;
    }
    name[..wide.len()].copy_from_slice(&wide);
    let mut icons = [HICON::default()];
    // SAFETY: tampons possédés ici ; chaque handle Win32 est libéré avant retour.
    unsafe {
        let count = PrivateExtractIconsW(&name, 0, size, size, Some(&mut icons), None, 0);
        if count == 0 || count == u32::MAX || icons[0].is_invalid() {
            return None;
        }
        let icon = icons[0];
        let mut info = ICONINFO::default();
        let pixels = (|| {
            GetIconInfo(icon, &mut info).ok()?;
            let mut header = BITMAPINFO::default();
            header.bmiHeader = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size,
                biHeight: -size,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            };
            let dc = CreateCompatibleDC(None);
            let mut pixels = vec![0u8; (size * size * 4) as usize];
            let lines = GetDIBits(
                dc,
                info.hbmColor,
                0,
                size as u32,
                Some(pixels.as_mut_ptr().cast()),
                &mut header,
                DIB_RGB_COLORS,
            );
            let _ = DeleteDC(dc);
            (lines == size).then_some(pixels)
        })();
        if !info.hbmColor.is_invalid() {
            let _ = DeleteObject(info.hbmColor.into());
        }
        if !info.hbmMask.is_invalid() {
            let _ = DeleteObject(info.hbmMask.into());
        }
        let _ = DestroyIcon(icon);
        let mut pixels = pixels?;
        // BGRA → RGBA ; une icône ancienne sans alpha serait toute transparente.
        let without_alpha = pixels.chunks_exact(4).all(|px| px[3] == 0);
        for px in pixels.chunks_exact_mut(4) {
            px.swap(0, 2);
            if without_alpha {
                px[3] = 255;
            }
        }
        image::RgbaImage::from_raw(size as u32, size as u32, pixels)?
            .save(png)
            .ok()
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn every_browser_has_data_dirs() {
        for browser in Browser::ALL {
            assert!(!data_dirs(browser).is_empty(), "{browser:?}");
        }
    }

    #[test]
    fn firefox_147_xdg_profiles_are_found_like_yt_dlp() {
        let dirs = data_dirs(Browser::Firefox);
        let config = directories::BaseDirs::new().unwrap().config_dir().join("mozilla/firefox");
        assert_eq!(dirs.first(), Some(&config));
        assert!(dirs.iter().any(|dir| dir.ends_with(".var/app/org.mozilla.firefox/config/mozilla/firefox")));
        assert!(dirs.iter().any(|dir| dir.ends_with(".mozilla/firefox")));
    }
}
