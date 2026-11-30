//! Détection du client Tauri ouvert.
//!
//! La reprise déplace la session : elle n'est permise que si Sion (Tauri) est
//! fermé, sinon le moteur Tauri pourrait réécrire la base pendant la copie,
//! ou se retrouver avec deux magasins de chiffrement divergents.
//!
//! Noms observés : `sion-client` (Linux, AppImage et binaire de développement)
//! et `Sion Client.exe` (Windows, `productName` de `tauri.conf.json`). GPUI
//! s'appelle `sion-gpui` et ne doit évidemment pas se détecter lui-même.

/// Vrai si un processus du client Tauri tourne sur cette machine.
pub fn tauri_est_ouvert() -> bool {
    processus_taurais().iter().any(|nom| est_client_tauri(nom))
}

fn est_client_tauri(nom: &str) -> bool {
    let nom = nom.trim().to_ascii_lowercase();
    nom == "sion"
        || nom == "sion-client"
        || nom.starts_with("sion-client")
        || nom == "sion client"
        || nom == "sion client.exe"
}

#[cfg(target_os = "linux")]
fn processus_taurais() -> Vec<String> {
    let mut noms = Vec::new();
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return noms;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if !name.to_string_lossy().bytes().all(|byte| byte.is_ascii_digit()) {
            continue;
        }
        let Ok(comm) = std::fs::read_to_string(entry.path().join("comm")) else {
            continue;
        };
        noms.push(comm.trim().to_owned());
    }
    noms
}

#[cfg(windows)]
fn processus_taurais() -> Vec<String> {
    use windows::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };

    let mut noms = Vec::new();
    let Ok(snapshot) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return noms;
    };
    if snapshot == INVALID_HANDLE_VALUE {
        return noms;
    }
    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    if unsafe { Process32FirstW(snapshot, &mut entry) }.is_ok() {
        loop {
            let fin = entry
                .szExeFile
                .iter()
                .position(|unit| *unit == 0)
                .unwrap_or(entry.szExeFile.len());
            noms.push(String::from_utf16_lossy(&entry.szExeFile[..fin]));
            if unsafe { Process32NextW(snapshot, &mut entry) }.is_err() {
                break;
            }
        }
    }
    let _ = unsafe { CloseHandle(snapshot) };
    noms
}

#[cfg(not(any(target_os = "linux", windows)))]
fn processus_taurais() -> Vec<String> {
    // macOS : la détection de processus n'est pas implémentée ici ; la reprise
    // manuelle reste protégée par les vérifications de fichiers.
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_tauri_names_match() {
        assert!(est_client_tauri("sion-client"));
        assert!(est_client_tauri("Sion Client.exe"));
        assert!(est_client_tauri("Sion"));
        assert!(!est_client_tauri("sion-gpui"));
        assert!(!est_client_tauri("WebKitWebProcess"));
        assert!(!est_client_tauri("cargo"));
    }

    #[test]
    fn current_process_is_not_mistaken_for_tauri() {
        assert!(!est_client_tauri(
            std::env::current_exe()
                .ok()
                .and_then(|path| path.file_name().map(|name| name.to_string_lossy().into_owned()))
                .unwrap_or_default()
                .as_str()
        ));
    }
}
