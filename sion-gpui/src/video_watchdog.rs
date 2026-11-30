//! Chien de garde de réception des partages d'écran distants.
//!
//! Un partage peut se figer à la réception : l'émetteur publie toujours, mais
//! plus aucune image décodée n'arrive (incident du 26/11/2026, Narkow). Ce
//! module décide, à partir des seules images reçues et de l'état de la
//! publication, quand désabonner puis réabonner la piste pour relancer le
//! décodeur. Il ne connaît ni LiveKit ni GPUI : `voice.rs` fournit l'horloge
//! (`Instant`), signale chaque image et exécute les décisions.

use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Silence toléré avant de conclure qu'un partage est figé.
pub const STALL_AFTER: Duration = Duration::from_secs(10);
/// Délai entre le désabonnement et le réabonnement.
pub const RESUBSCRIBE_GAP: Duration = Duration::from_secs(1);
/// Écart minimal entre deux reprises d'une même clé, plafonné au dernier.
pub const BACKOFF: [Duration; 5] = [
    Duration::from_secs(10),
    Duration::from_secs(20),
    Duration::from_secs(40),
    Duration::from_secs(80),
    Duration::from_secs(120),
];
/// Période fluide qui remet le compteur de reprises à zéro.
pub const HEALTHY_RESET: Duration = Duration::from_secs(30);
/// Trou entre deux images qui interrompt la période fluide.
pub const HEALTHY_GAP: Duration = Duration::from_secs(2);
/// Fenêtre de journalisation de la cadence reçue.
pub const RATE_WINDOW: Duration = Duration::from_secs(30);

/// Ce que la boucle d'événements doit faire d'un partage surveillé.
#[derive(Clone, Debug, PartialEq)]
pub enum StallAction {
    /// Le flux est figé : désabonner la piste et retirer sa pompe.
    Unsubscribe {
        key: String,
        attempt: u32,
        silent_for: Duration,
    },
    /// Le délai de désabonnement est écoulé : réabonner la piste.
    Resubscribe { key: String, attempt: u32 },
    /// Cadence reçue pendant la dernière fenêtre de journalisation.
    Rate {
        key: String,
        frames: u32,
        per_second: f32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// Silence en cours de mesure.
    Surveille,
    /// Piste désabonnée, réabonnement à venir.
    Desabonne { depuis: Instant },
    /// Réabonnement demandé, première image attendue.
    #[allow(dead_code)] // `depuis` est un repère de diagnostic, pas une décision.
    Reabonne { depuis: Instant },
}

/// Une clé surveillée : une seule entrée, quel que soit le nombre d'essais.
#[derive(Debug)]
struct Entree {
    sid: String,
    /// Depuis quand le silence est compté (abonnement, réabonnement,
    /// réaffichage).
    armee_depuis: Instant,
    derniere_image: Option<Instant>,
    eligible: bool,
    essais: u32,
    dernier_essai: Option<Instant>,
    phase: Phase,
    /// La première image de la pompe neuve doit signaler la reprise, une
    /// seule fois.
    attend_premiere: bool,
    fenetre_debut: Instant,
    fenetre_images: u32,
    /// Début de la période fluide courante (images sans trou de plus de
    /// `HEALTHY_GAP`).
    fluide_depuis: Option<Instant>,
}

#[derive(Default, Debug)]
pub struct StallWatchdog {
    entrees: HashMap<String, Entree>,
}

impl StallWatchdog {
    /// Abonnement (ou réabonnement) d'un partage. Un SID différent est une
    /// nouvelle piste : les essais de l'ancienne ne sont pas hérités. Le même
    /// SID est une pompe neuve après une reprise : le compteur d'essais et
    /// l'attente de première image restent, mais le silence repart de zéro.
    pub fn watch(&mut self, key: &str, sid: &str, now: Instant) {
        if let Some(entree) = self.entrees.get_mut(key) {
            if entree.sid == sid {
                entree.phase = Phase::Surveille;
                entree.armee_depuis = now;
                entree.derniere_image = None;
                entree.fluide_depuis = None;
                entree.fenetre_debut = now;
                entree.fenetre_images = 0;
                return;
            }
        }
        self.entrees.insert(
            key.to_owned(),
            Entree {
                sid: sid.to_owned(),
                armee_depuis: now,
                derniere_image: None,
                eligible: true,
                essais: 0,
                dernier_essai: None,
                phase: Phase::Surveille,
                attend_premiere: false,
                fenetre_debut: now,
                fenetre_images: 0,
                fluide_depuis: None,
            },
        );
    }

    /// Note une image reçue. Renvoie le numéro d'essai pour la première image
    /// qui suit un réabonnement, une seule fois par reprise.
    pub fn frame(&mut self, key: &str, now: Instant) -> Option<u32> {
        let entree = self.entrees.get_mut(key)?;
        entree.fenetre_images = entree.fenetre_images.saturating_add(1);
        // Un trou de plus de `HEALTHY_GAP` interrompt la période fluide : des
        // images au compte-gouttes ne remettent jamais le compteur à zéro.
        match entree.derniere_image {
            Some(previous) if now.saturating_duration_since(previous) <= HEALTHY_GAP => {
                if entree.fluide_depuis.is_none() {
                    entree.fluide_depuis = Some(previous);
                }
            }
            _ => entree.fluide_depuis = Some(now),
        }
        if entree.essais > 0 {
            if let Some(debut) = entree.fluide_depuis {
                if now.saturating_duration_since(debut) >= HEALTHY_RESET {
                    entree.essais = 0;
                    entree.dernier_essai = None;
                }
            }
        }
        entree.derniere_image = Some(now);
        if std::mem::take(&mut entree.attend_premiere) {
            Some(entree.essais)
        } else {
            None
        }
    }

    /// Éligibilité de la clé (partage affiché et non muet). Une clé inconnue
    /// est ignorée. Le passage de masquée à visible réarme le délai : pas de
    /// reprise immédiate au réaffichage.
    pub fn set_eligible(&mut self, key: &str, eligible: bool, now: Instant) {
        let Some(entree) = self.entrees.get_mut(key) else {
            return;
        };
        if eligible && !entree.eligible {
            entree.armee_depuis = now;
        }
        entree.eligible = eligible;
    }

    /// Vrai entre le désabonnement et le retour de la pompe.
    pub fn is_recovering(&self, key: &str) -> bool {
        self.entrees
            .get(key)
            .is_some_and(|entree| !matches!(entree.phase, Phase::Surveille))
    }

    pub fn keys(&self) -> Vec<String> {
        self.entrees.keys().cloned().collect()
    }

    pub fn forget(&mut self, key: &str) {
        self.entrees.remove(key);
    }

    pub fn clear(&mut self) {
        self.entrees.clear();
    }

    /// Décisions à exécuter maintenant, par clé triée pour un journal stable.
    pub fn poll(&mut self, now: Instant) -> Vec<StallAction> {
        let mut cles: Vec<String> = self.entrees.keys().cloned().collect();
        cles.sort();
        let mut actions = Vec::new();
        for key in cles {
            let Some(entree) = self.entrees.get_mut(&key) else {
                continue;
            };
            // 1. Réabonnement dès le délai écoulé, sans condition
            // d'éligibilité : une piste masquée entre-temps doit retrouver
            // son abonnement pour ne rien laisser suspendu.
            if let Phase::Desabonne { depuis } = entree.phase {
                if now.saturating_duration_since(depuis) >= RESUBSCRIBE_GAP {
                    entree.phase = Phase::Reabonne { depuis: now };
                    entree.armee_depuis = now;
                    entree.attend_premiere = true;
                    actions.push(StallAction::Resubscribe {
                        key: key.clone(),
                        attempt: entree.essais,
                    });
                }
            }
            // 2. Figement : silence depuis le dernier repère, et délai de
            // backoff écoulé depuis le dernier essai. Une pompe qui n'est
            // jamais revenue (phase `Reabonne`) est reprise de la même façon.
            let silence = now.saturating_duration_since(
                entree
                    .derniere_image
                    .map_or(entree.armee_depuis, |image| image.max(entree.armee_depuis)),
            );
            let delai_ecoule = if entree.essais == 0 {
                true
            } else {
                let index = ((entree.essais - 1) as usize).min(BACKOFF.len() - 1);
                entree.dernier_essai.is_some_and(|dernier| {
                    now.saturating_duration_since(dernier) >= BACKOFF[index]
                })
            };
            if matches!(entree.phase, Phase::Surveille | Phase::Reabonne { .. })
                && entree.eligible
                && silence >= STALL_AFTER
                && delai_ecoule
            {
                entree.essais += 1;
                entree.dernier_essai = Some(now);
                entree.phase = Phase::Desabonne { depuis: now };
                entree.fluide_depuis = None;
                actions.push(StallAction::Unsubscribe {
                    key: key.clone(),
                    attempt: entree.essais,
                    silent_for: silence,
                });
            }
            // 3. Cadence : une fenêtre pleine se journalise en phase calme ;
            // dans tous les cas la fenêtre repart de maintenant.
            if now.saturating_duration_since(entree.fenetre_debut) >= RATE_WINDOW {
                let images = entree.fenetre_images;
                if entree.eligible && matches!(entree.phase, Phase::Surveille) {
                    actions.push(StallAction::Rate {
                        key: key.clone(),
                        frames: images,
                        per_second: images as f32 / RATE_WINDOW.as_secs_f32(),
                    });
                }
                entree.fenetre_debut = now;
                entree.fenetre_images = 0;
            }
        }
        actions
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "@alice:sion.test";

    fn s(n: u64) -> Duration {
        Duration::from_millis(n * 1000)
    }

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn aucune_reprise_avant_dix_secondes() {
        let t0 = Instant::now();
        let mut chien = StallWatchdog::default();
        chien.watch(KEY, "sid-1", t0);
        assert!(
            chien.poll(t0 + s(9)).is_empty(),
            "rien ne doit partir avant 10 s de silence"
        );
        assert_eq!(
            chien.poll(t0 + s(10)),
            vec![StallAction::Unsubscribe {
                key: KEY.to_owned(),
                attempt: 1,
                silent_for: s(10),
            }]
        );
    }

    #[test]
    fn une_image_repousse_le_delai() {
        let t0 = Instant::now();
        let mut chien = StallWatchdog::default();
        chien.watch(KEY, "sid-1", t0);
        assert_eq!(chien.frame(KEY, t0 + s(5)), None);
        assert!(
            chien.poll(t0 + s(14)).is_empty(),
            "9 s de silence après la dernière image"
        );
        assert_eq!(
            chien.poll(t0 + s(15)),
            vec![StallAction::Unsubscribe {
                key: KEY.to_owned(),
                attempt: 1,
                silent_for: s(10),
            }]
        );
    }

    #[test]
    fn reabonnement_apres_une_seconde() {
        let t0 = Instant::now();
        let mut chien = StallWatchdog::default();
        chien.watch(KEY, "sid-1", t0);
        assert_eq!(chien.poll(t0 + s(10)).len(), 1);
        assert!(
            chien.poll(t0 + ms(10_500)).is_empty(),
            "le réabonnement attend une seconde pleine"
        );
        assert_eq!(
            chien.poll(t0 + s(11)),
            vec![StallAction::Resubscribe {
                key: KEY.to_owned(),
                attempt: 1,
            }]
        );
    }

    #[test]
    fn delai_croissant_entre_reprises() {
        let t0 = Instant::now();
        let mut chien = StallWatchdog::default();
        chien.watch(KEY, "sid-1", t0);
        let mut desabonnements = Vec::new();
        for seconde in 0..=600u64 {
            let now = t0 + s(seconde);
            for action in chien.poll(now) {
                match action {
                    StallAction::Resubscribe { key, attempt } => {
                        assert_eq!(key, KEY);
                        assert_eq!(attempt as usize, desabonnements.len());
                        chien.watch(&key, "sid-1", now);
                    }
                    StallAction::Unsubscribe { attempt, .. } => {
                        assert_eq!(attempt as usize, desabonnements.len() + 1);
                        desabonnements.push(seconde);
                    }
                    StallAction::Rate { .. } => {}
                }
            }
        }
        assert_eq!(
            desabonnements,
            vec![10, 21, 41, 81, 161, 281, 401, 521],
            "10, puis 20, 40, 80 puis 120 s entre deux reprises"
        );
    }

    #[test]
    fn masquee_ne_declenche_rien() {
        let t0 = Instant::now();
        let mut chien = StallWatchdog::default();
        chien.watch(KEY, "sid-1", t0);
        chien.set_eligible(KEY, false, t0 + s(1));
        assert!(
            chien.poll(t0 + s(60)).is_empty(),
            "une vidéo masquée n'est jamais reprise"
        );
        chien.set_eligible(KEY, true, t0 + s(60));
        assert!(
            chien.poll(t0 + s(69)).is_empty(),
            "le délai repart du réaffichage"
        );
        assert_eq!(
            chien.poll(t0 + s(70)),
            vec![StallAction::Unsubscribe {
                key: KEY.to_owned(),
                attempt: 1,
                silent_for: s(10),
            }]
        );
    }

    #[test]
    fn trente_secondes_fluides_remettent_a_zero() {
        let t0 = Instant::now();
        let mut chien = StallWatchdog::default();
        chien.watch(KEY, "sid-1", t0);
        assert_eq!(chien.poll(t0 + s(10)).len(), 1);
        assert_eq!(
            chien.poll(t0 + s(11)),
            vec![StallAction::Resubscribe {
                key: KEY.to_owned(),
                attempt: 1,
            }]
        );
        chien.watch(KEY, "sid-1", t0 + s(11));
        assert_eq!(
            chien.frame(KEY, t0 + s(12)),
            Some(1),
            "la première image signale la reprise"
        );
        let mut instant = t0 + s(12);
        while instant < t0 + s(42) {
            instant += ms(500);
            assert_eq!(chien.frame(KEY, instant), None);
        }
        assert_eq!(instant, t0 + s(42));
        // 30 s d'images sans trou : le compteur retombe à zéro, la reprise
        // suivante repart de l'essai 1.
        let mut suivants = Vec::new();
        for seconde in 43..=60u64 {
            for action in chien.poll(t0 + s(seconde)) {
                if let StallAction::Unsubscribe { attempt, .. } = action {
                    suivants.push((seconde, attempt));
                }
            }
        }
        assert_eq!(suivants, vec![(52, 1)]);
    }

    #[test]
    fn images_au_compte_gouttes_ne_remettent_pas_a_zero() {
        let t0 = Instant::now();
        let mut chien = StallWatchdog::default();
        chien.watch(KEY, "sid-1", t0);
        assert_eq!(chien.poll(t0 + s(10)).len(), 1);
        assert_eq!(
            chien.poll(t0 + s(11)),
            vec![StallAction::Resubscribe {
                key: KEY.to_owned(),
                attempt: 1,
            }]
        );
        chien.watch(KEY, "sid-1", t0 + s(11));
        // Une image toutes les 5 s pendant 60 s : aucun trou de 2 s n'est
        // comblé, la période fluide ne peut pas atteindre 30 s.
        let mut instant = t0 + s(16);
        let mut premiere = true;
        while instant <= t0 + s(76) {
            let reprise = chien.frame(KEY, instant);
            if premiere {
                assert_eq!(reprise, Some(1));
                premiere = false;
            } else {
                assert_eq!(reprise, None);
            }
            instant += s(5);
        }
        let mut prochains = Vec::new();
        for seconde in 77..=90u64 {
            for action in chien.poll(t0 + s(seconde)) {
                if let StallAction::Unsubscribe { attempt, .. } = action {
                    prochains.push((seconde, attempt));
                }
            }
        }
        assert_eq!(prochains, vec![(86, 2)]);
    }

    #[test]
    fn nouveau_sid_repart_de_zero() {
        let t0 = Instant::now();
        let mut chien = StallWatchdog::default();
        chien.watch(KEY, "A", t0);
        assert_eq!(chien.poll(t0 + s(10)).len(), 1);
        assert_eq!(chien.poll(t0 + s(11)).len(), 1);
        chien.watch(KEY, "B", t0 + s(12));
        let mut reprises = Vec::new();
        for seconde in 13..=22u64 {
            for action in chien.poll(t0 + s(seconde)) {
                if let StallAction::Unsubscribe {
                    attempt,
                    silent_for,
                    ..
                } = action
                {
                    reprises.push((seconde, attempt, silent_for));
                }
            }
        }
        assert_eq!(reprises, vec![(22, 1, s(10))]);
    }

    #[test]
    fn cadence_toutes_les_trente_secondes() {
        let t0 = Instant::now();
        let mut chien = StallWatchdog::default();
        chien.watch(KEY, "sid-1", t0);
        for image in 0..900u64 {
            let _ = chien.frame(KEY, t0 + ms(image * 1000 / 30));
        }
        assert_eq!(
            chien.poll(t0 + s(30)),
            vec![StallAction::Rate {
                key: KEY.to_owned(),
                frames: 900,
                per_second: 30.0,
            }]
        );
    }

    #[test]
    fn oubli() {
        let t0 = Instant::now();
        let mut chien = StallWatchdog::default();
        chien.watch(KEY, "sid-1", t0);
        chien.forget(KEY);
        assert!(chien.poll(t0 + s(60)).is_empty());
        assert_eq!(chien.frame(KEY, t0 + s(60)), None);
        chien.watch(KEY, "sid-2", t0);
        chien.clear();
        assert!(chien.keys().is_empty());
        assert!(chien.poll(t0 + s(60)).is_empty());
        assert_eq!(chien.frame(KEY, t0 + s(60)), None);
    }

    #[test]
    fn pompe_jamais_revenue() {
        let t0 = Instant::now();
        let mut chien = StallWatchdog::default();
        chien.watch(KEY, "sid-1", t0);
        assert_eq!(chien.poll(t0 + s(10)).len(), 1);
        assert_eq!(
            chien.poll(t0 + s(11)),
            vec![StallAction::Resubscribe {
                key: KEY.to_owned(),
                attempt: 1,
            }]
        );
        assert!(chien.is_recovering(KEY), "phase réabonnement");
        assert_eq!(
            chien.poll(t0 + s(21)),
            vec![StallAction::Unsubscribe {
                key: KEY.to_owned(),
                attempt: 2,
                silent_for: s(10),
            }],
            "la pompe n'est jamais revenue : nouvelle reprise"
        );
    }
}
