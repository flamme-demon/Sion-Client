//! Priorities of the screen capture during a share (Windows).
//!
//! The Windows capture (WGC, in libwebrtc) copies each frame from the graphics
//! card then waits for the end of this copy: a game that uses 100 % of the card
//! makes it go after all its own work. The conversion of the frame then runs on
//! the capture thread, competing with the threads of the game. Seen in a real
//! call: only 11 to 17 frames per second captured out of 30 while playing.
//!
//! During a share, Sion therefore asks Windows for:
//! - the "high" GPU priority class for its process, like OBS
//!   (`D3DKMTSetProcessSchedulingPriorityClass`), given back at the end of the
//!   share;
//! - the "above normal" priority for the capture thread.
//!
//! `SION_SHARE_PRIORITY=off` turns both off, to compare or troubleshoot.
//! Nothing changes outside Windows.

/// True unless `SION_SHARE_PRIORITY` is `off` (or `0`, `non`).
fn active(valeur: Option<&str>) -> bool {
    !matches!(
        valeur.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("off" | "0" | "non" | "false")
    )
}

/// Held during the share: the original GPU class comes back when the last guard
/// falls (a restarted share may overlap the old one).
pub struct GardePriorite {
    #[cfg(windows)]
    gpu: bool,
}

/// Raises the priorities of the calling thread (the capture one) and of the
/// process. Never fails: a refusal is logged, the share goes on as before.
pub fn pendant_le_partage() -> GardePriorite {
    if !active(std::env::var("SION_SHARE_PRIORITY").ok().as_deref()) {
        log::info!("[Sion][partage] priorités : désactivées (SION_SHARE_PRIORITY=off)");
        return GardePriorite {
            #[cfg(windows)]
            gpu: false,
        };
    }
    #[cfg(windows)]
    {
        let fil = windows_impl::monter_fil();
        let gpu = windows_impl::monter_gpu();
        log::info!(
            "[Sion][partage] priorités : fil de capture {fil}, carte graphique {}",
            gpu.1
        );
        GardePriorite { gpu: gpu.0 }
    }
    #[cfg(not(windows))]
    GardePriorite {}
}

#[cfg(windows)]
impl Drop for GardePriorite {
    fn drop(&mut self) {
        if self.gpu {
            windows_impl::rendre_gpu();
        }
    }
}

#[cfg(windows)]
mod windows_impl {
    use crate::sync_ext::LockExt;
    use std::sync::Mutex;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
    use windows::Win32::System::Threading::{
        GetCurrentProcess, GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL,
    };
    use windows::core::{s, w};

    /// `D3DKMT_SCHEDULINGPRIORITYCLASS` (d3dkmthk.h).
    const NORMALE: i32 = 2;
    const HAUTE: i32 = 4;

    type Fixer = unsafe extern "system" fn(HANDLE, i32) -> i32;
    type Lire = unsafe extern "system" fn(HANDLE, *mut i32) -> i32;

    /// Active guards and class to give back when the last one falls.
    static ETAT: Mutex<(usize, i32)> = Mutex::new((0, NORMALE));

    fn nom(classe: i32) -> &'static str {
        match classe {
            0 => "minimale",
            1 => "sous la normale",
            2 => "normale",
            3 => "au-dessus de la normale",
            4 => "haute",
            5 => "temps réel",
            _ => "inconnue",
        }
    }

    fn fonctions() -> Option<(Fixer, Lire)> {
        // SAFETY: gdi32 has exported these two functions since Windows 7, with
        // exactly these signatures (32-bit NTSTATUS).
        unsafe {
            let gdi = GetModuleHandleW(w!("gdi32.dll"))
                .or_else(|_| LoadLibraryW(w!("gdi32.dll")))
                .ok()?;
            let fixer = GetProcAddress(gdi, s!("D3DKMTSetProcessSchedulingPriorityClass"))?;
            let lire = GetProcAddress(gdi, s!("D3DKMTGetProcessSchedulingPriorityClass"))?;
            Some((
                std::mem::transmute::<unsafe extern "system" fn() -> isize, Fixer>(fixer),
                std::mem::transmute::<unsafe extern "system" fn() -> isize, Lire>(lire),
            ))
        }
    }

    pub fn monter_fil() -> String {
        // SAFETY: pseudo-handle of the current thread, always valid.
        match unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL) } {
            Ok(()) => "au-dessus de la normale".to_owned(),
            Err(erreur) => format!("refusé ({erreur})"),
        }
    }

    /// Returns (taken, log text).
    pub fn monter_gpu() -> (bool, String) {
        let mut etat = ETAT.lock_or_recover();
        if etat.0 > 0 {
            etat.0 += 1;
            return (true, "déjà haute (partage précédent)".to_owned());
        }
        let Some((fixer, lire)) = fonctions() else {
            return (false, "inchangée (fonctions D3DKMT absentes)".to_owned());
        };
        // SAFETY: pseudo-handle of the current process; `avant` is a local i32
        // valid during the call.
        let mut avant = NORMALE;
        if unsafe { lire(GetCurrentProcess(), &mut avant) } != 0 {
            avant = NORMALE;
        }
        if avant >= HAUTE {
            return (false, format!("déjà {}", nom(avant)));
        }
        // SAFETY: same, valid class of the enumeration.
        let statut = unsafe { fixer(GetCurrentProcess(), HAUTE) };
        if statut != 0 {
            return (
                false,
                format!(
                    "refusée (NTSTATUS 0x{:08X}), reste {}",
                    statut as u32,
                    nom(avant)
                ),
            );
        }
        *etat = (1, avant);
        (true, format!("haute (était {})", nom(avant)))
    }

    pub fn rendre_gpu() {
        let mut etat = ETAT.lock_or_recover();
        etat.0 = etat.0.saturating_sub(1);
        if etat.0 > 0 {
            return;
        }
        let Some((fixer, _)) = fonctions() else {
            return;
        };
        // SAFETY: pseudo-handle of the current process, remembered class.
        let statut = unsafe { fixer(GetCurrentProcess(), etat.1) };
        if statut == 0 {
            log::info!(
                "[Sion][partage] priorités : carte graphique rendue ({})",
                nom(etat.1)
            );
        } else {
            log::warn!(
                "[Sion][partage] priorités : carte graphique non rendue (NTSTATUS 0x{:08X})",
                statut as u32
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seul_off_desactive_les_priorites() {
        assert!(active(None));
        assert!(active(Some("on")));
        assert!(active(Some("")));
        for valeur in ["off", "OFF", " off ", "0", "non", "false"] {
            assert!(!active(Some(valeur)), "{valeur:?}");
        }
    }

    #[test]
    fn la_garde_ne_fait_jamais_echouer_le_partage() {
        let garde = pendant_le_partage();
        drop(garde);
    }
}
