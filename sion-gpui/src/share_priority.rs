//! Priorités de la capture d'écran pendant un partage (Windows).
//!
//! La capture Windows (WGC, dans libwebrtc) copie chaque image depuis la
//! carte graphique puis attend la fin de cette copie : un jeu qui occupe la
//! carte à 100 % la fait passer après tout son travail. La conversion de
//! l'image se fait ensuite sur le fil de capture, en concurrence avec les fils
//! du jeu. Le 12/12, Narkow ne capturait ainsi que 11 à 17 images par seconde
//! sur 30 en jouant.
//!
//! Pendant un partage, Sion demande donc à Windows :
//! - la classe de priorité GPU « haute » pour son processus, comme OBS
//!   (`D3DKMTSetProcessSchedulingPriorityClass`), rendue à la fin du partage ;
//! - la priorité « au-dessus de la normale » pour le fil de capture.
//!
//! `SION_SHARE_PRIORITY=off` désactive les deux, pour comparer ou dépanner.
//! Ailleurs que sous Windows, rien n'est changé.

/// Vrai sauf si `SION_SHARE_PRIORITY` vaut `off` (ou `0`, `non`).
fn active(valeur: Option<&str>) -> bool {
    !matches!(
        valeur.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("off" | "0" | "non" | "false")
    )
}

/// Tenue pendant le partage : la classe GPU d'origine revient quand la
/// dernière garde tombe (un partage relancé peut chevaucher l'ancien).
pub struct GardePriorite {
    #[cfg(windows)]
    gpu: bool,
}

/// Monte les priorités pour le fil appelant (le fil de capture) et le
/// processus. Toujours sans échec : un refus est journalisé, le partage
/// continue comme avant.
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

    /// Gardes actives et classe à rendre quand la dernière tombe.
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
        // SAFETY : gdi32 exporte ces deux fonctions depuis Windows 7, avec
        // exactement ces signatures (NTSTATUS sur 32 bits).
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
        // SAFETY : pseudo-handle du fil courant, toujours valide.
        match unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL) } {
            Ok(()) => "au-dessus de la normale".to_owned(),
            Err(erreur) => format!("refusé ({erreur})"),
        }
    }

    /// Rend (prise, texte du journal).
    pub fn monter_gpu() -> (bool, String) {
        let mut etat = ETAT.lock().unwrap_or_else(|e| e.into_inner());
        if etat.0 > 0 {
            etat.0 += 1;
            return (true, "déjà haute (partage précédent)".to_owned());
        }
        let Some((fixer, lire)) = fonctions() else {
            return (false, "inchangée (fonctions D3DKMT absentes)".to_owned());
        };
        // SAFETY : pseudo-handle du processus courant ; `avant` est un i32
        // local valide pendant l'appel.
        let mut avant = NORMALE;
        if unsafe { lire(GetCurrentProcess(), &mut avant) } != 0 {
            avant = NORMALE;
        }
        if avant >= HAUTE {
            return (false, format!("déjà {}", nom(avant)));
        }
        // SAFETY : idem, classe valide de l'énumération.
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
        let mut etat = ETAT.lock().unwrap_or_else(|e| e.into_inner());
        etat.0 = etat.0.saturating_sub(1);
        if etat.0 > 0 {
            return;
        }
        let Some((fixer, _)) = fonctions() else {
            return;
        };
        // SAFETY : pseudo-handle du processus courant, classe mémorisée.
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
