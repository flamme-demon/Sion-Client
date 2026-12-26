//! Detects an open Tauri client.
//!
//! The import moves the session: it is only allowed when Sion (Tauri) is
//! closed, otherwise the Tauri engine could rewrite the database during the
//! copy, or end up with two diverging encryption stores.
//!
//! Observed names: `sion-client` (Linux, AppImage and development binary) and
//! `Sion Client.exe` (Windows, `productName` of `tauri.conf.json`). GPUI is
//! called `sion-gpui` and must of course not detect itself.

/// True when a process of the Tauri client runs on this machine.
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
    // macOS: the process detection is not implemented here; the manual import
    // stays protected by the file checks.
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
