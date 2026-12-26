//! Deletion of a transcription session: persisted queue of ids, state machine
//! for the resumption (404, 403, 429, 5xx) and resumption after a restart. No
//! transcription text ever enters the resumption file: only ids, the room, the
//! mode and the cursor.
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Folder of the queues, under the data folder of the profile.
pub const DOSSIER: &str = "transcript-deletion";
/// Base wait after a 5xx or a 429 without `retry_after_ms`.
pub const BACKOFF_BASE_MS: u64 = 500;
/// Limit of the local backoff (the `retry_after_ms` of the server is followed
/// as it is).
pub const BACKOFF_MAX_MS: u64 = 30_000;

/// What the user asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModeSuppression {
    /// "Withdraw my participation": only the user's own events.
    Own,
    /// "Delete the session": all the content, then kick and leave.
    All,
}

impl ModeSuppression {
    #[cfg(debug_assertions)]
    pub fn nom(self) -> &'static str {
        match self {
            Self::Own => "own",
            Self::All => "all",
        }
    }
}

/// Facts read before a deletion: power, content and joined members.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FaitsSuppression {
    pub power: i64,
    pub events: Vec<EvenementContenu>,
    pub members: Vec<String>,
}

/// A content event as the core lists it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EvenementContenu {
    pub id: String,
    pub type_: String,
    pub sender: String,
    /// Already redacted (`unsigned.redacted_because`): never queued again.
    pub supprime: bool,
}

/// Builds the initial queue. `m.room.create` and the unknown types are left
/// out; in `Own` mode, only the user's own events enter.
pub fn construire_file(
    mode: ModeSuppression,
    account: &str,
    events: &[EvenementContenu],
) -> Vec<String> {
    let mut file = Vec::new();
    for event in events {
        if event.supprime || event.id.is_empty() {
            continue;
        }
        if event.type_ == "m.room.create" || !sion_matrix::TYPES_CONTENU.contains(&event.type_.as_str()) {
            continue;
        }
        if mode == ModeSuppression::Own && event.sender != account {
            continue;
        }
        if !file.contains(&event.id) {
            file.push(event.id.clone());
        }
    }
    file
}

/// The "Delete the session" action is only offered to the starter (PL 100).
pub fn offre_suppression_complete(pouvoir: Option<i64>) -> bool {
    pouvoir.is_some_and(|niveau| niveau >= 100)
}

/// A session whose room has a tombstone must stop the local ASR when it really
/// is the session running in the current voice room.
pub fn tombe_stoppe_asr(
    voix_courante: Option<&str>,
    parent_supprime: Option<&str>,
    session_liee: Option<&str>,
    salon_supprime: &str,
) -> bool {
    voix_courante.is_some()
        && voix_courante == parent_supprime
        && session_liee == Some(salon_supprime)
}

/// Local wait after `attempts` transient failures.
pub fn backoff_ms(attempts: u32) -> u64 {
    let exposant = attempts.saturating_sub(1).min(6);
    (BACKOFF_BASE_MS * (1_u64 << exposant)).min(BACKOFF_MAX_MS)
}

/// What the engine must do after an outcome.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Etape {
    Continuer,
    Attendre(u64),
    /// 403: the queue stays intact, the user will resume by hand.
    Bloque,
}

/// Persisted queue. `done` serves the progress and the resumption; `cursor` is
/// the number of ids handled (redundant on purpose, readable in the JSON).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TacheSuppression {
    pub account: String,
    pub room: String,
    pub mode: ModeSuppression,
    #[serde(default)]
    pub session: String,
    #[serde(default)]
    pub parent: String,
    pub pending: Vec<String>,
    pub done: Vec<String>,
    #[serde(default)]
    pub kicks: Vec<String>,
    #[serde(default)]
    pub tombstone: bool,
    /// Acknowledged leave/forget: a queue whose content is empty is not
    /// finished until the room was left.
    #[serde(default)]
    pub quitte: bool,
    pub total: usize,
    pub cursor: usize,
    #[serde(default)]
    pub attempts: u32,
    #[serde(default)]
    pub deleted_at: i64,
    #[serde(default)]
    pub by: String,
}

impl TacheSuppression {
    #[allow(clippy::too_many_arguments)]
    pub fn nouvelle(
        account: &str,
        room: &str,
        mode: ModeSuppression,
        session: &str,
        parent: &str,
        file: Vec<String>,
        kicks: Vec<String>,
        deleted_at: i64,
        by: &str,
    ) -> Self {
        Self {
            account: account.to_owned(),
            room: room.to_owned(),
            mode,
            session: session.to_owned(),
            parent: parent.to_owned(),
            total: file.len(),
            pending: file,
            done: Vec::new(),
            kicks,
            tombstone: false,
            quitte: false,
            cursor: 0,
            attempts: 0,
            deleted_at,
            by: by.to_owned(),
        }
    }

    /// Next content to redact.
    pub fn prochain(&self) -> Option<&str> {
        self.pending.first().map(String::as_str)
    }

    /// Next kick, only once all the content was handled.
    pub fn prochaine_expulsion(&self) -> Option<&str> {
        if self.pending.is_empty() {
            self.kicks.first().map(String::as_str)
        } else {
            None
        }
    }

    pub fn termine(&self) -> bool {
        self.pending.is_empty() && self.kicks.is_empty() && self.quitte
    }

    pub fn progression(&self) -> (usize, usize) {
        (self.done.len(), self.total.max(self.done.len()))
    }

    /// Applies the outcome of a redaction. The id stays at the head until the
    /// operation succeeded: 429/5xx never consume it.
    pub fn appliquer(&mut self, issue: &sion_matrix::IssueRedaction) -> Etape {
        use sion_matrix::IssueRedaction as Issue;
        match issue {
            Issue::Reussi | Issue::DejaAbsent => {
                if let Some(id) = self.pending.first().cloned() {
                    self.pending.remove(0);
                    self.done.push(id);
                    self.cursor = self.done.len();
                }
                self.attempts = 0;
                Etape::Continuer
            }
            Issue::Interdit => Etape::Bloque,
            Issue::Limite(attente) => {
                self.attempts = self.attempts.saturating_add(1);
                Etape::Attendre(if *attente > 0 {
                    *attente
                } else {
                    backoff_ms(self.attempts)
                })
            }
            Issue::Temporaire(_) => {
                self.attempts = self.attempts.saturating_add(1);
                Etape::Attendre(backoff_ms(self.attempts))
            }
        }
    }

    /// Kick handled (success or non-blocking failure): go to the next one, the
    /// final leave depends on no kick.
    pub fn expulsion_traitee(&mut self) {
        if !self.kicks.is_empty() {
            self.kicks.remove(0);
        }
    }

    /// Resumption: the queue is compared with a new reading of the timeline.
    /// The ids already redacted (or gone) leave `pending` and enter `done`. No
    /// duplicate is possible after a restart.
    pub fn reprendre(&mut self, redacted: &HashSet<String>, presents: &[String]) {
        let presents: HashSet<&str> = presents.iter().map(String::as_str).collect();
        let mut restants = Vec::with_capacity(self.pending.len());
        for id in std::mem::take(&mut self.pending) {
            if redacted.contains(&id) || !presents.contains(id.as_str()) {
                if !self.done.contains(&id) {
                    self.done.push(id);
                }
            } else {
                restants.push(id);
            }
        }
        self.pending = restants;
        self.cursor = self.done.len();
    }
}

/// Stable hash (FNV-1a 64) of the account + room pair: a safe file name,
/// without Matrix characters.
pub fn empreinte(account: &str, room: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for octet in account.bytes().chain([0]).chain(room.bytes()) {
        hash ^= u64::from(octet);
        hash = hash.wrapping_mul(0x100_0000_01b3);
    }
    format!("{hash:016x}")
}

pub fn chemin(directory: &Path, account: &str, room: &str) -> PathBuf {
    directory
        .join(DOSSIER)
        .join(format!("{}.json", empreinte(account, room)))
}

/// Atomic write: temporary file then rename. A sudden stop never leaves a
/// truncated JSON in place of the queue.
pub fn ecrire(directory: &Path, tache: &TacheSuppression) -> std::io::Result<()> {
    let path = chemin(directory, &tache.account, &tache.room);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("json.tmp");
    let texte = serde_json::to_string(tache).map_err(std::io::Error::other)?;
    std::fs::write(&tmp, texte)?;
    std::fs::rename(&tmp, &path)
}

pub fn lire(directory: &Path, account: &str, room: &str) -> Option<TacheSuppression> {
    let bytes = std::fs::read(chemin(directory, account, room)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// All the queues of an account, to resume them at startup.
pub fn lister(directory: &Path, account: &str) -> Vec<TacheSuppression> {
    let Ok(entries) = std::fs::read_dir(directory.join(DOSSIER)) else {
        return Vec::new();
    };
    let mut taches = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let Ok(tache) = serde_json::from_slice::<TacheSuppression>(&bytes) else {
            continue;
        };
        if tache.account == account {
            taches.push(tache);
        }
    }
    taches.sort_by(|a, b| a.room.cmp(&b.room));
    taches
}

/// Removes the finished queue (the file does not outlive the deletion).
pub fn oublier(directory: &Path, tache: &TacheSuppression) {
    let _ = std::fs::remove_file(chemin(directory, &tache.account, &tache.room));
}

#[cfg(test)]
mod tests {
    use super::*;
    use sion_matrix::IssueRedaction as Issue;

    fn evenement(id: &str, type_: &str, sender: &str) -> EvenementContenu {
        EvenementContenu {
            id: id.into(),
            type_: type_.into(),
            sender: sender.into(),
            supprime: false,
        }
    }

    #[test]
    fn file_own_ne_garde_que_mes_evenements_de_contenu() {
        let events = vec![
            evenement("$a", "com.sion.transcript", "@moi:hs"),
            evenement("$b", "com.sion.transcript", "@autre:hs"),
            evenement("$c", "com.sion.transcript.summary", "@moi:hs"),
            evenement("$d", "m.room.message", "@moi:hs"),
            evenement("$create", "m.room.create", "@moi:hs"),
            evenement("$x", "m.reaction", "@moi:hs"),
        ];
        assert_eq!(
            construire_file(ModeSuppression::Own, "@moi:hs", &events),
            vec!["$a", "$c", "$d"]
        );
    }

    #[test]
    fn file_all_prend_tout_sauf_les_types_hors_contenu() {
        let events = vec![
            evenement("$a", "com.sion.transcript", "@moi:hs"),
            evenement("$b", "com.sion.transcript", "@autre:hs"),
            evenement("$s", "com.sion.transcript.session", "@autre:hs"),
            evenement("$create", "m.room.create", "@moi:hs"),
            evenement("$x", "m.reaction", "@autre:hs"),
        ];
        assert_eq!(
            construire_file(ModeSuppression::All, "@moi:hs", &events),
            vec!["$a", "$b", "$s"]
        );
    }

    #[test]
    fn une_file_ignore_les_evenements_deja_redacted_et_les_doublons() {
        let mut deja = evenement("$a", "com.sion.transcript", "@moi:hs");
        deja.supprime = true;
        let events = vec![deja, evenement("$b", "com.sion.transcript", "@moi:hs"), evenement("$b", "com.sion.transcript", "@moi:hs")];
        assert_eq!(construire_file(ModeSuppression::Own, "@moi:hs", &events), vec!["$b"]);
    }

    #[test]
    fn un_429_attend_et_garde_le_meme_id() {
        let mut tache = TacheSuppression::nouvelle(
            "@moi:hs", "!s:hs", ModeSuppression::Own, "s", "!v:hs",
            vec!["$a".into(), "$b".into()], vec![], 1, "@moi:hs",
        );
        assert_eq!(tache.appliquer(&Issue::Limite(1500)), Etape::Attendre(1500));
        assert_eq!(tache.prochain(), Some("$a"));
        assert!(tache.done.is_empty());
        assert_eq!(tache.appliquer(&Issue::Reussi), Etape::Continuer);
        assert_eq!(tache.prochain(), Some("$b"));
        assert_eq!(tache.done, vec!["$a"]);
    }

    #[test]
    fn un_429_sans_delai_utilise_le_backoff_exponentiel() {
        let mut tache = TacheSuppression::nouvelle(
            "@moi:hs", "!s:hs", ModeSuppression::Own, "s", "!v:hs",
            vec!["$a".into()], vec![], 1, "@moi:hs",
        );
        assert_eq!(tache.appliquer(&Issue::Limite(0)), Etape::Attendre(BACKOFF_BASE_MS));
        assert_eq!(tache.appliquer(&Issue::Temporaire("502".into())), Etape::Attendre(BACKOFF_BASE_MS * 2));
        assert_eq!(tache.prochain(), Some("$a"));
    }

    #[test]
    fn un_404_compte_comme_fait() {
        let mut tache = TacheSuppression::nouvelle(
            "@moi:hs", "!s:hs", ModeSuppression::Own, "s", "!v:hs",
            vec!["$a".into()], vec![], 1, "@moi:hs",
        );
        assert_eq!(tache.appliquer(&Issue::DejaAbsent), Etape::Continuer);
        assert!(tache.pending.is_empty());
        assert_eq!(tache.done, vec!["$a"]);
        tache.quitte = true;
        assert!(tache.termine());
    }

    #[test]
    fn un_403_arrete_et_garde_toute_la_file() {
        let mut tache = TacheSuppression::nouvelle(
            "@moi:hs", "!s:hs", ModeSuppression::All, "s", "!v:hs",
            vec!["$a".into(), "$b".into()], vec![], 1, "@moi:hs",
        );
        assert_eq!(tache.appliquer(&Issue::Interdit), Etape::Bloque);
        assert_eq!(tache.pending, vec!["$a", "$b"]);
        assert!(tache.done.is_empty());
    }

    #[test]
    fn la_reprise_retire_les_ids_deja_redacted_sans_doublon() {
        let mut tache = TacheSuppression::nouvelle(
            "@moi:hs", "!s:hs", ModeSuppression::Own, "s", "!v:hs",
            vec!["$a".into(), "$b".into(), "$c".into()], vec![], 1, "@moi:hs",
        );
        tache.done.push("$a".into());
        tache.pending.retain(|id| id != "$a");
        tache.cursor = 1;
        let redacted: HashSet<String> = ["$b".to_string()].into();
        tache.reprendre(&redacted, &["$c".to_string()]);
        assert_eq!(tache.pending, vec!["$c"]);
        assert_eq!(tache.done, vec!["$a", "$b"]);
        assert_eq!(tache.cursor, 2);
        // A second resumption doubles nothing.
        tache.reprendre(&redacted, &["$c".to_string()]);
        assert_eq!(tache.pending, vec!["$c"]);
        assert_eq!(tache.done, vec!["$a", "$b"]);
    }

    #[test]
    fn le_fichier_ne_contient_aucun_texte_de_transcription() {
        let root = std::env::temp_dir().join(format!(
            "sion-transcript-delete-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or_default()
        ));
        let mut tache = TacheSuppression::nouvelle(
            "@moi:hs", "!s:hs", ModeSuppression::Own, "s", "!v:hs",
            vec!["$a".into()], vec!["@autre:hs".into()], 1, "@moi:hs",
        );
        tache.session = "secret-session".into();
        ecrire(&root, &tache).unwrap();
        let path = chemin(&root, "@moi:hs", "!s:hs");
        let brut = std::fs::read_to_string(&path).unwrap();
        assert!(!brut.contains("Voici le texte secret de la réunion"));
        assert!(!brut.contains("\"text\""));
        let relu = lire(&root, "@moi:hs", "!s:hs").unwrap();
        assert_eq!(relu, tache);
        assert_eq!(lister(&root, "@moi:hs").len(), 1);
        oublier(&root, &tache);
        assert!(lire(&root, "@moi:hs", "!s:hs").is_none());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn la_suppression_complete_n_est_offerte_qu_a_100() {
        assert!(offre_suppression_complete(Some(100)));
        assert!(!offre_suppression_complete(Some(50)));
        assert!(!offre_suppression_complete(Some(99)));
        assert!(!offre_suppression_complete(None));
    }

    #[test]
    fn le_tombstone_arrete_l_asr_de_la_bonne_session() {
        assert!(tombe_stoppe_asr(
            Some("!v:hs"),
            Some("!v:hs"),
            Some("!s:hs"),
            "!s:hs"
        ));
        assert!(!tombe_stoppe_asr(Some("!v:hs"), Some("!v:hs"), Some("!autre:hs"), "!s:hs"));
        assert!(!tombe_stoppe_asr(Some("!v2:hs"), Some("!v:hs"), Some("!s:hs"), "!s:hs"));
        assert!(!tombe_stoppe_asr(None, Some("!v:hs"), Some("!s:hs"), "!s:hs"));
    }
}
