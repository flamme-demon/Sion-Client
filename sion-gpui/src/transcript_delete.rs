//! Suppression d'une session de transcription (plan 4.9) : file d'ids
//! persistée, machine d'état de reprise (404, 403, 429, 5xx) et reprise
//! après redémarrage. Aucun texte de transcription n'entre jamais dans le
//! fichier de reprise : uniquement des ids, le salon, le mode et le curseur.
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Dossier des files, sous le dossier de données du profil.
pub const DOSSIER: &str = "transcript-deletion";
/// Attente de base après un 5xx ou un 429 sans `retry_after_ms`.
pub const BACKOFF_BASE_MS: u64 = 500;
/// Plafond du backoff local (le `retry_after_ms` du serveur, lui, est suivi).
pub const BACKOFF_MAX_MS: u64 = 30_000;

/// Ce que l'utilisateur a demandé.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModeSuppression {
    /// « Retirer ma participation » : mes événements seulement.
    Own,
    /// « Supprimer la session » : tout le contenu, puis kick et leave.
    All,
}

impl ModeSuppression {
    #[cfg(any(debug_assertions, test))]
    pub fn nom(self) -> &'static str {
        match self {
            Self::Own => "own",
            Self::All => "all",
        }
    }
}

/// Faits lus avant une suppression : pouvoir, contenu et membres joints.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FaitsSuppression {
    pub power: i64,
    pub events: Vec<EvenementContenu>,
    pub members: Vec<String>,
}

/// Un événement de contenu tel que le cœur le liste.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EvenementContenu {
    pub id: String,
    pub type_: String,
    pub sender: String,
    /// Déjà redacted (`unsigned.redacted_because`) : jamais remis en file.
    pub supprime: bool,
}

/// Construit la file initiale. `m.room.create` et les types inconnus sont
/// écartés ; en mode `Own`, seuls mes événements entrent (plan 4.9).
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

/// L'action « Supprimer la session » n'est offerte qu'au starter (PL 100).
pub fn offre_suppression_complete(pouvoir: Option<i64>) -> bool {
    pouvoir.is_some_and(|niveau| niveau >= 100)
}

/// Une session dont le salon est tombstoné doit arrêter mon ASR quand c'est
/// bien cette session qui tourne dans le vocal courant.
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

/// Attente locale après `attempts` échecs transitoires.
pub fn backoff_ms(attempts: u32) -> u64 {
    let exposant = attempts.saturating_sub(1).min(6);
    (BACKOFF_BASE_MS * (1_u64 << exposant)).min(BACKOFF_MAX_MS)
}

/// Ce que le moteur doit faire après une issue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Etape {
    Continuer,
    Attendre(u64),
    /// 403 : la file reste intacte, l'utilisateur reprendra à la main.
    Bloque,
}

/// File persistée. `done` sert à la progression et à la reprise ; `cursor`
/// est le nombre d'ids traités (redondant volontaire, lisible dans le JSON).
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
    /// Leave/forget acquitté : une file dont le contenu est vide n'est pas
    /// terminée tant que le salon n'a pas été quitté.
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

    /// Prochain contenu à redacter.
    pub fn prochain(&self) -> Option<&str> {
        self.pending.first().map(String::as_str)
    }

    /// Prochaine expulsion, seulement une fois tout le contenu traité.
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

    /// Applique l'issue d'une redaction. L'id reste en tête tant que
    /// l'opération n'a pas réussi : 429/5xx ne le consomment jamais.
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

    /// Expulsion traitée (succès ou échec non bloquant) : on passe au
    /// suivant, le leave final ne dépend d'aucun kick.
    pub fn expulsion_traitee(&mut self) {
        if !self.kicks.is_empty() {
            self.kicks.remove(0);
        }
    }

    /// Reprise : la file est confrontée à une relecture du fil. Les ids déjà
    /// redacted (ou disparus) sortent de `pending` et entrent dans `done`.
    /// Aucun doublon possible après un redémarrage.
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

/// Empreinte stable (FNV-1a 64) du couple compte + salon : un nom de fichier
/// sûr, sans caractère Matrix.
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

/// Écriture atomique : fichier temporaire puis renommage. Un arrêt brutal ne
/// laisse jamais un JSON tronqué à la place de la file.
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

/// Toutes les files d'un compte, pour la reprise au démarrage.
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

/// Retire la file terminée (le fichier ne survit pas à la suppression).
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
        // Une seconde reprise ne redouble rien.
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
