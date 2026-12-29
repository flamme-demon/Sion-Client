//! **Voice** pane of the soundboard, in place.
//!
//! A saved voice opens in the panel, a text is typed, generated, listened to,
//! then added. This module only paints the screen and the state; it makes no
//! synthesis and writes nothing to Matrix by itself.
//!
//! The result is published **without** reference metadata: neither `voix`, nor
//! `ref_text`, nor `avatar`. The sound stays an ordinary one and keeps
//! appearing in the Sounds tab. Storing a private transcription in the board is
//! not the purpose of this pane.

use super::*;

// ===== start of the pure rules (can be extracted for rustc --test) =====
use std::path::PathBuf;

/// Largest number of characters of the text to say. Counted in Rust `char`
/// (Unicode code points), neither in bytes nor in UTF-16 units: an ideogram or
/// an emoji counts as 1.
pub(super) const MAX_TEXTE: usize = 500;

/// Length of the label drawn from the text.
pub(super) const MAX_LIBELLE: usize = 60;

/// A model of the catalogue, as serialised by
/// `sion_inference::tts::list_tts_models`: the keys are **snake_case** (`id`,
/// `family`, `size_mb`, `needs_reference_text`, `installed`, `path`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ModeleVoix {
    pub id: String,
    pub family: String,
    pub size_mb: u64,
    pub needs_reference_text: bool,
    pub installed: bool,
}

/// What the installation in flight concerns. A single download at a time: the
/// backend already serialises the installations, and the interface must not
/// show two concurrent progresses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Cible {
    Modele(String),
    Moteur,
}

/// What identifies the surface of a generation. An answer only applies when the
/// board, the account and the voice are still those of the start, and when the
/// write permission is still there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Contexte {
    pub board: Option<String>,
    pub compte: String,
    pub voice_event: String,
}

/// Installation in flight. The complete context (board + account + voice) is
/// frozen to judge an error and to consume the end without painting it on
/// another surface.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Installation {
    pub id: u64,
    pub cible: Cible,
    pub progression: Option<u64>,
    pub contexte: Contexte,
}

impl Installation {
    pub(super) fn terminal_pour(&self, id: u64) -> bool {
        self.id == id
    }
}

/// Installation error, distinct from the generation error. It is only painted
/// for its target and its original surface.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ErreurInstallation {
    pub cible: Cible,
    pub contexte: Contexte,
    pub message: String,
}

impl ErreurInstallation {
    pub(super) fn visible_sur(&self, cible: &Cible, actuel: &Contexte, droit: bool) -> bool {
        &self.cible == cible && correspond(&self.contexte, actuel, droit)
    }
}

/// A submitted generation. Everything that goes to the engine and everything
/// that will label the result is **frozen here**: changing the model or the text
/// afterwards alters neither the request in flight nor the label of an older
/// result.
#[derive(Clone, Debug)]
pub(super) struct Generation {
    pub id: u64,
    pub contexte: Contexte,
    pub modele: String,
    pub texte: String,
    pub libelle: String,
    pub reference_transcript: String,
    pub reference_mxc: String,
    pub engine: Option<String>,
}

/// The produced WAV. No transcription: it must not be copied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Resultat {
    pub chemin: PathBuf,
    pub libelle: String,
    pub modele: String,
}

pub(super) fn compter(texte: &str) -> usize {
    texte.chars().count()
}

/// Truncates at a `char` border: never in the middle of a byte, so never a
/// panic nor an invalid text. A group of graphemes (ZWJ emoji) may be cut.
pub(super) fn tronquer(texte: &str, max: usize) -> String {
    if compter(texte) <= max {
        return texte.to_owned();
    }
    texte.chars().take(max).collect()
}

/// Label of the produced sound: the spoken text, limited to 60 characters. No
/// separate "name" field in this pane.
pub(super) fn etiquette(texte: &str) -> String {
    tronquer(texte.trim(), MAX_LIBELLE).trim_end().to_owned()
}

/// Model selected at the opening: the **first installed** one in the order of
/// the catalogue, otherwise the first entry (not installed, with its state
/// displayed). An empty catalogue invents no choice.
pub(super) fn modele_initial(modeles: &[ModeleVoix]) -> Option<String> {
    modeles
        .iter()
        .find(|modele| modele.installed)
        .or_else(|| modeles.first())
        .map(|modele| modele.id.clone())
}

/// Refresh of the catalogue: a manual selection still present survives; when it
/// disappeared, the rule of the first installed one applies again. No
/// persistent preference is introduced.
pub(super) fn modele_apres_rafraichissement(selection: &str, modeles: &[ModeleVoix]) -> String {
    if !selection.is_empty() && modeles.iter().any(|modele| modele.id == selection) {
        selection.to_owned()
    } else {
        modele_initial(modeles).unwrap_or_default()
    }
}

/// A model is only installed when it exists, is not installed yet and no
/// download is in flight.
pub(super) fn peut_installer_modele(
    modele: Option<&ModeleVoix>,
    installation_en_vol: bool,
) -> bool {
    !installation_en_vol && modele.is_some_and(|modele| !modele.installed)
}

/// The engine is only installed when it is missing and no operation is in
/// flight.
pub(super) fn peut_installer_moteur(moteur: Option<&str>, installation_en_vol: bool) -> bool {
    !installation_en_vol && moteur.is_none()
}

/// Percentage to paint on the target concerned; `None` for another target or
/// when the operation has not started yet.
pub(super) fn progression_installation(
    installation: Option<&Installation>,
    cible: &Cible,
) -> Option<u64> {
    installation
        .filter(|installation| &installation.cible == cible)
        .and_then(|installation| installation.progression)
}

/// Installation state displayed **under the closed field**: a model that is not
/// installed can still be selected by hand, but the mention must be readable
/// without opening the menu.
pub(super) fn mention_installation(modele: Option<&ModeleVoix>) -> Option<&'static str> {
    modele
        .filter(|modele| !modele.installed)
        .map(|_| "tts.notInstalled")
}

/// The footer does not repeat a reason already readable in the body: mention
/// under the field, label/counter of the text, open transcription editor,
/// engine banner or progress line. The other blocking reasons stay.
pub(super) fn raison_pied(
    raison: Option<&'static str>,
    mention: Option<&'static str>,
    transcription_visible: bool,
    moteur_visible: bool,
    progression_visible: bool,
) -> Option<&'static str> {
    match raison? {
        "tts.notInstalled" if mention.is_some() => None,
        // "Text to say" is the label of the empty field, already painted with
        // its counter above the editor: never a second time.
        "tts.text" => None,
        "tts.referenceText" if transcription_visible => None,
        "tts.engineMissing" if moteur_visible => None,
        "tts.generating" if progression_visible => None,
        autre => Some(autre),
    }
}

/// Why "Generate" is inactive. The key is an existing label.
pub(super) fn raison_blocage(
    modele: Option<&ModeleVoix>,
    texte: &str,
    transcription: &str,
    moteur_present: bool,
    occupe: bool,
) -> Option<&'static str> {
    if occupe {
        return Some("tts.generating");
    }
    if !moteur_present {
        return Some("tts.engineMissing");
    }
    let Some(modele) = modele else {
        return Some("settings.transcribeModel");
    };
    if !modele.installed {
        return Some("tts.notInstalled");
    }
    if texte.trim().is_empty() {
        return Some("tts.text");
    }
    if modele.needs_reference_text && transcription.trim().is_empty() {
        return Some("tts.referenceText");
    }
    None
}

/// Is the transcription editor painted? The opening is **frozen**: it is never
/// deduced from the current content, otherwise the field would disappear as
/// soon as the first character is erased. A transcription missing at the
/// opening is exposed at once, before the text to say; a transcription already
/// saved stays folded behind the secondary access.
pub(super) fn transcription_visible(
    needs_reference_text: bool,
    ouverte: bool,
    initiale_presente: bool,
) -> bool {
    needs_reference_text && (ouverte || !initiale_presente)
}

/// Discreet secondary access "Edit the transcription": only for a model that
/// requires it, when a filled excerpt is folded. A missing excerpt has nothing
/// to fold: its field is already painted.
pub(super) fn controle_transcription_visible(
    needs_reference_text: bool,
    ouverte: bool,
    initiale_presente: bool,
) -> bool {
    needs_reference_text && initiale_presente && !ouverte
}

/// Does the answer still belong to the surface that asked for it?
pub(super) fn correspond(attendu: &Contexte, actuel: &Contexte, droit: bool) -> bool {
    droit && attendu == actuel
}

/// Freezes the label and the model when the WAV arrives: the result never reads
/// the current state again.
pub(super) fn resultat_depuis(generation: &Generation, chemin: PathBuf) -> Resultat {
    Resultat {
        chemin,
        libelle: generation.libelle.clone(),
        modele: generation.modele.clone(),
    }
}

/// Exact fields of `tts-generate`. `reference` carries the transcription of the
/// excerpt **only** for the models that require it, otherwise an empty string.
pub(super) fn champs_generation(
    generation: &Generation,
    needs_reference_text: bool,
) -> Vec<(&'static str, Option<String>)> {
    let reference = if needs_reference_text {
        generation.reference_transcript.clone()
    } else {
        String::new()
    };
    vec![
        ("name", Some(generation.libelle.clone())),
        ("model", Some(generation.modele.clone())),
        ("text", Some(generation.texte.clone())),
        ("reference", Some(reference)),
        ("language", Some("fr".to_owned())),
        ("engine", generation.engine.clone()),
        ("reference_mxc", Some(generation.reference_mxc.clone())),
    ]
}

/// Exact fields of `tts-publish`. **Without** `voix`, `ref_text` nor `avatar`
/// on purpose: the result is an ordinary sound.
pub(super) fn champs_publication(
    resultat: &Resultat,
    board: Option<&str>,
) -> Vec<(&'static str, Option<String>)> {
    vec![
        (
            "local_audio",
            Some(resultat.chemin.to_string_lossy().into_owned()),
        ),
        ("label", Some(resultat.libelle.clone())),
        ("model", Some(resultat.modele.clone())),
        ("board", board.map(str::to_owned)),
    ]
}

#[cfg(test)]
mod regles_tests {
    // Named imports, never `use super::*`: the crate imports the GPUI `test`
    // attribute, which would hide `#[test]` in this module.
    use super::{
        champs_generation, champs_publication, compter, controle_transcription_visible,
        correspond, etiquette, mention_installation, modele_apres_rafraichissement,
        modele_initial, peut_installer_modele, peut_installer_moteur,
        progression_installation, raison_blocage, raison_pied, resultat_depuis,
        transcription_visible, tronquer, Cible, Contexte, ErreurInstallation, Generation,
        Installation, ModeleVoix, MAX_LIBELLE, MAX_TEXTE,
    };
    use std::path::PathBuf;

    fn modele(id: &str, installe: bool, transcription: bool) -> ModeleVoix {
        ModeleVoix {
            id: id.to_owned(),
            family: "famille".into(),
            size_mb: 1_000,
            needs_reference_text: transcription,
            installed: installe,
        }
    }

    fn generation(texte: &str, modele: &str) -> Generation {
        Generation {
            id: 7,
            contexte: Contexte {
                board: Some("!board:sion.test".into()),
                compte: "@moi:sion.test".into(),
                voice_event: "$voix".into(),
            },
            modele: modele.into(),
            texte: texte.into(),
            libelle: etiquette(texte),
            reference_transcript: "bonjour".into(),
            reference_mxc: "mxc://sion.test/voix".into(),
            engine: Some("/opt/audio.cpp".into()),
        }
    }

    #[test]
    fn la_limite_compte_les_caracteres_pas_les_octets() {
        let texte = "é".repeat(600);
        assert_eq!(compter(&texte), 600);
        let coupe = tronquer(&texte, MAX_TEXTE);
        assert_eq!(compter(&coupe), 500);
        assert_eq!(coupe.len(), 1_000); // 2 bytes per 'é'
    }

    #[test]
    fn la_troncature_ne_coupe_pas_un_emoji() {
        let texte: String = "🧑‍🚀a".repeat(300);
        let coupe = tronquer(&texte, MAX_TEXTE);
        assert_eq!(compter(&coupe), MAX_TEXTE);
        assert!(coupe
            .chars()
            .all(|c| c == '🧑' || c == '\u{200d}' || c == '🚀' || c == 'a'));
    }

    #[test]
    fn le_libelle_est_le_texte_borne_a_soixante() {
        assert_eq!(etiquette("  bonjour  "), "bonjour");
        assert_eq!(compter(&etiquette(&"a".repeat(90))), MAX_LIBELLE);
        assert_eq!(etiquette("   "), "");
    }

    #[test]
    fn le_modele_initial_suit_l_installation_puis_l_ordre_du_catalogue() {
        // Two installed: the first one of the catalogue wins, without an
        // invented preference.
        let deux_installes = vec![
            modele("higgs_v3", true, true),
            modele("chatterbox", true, false),
        ];
        assert_eq!(modele_initial(&deux_installes), Some("higgs_v3".into()));
        let catalogue = vec![
            modele("higgs_v3", false, true),
            modele("chatterbox", true, false),
        ];
        assert_eq!(modele_initial(&catalogue), Some("chatterbox".into()));
        let aucun_installe = vec![modele("higgs_v3", false, true)];
        assert_eq!(modele_initial(&aucun_installe), Some("higgs_v3".into()));
        assert_eq!(modele_initial(&[]), None);
    }

    #[test]
    fn le_modele_initial_prend_le_premier_installe_du_catalogue() {
        // Real catalogue: neither of the first two is installed, only Qwen is.
        // The closed field must say so.
        let catalogue = vec![
            modele("chatterbox", false, false),
            modele("higgs_v3", false, true),
            modele("qwen3_tts", true, true),
        ];
        assert_eq!(modele_initial(&catalogue), Some("qwen3_tts".into()));
    }

    #[test]
    fn sans_installe_le_modele_initial_reste_la_premiere_entree() {
        let catalogue = vec![
            modele("chatterbox", false, false),
            modele("higgs_v3", false, true),
            modele("qwen3_tts", false, true),
        ];
        assert_eq!(modele_initial(&catalogue), Some("chatterbox".into()));
    }

    #[test]
    fn la_mention_d_installation_suit_l_etat_du_modele_choisi() {
        let installe = modele("qwen3_tts", true, true);
        let absent = modele("chatterbox", false, false);
        assert_eq!(mention_installation(Some(&installe)), None);
        assert_eq!(
            mention_installation(Some(&absent)),
            Some("tts.notInstalled")
        );
        assert_eq!(mention_installation(None), None);
    }

    #[test]
    fn le_pied_ne_repete_pas_les_libelles_deja_peints() {
        let mention = Some("tts.notInstalled");
        assert_eq!(raison_pied(mention, mention, false, false, false), None);
        // The "Text to say (0/500)" label/counter is already painted: the
        // footer never repeats it, even without an installation mention.
        assert_eq!(raison_pied(Some("tts.text"), None, false, false, false), None);
        // Open transcription editor: the label of the field is enough.
        assert_eq!(
            raison_pied(Some("tts.referenceText"), None, true, false, false),
            None
        );
        assert_eq!(
            raison_pied(Some("tts.referenceText"), None, false, false, false),
            Some("tts.referenceText")
        );
        // Engine banner and progress line already painted.
        assert_eq!(
            raison_pied(Some("tts.engineMissing"), None, false, true, false),
            None
        );
        assert_eq!(
            raison_pied(Some("tts.generating"), None, false, false, true),
            None
        );
        assert_eq!(
            raison_pied(Some("tts.generating"), None, false, false, false),
            Some("tts.generating")
        );
        assert_eq!(raison_pied(mention, None, false, false, false), mention);
        assert_eq!(raison_pied(None, mention, false, false, false), None);
    }

    #[test]
    fn les_raisons_de_blocage_sont_ordonnees() {
        let chat = modele("chatterbox", true, false);
        let higgs = modele("higgs_v3", true, true);
        assert_eq!(
            raison_blocage(Some(&chat), "salut", "", false, false),
            Some("tts.engineMissing")
        );
        assert_eq!(
            raison_blocage(
                Some(&modele("qwen3_tts", false, true)),
                "salut",
                "x",
                true,
                false
            ),
            Some("tts.notInstalled")
        );
        assert_eq!(
            raison_blocage(Some(&chat), "   ", "", true, false),
            Some("tts.text")
        );
        assert_eq!(
            raison_blocage(Some(&higgs), "salut", " ", true, false),
            Some("tts.referenceText")
        );
        assert_eq!(
            raison_blocage(Some(&higgs), "salut", "bonjour", true, false),
            None
        );
        assert_eq!(raison_blocage(Some(&chat), "salut", "", true, false), None);
        assert_eq!(
            raison_blocage(Some(&chat), "salut", "", true, true),
            Some("tts.generating")
        );
    }

    #[test]
    fn une_transcription_renseignee_reste_repliee_mais_corrigeable() {
        // Voice already filled: neither an open field nor a warning, only the
        // discreet secondary access.
        assert!(!transcription_visible(true, false, true));
        assert!(controle_transcription_visible(true, false, true));
        // Explicit choice of a correction: the field stays painted, even when
        // empty.
        assert!(transcription_visible(true, true, true));
        assert!(!controle_transcription_visible(true, true, true));
    }

    #[test]
    fn une_transcription_absente_est_exposee_et_le_reste_pendant_la_saisie() {
        // The opening is frozen on the initial absence: erasing the field must
        // not make it disappear.
        assert!(transcription_visible(true, false, false));
        assert!(transcription_visible(true, true, false));
        assert!(!controle_transcription_visible(true, false, false));
    }

    #[test]
    fn un_modele_sans_exigence_n_affiche_ni_champ_ni_controle() {
        for ouverte in [false, true] {
            for initiale_presente in [false, true] {
                assert!(!transcription_visible(false, ouverte, initiale_presente));
                assert!(!controle_transcription_visible(
                    false,
                    ouverte,
                    initiale_presente
                ));
            }
        }
    }

    #[test]
    fn une_reponse_ne_s_applique_pas_a_une_autre_surface() {
        let attendu = Contexte {
            board: Some("!a:sion.test".into()),
            compte: "@moi:sion.test".into(),
            voice_event: "$v".into(),
        };
        assert!(correspond(&attendu, &attendu.clone(), true));
        let mut autre_board = attendu.clone();
        autre_board.board = Some("!b:sion.test".into());
        assert!(!correspond(&attendu, &autre_board, true));
        let mut autre_compte = attendu.clone();
        autre_compte.compte = "@autre:sion.test".into();
        assert!(!correspond(&attendu, &autre_compte, true));
        let mut autre_voix = attendu.clone();
        autre_voix.voice_event = "$w".into();
        assert!(!correspond(&attendu, &autre_voix, true));
        assert!(!correspond(&attendu, &attendu, false));
    }

    #[test]
    fn l_etiquette_d_un_resultat_ne_suit_pas_l_etat_courant() {
        let soumise = generation("premier texte", "chatterbox");
        let resultat = resultat_depuis(&soumise, PathBuf::from("/tmp/a.wav"));
        // The user then changes text and model in the editor.
        let mut courant = soumise;
        courant.texte = "deuxième texte".into();
        courant.libelle = etiquette(&courant.texte);
        courant.modele = "higgs_v3".into();
        assert_eq!(resultat.libelle, "premier texte");
        assert_eq!(resultat.modele, "chatterbox");
        assert_ne!(resultat.libelle, courant.libelle);
    }

    #[test]
    fn la_generation_est_figee_et_porte_la_bonne_reference() {
        let soumise = generation("salut", "chatterbox");
        let champs = champs_generation(&soumise, false);
        let lire = |cle: &str| {
            champs
                .iter()
                .find(|(nom, _)| *nom == cle)
                .and_then(|(_, valeur)| valeur.clone())
        };
        assert_eq!(lire("name"), Some("salut".into()));
        assert_eq!(lire("modele"), None);
        assert_eq!(lire("model"), Some("chatterbox".into()));
        assert_eq!(lire("reference"), Some(String::new()));
        assert_eq!(lire("language"), Some("fr".into()));
        assert_eq!(lire("engine"), Some("/opt/audio.cpp".into()));
        assert_eq!(lire("reference_mxc"), Some("mxc://sion.test/voix".into()));
        assert!(champs.iter().all(|(nom, _)| *nom != "ref_text"));

        let champs = champs_generation(&soumise, true);
        assert_eq!(
            champs
                .iter()
                .find(|(nom, _)| *nom == "reference")
                .and_then(|(_, valeur)| valeur.clone()),
            Some("bonjour".into())
        );
    }

    #[test]
    fn la_publication_ne_porte_aucune_transcription_ni_portrait() {
        let resultat = resultat_depuis(
            &generation("salut", "chatterbox"),
            PathBuf::from("/tmp/a.wav"),
        );
        let champs = champs_publication(&resultat, Some("!board:sion.test"));
        let cles: Vec<&str> = champs.iter().map(|(nom, _)| *nom).collect();
        assert_eq!(cles, ["local_audio", "label", "model", "board"]);
        for interdit in ["voix", "ref_text", "reference", "avatar"] {
            assert!(
                !cles.contains(&interdit),
                "la publication ne doit pas porter {interdit}"
            );
        }
        assert_eq!(
            champs
                .iter()
                .find(|(nom, _)| *nom == "label")
                .and_then(|(_, valeur)| valeur.clone()),
            Some("salut".into())
        );
        assert_eq!(
            champs
                .iter()
                .find(|(nom, _)| *nom == "board")
                .and_then(|(_, valeur)| valeur.clone()),
            Some("!board:sion.test".into())
        );
    }

    #[test]
    fn la_selection_manuelle_survit_au_rafraichissement_du_catalogue() {
        let apres = vec![
            modele("chatterbox", true, false),
            modele("higgs_v3", true, true),
        ];
        assert_eq!(
            modele_apres_rafraichissement("higgs_v3", &apres),
            "higgs_v3"
        );
        assert_eq!(modele_apres_rafraichissement("absent", &apres), "chatterbox");
        assert_eq!(modele_apres_rafraichissement("", &apres), "chatterbox");
        let higgs_non_installe = vec![
            modele("chatterbox", true, false),
            modele("higgs_v3", false, true),
        ];
        assert_eq!(
            modele_apres_rafraichissement("higgs_v3", &higgs_non_installe),
            "higgs_v3"
        );
        let aucun_installe = vec![modele("higgs_v3", false, true)];
        assert_eq!(
            modele_apres_rafraichissement("", &aucun_installe),
            "higgs_v3"
        );
    }

    #[test]
    fn l_installation_refuse_un_modele_installe_ou_deja_en_vol() {
        let installe = modele("chatterbox", true, false);
        let absent = modele("higgs_v3", false, true);
        assert!(!peut_installer_modele(Some(&installe), false));
        assert!(!peut_installer_modele(Some(&absent), true));
        assert!(peut_installer_modele(Some(&absent), false));
        assert!(!peut_installer_modele(None, false));
    }

    #[test]
    fn le_moteur_ne_s_installe_que_s_il_manque_et_sans_operation() {
        assert!(peut_installer_moteur(None, false));
        assert!(!peut_installer_moteur(Some("/opt/audio.cpp"), false));
        assert!(!peut_installer_moteur(None, true));
    }

    #[test]
    fn la_progression_ne_s_applique_qu_a_la_cible_et_au_bon_id() {
        let contexte = Contexte {
            board: Some("!board:sion.test".into()),
            compte: "@moi:sion.test".into(),
            voice_event: "$voix".into(),
        };
        let installation = Installation {
            id: 7,
            cible: Cible::Modele("higgs_v3".into()),
            progression: Some(42),
            contexte: contexte,
        };
        assert_eq!(
            progression_installation(Some(&installation), &Cible::Modele("higgs_v3".into())),
            Some(42)
        );
        assert_eq!(
            progression_installation(Some(&installation), &Cible::Modele("chatterbox".into())),
            None
        );
        assert_eq!(
            progression_installation(Some(&installation), &Cible::Moteur),
            None
        );
        assert!(installation.terminal_pour(7));
        assert!(!installation.terminal_pour(8));
    }

    #[test]
    fn une_erreur_d_installation_ne_s_applique_pas_a_une_autre_surface() {
        let contexte = Contexte {
            board: Some("!board:sion.test".into()),
            compte: "@moi:sion.test".into(),
            voice_event: "$voix".into(),
        };
        let erreur = ErreurInstallation {
            cible: Cible::Moteur,
            contexte: contexte.clone(),
            message: "échec".into(),
        };
        assert!(erreur.visible_sur(&Cible::Moteur, &contexte, true));
        assert!(!erreur.visible_sur(&Cible::Modele("higgs_v3".into()), &contexte, true));
        let mut autre_compte = contexte.clone();
        autre_compte.compte = "@autre:sion.test".into();
        assert!(!erreur.visible_sur(&Cible::Moteur, &autre_compte, true));
        let mut autre_board = contexte.clone();
        autre_board.board = Some("!autre:sion.test".into());
        assert!(!erreur.visible_sur(&Cible::Moteur, &autre_board, true));
        let mut autre_voix = contexte.clone();
        autre_voix.voice_event = "$autre".into();
        assert!(!erreur.visible_sur(&Cible::Moteur, &autre_voix, true));
        assert!(!erreur.visible_sur(&Cible::Moteur, &contexte, false));
    }
}
/// Listening time displayed from a PCM position (milliseconds).
fn duree_lisible(ms: u64) -> String {
    let secondes = ms / 1000;
    format!("{}:{:02}", secondes / 60, secondes % 60)
}

// ===== end of the pure rules =====

/// Where the catalogue of the models is (`Query::Models`).
#[derive(Clone, Debug)]
pub(super) enum Modeles {
    Inconnu,
    Chargement,
    Pret {
        modeles: Vec<ModeleVoix>,
        /// Path of the audio.cpp engine when it can be used (`tts_engine`).
        moteur: Option<String>,
    },
    Erreur(String),
}

/// Voice of the gallery opened in the form. Its private transcription
/// (`ref_text`) is only loaded in the edit field; it is never copied into the
/// result nor into the publication.
#[derive(Clone, Debug)]
pub(super) struct Ouverte {
    pub contexte: Contexte,
    pub label: String,
    pub emoji: String,
    pub avatar_url: Option<String>,
    pub reference_mxc: String,
}

/// Publication in flight: its id is enough to tell the answer.
#[derive(Clone, Debug)]
struct Publication {
    id: u64,
    compte: String,
    board: Option<String>,
}

/// Playback of the reference excerpt of the open voice. The file comes from the
/// private cache of the profile (same `Action::OpenMedia` path as the other
/// media) and the player is the real local `Player`. No state is deduced from a
/// click: the phase and the position come from the player itself.
#[derive(Default)]
struct ReferenceAudio {
    /// `OpenMedia` request or opening of the `Player` in flight.
    request: Option<u64>,
    /// Last request accepted by a player: kept to consume a late `OpenFile`
    /// after the closing.
    derniere_requete: Option<u64>,
    player: Option<Arc<crate::media::Player>>,
    /// Local error of the excerpt (never a global toast).
    erreur: Option<String>,
    /// Requests whose surface was closed: consumed without a late sound.
    retires: std::collections::VecDeque<u64>,
    /// Players already stopped: their late `PlayerFailed` must not become a
    /// global error.
    players_retires: std::collections::VecDeque<u64>,
}

impl ReferenceAudio {
    fn retirer(&mut self, request: u64) {
        if !self.retires.contains(&request) {
            self.retires.push_back(request);
            while self.retires.len() > 8 {
                self.retires.pop_front();
            }
        }
    }

    fn retirer_lecteur(&mut self, id: u64) {
        if !self.players_retires.contains(&id) {
            self.players_retires.push_back(id);
            while self.players_retires.len() > 8 {
                self.players_retires.pop_front();
            }
        }
    }

    fn etat(&self) -> &'static str {
        if self.erreur.is_some() {
            "erreur"
        } else if self.request.is_some() {
            "chargement"
        } else if let Some(player) = &self.player {
            if player.ended() {
                "termine"
            } else if player.paused() {
                "pause"
            } else {
                "lecture"
            }
        } else {
            "repos"
        }
    }
}

/// End of a surface: the generation to cancel and the media request of the
/// excerpt to cancel, separately. The local player is already stopped.
pub(super) struct Fermeture {
    pub generation: Option<u64>,
    pub reference: Option<u64>,
}

/// Commands of the screen, carried by a single `UiAction` variant so that the
/// wiring in `ui/mod.rs` stays one line long.
#[derive(Clone)]
pub(super) enum Commande {
    Ouvrir(String),
    Retour,
    ChoisirModele(String),
    InstallerModele(String),
    InstallerMoteur,
    ModifierTranscription,
    ReferencePlay,
    ReferenceSeek(u64),
    Generer,
    Publier,
}

/// Complete state of the Voice pane. The inputs are GPUI entities: the text is
/// read when generating, never copied into a parallel state.
pub(super) struct VoicePanel {
    pub(super) ouverte: Option<Ouverte>,
    pub(super) modele: String,
    pub(super) modeles: Modeles,
    pub(super) requete_modeles: Option<u64>,
    pub(super) installation: Option<Installation>,
    pub(super) erreur_installation: Option<ErreurInstallation>,
    pub(super) generation: Option<Generation>,
    publication: Option<Publication>,
    pub(super) progression: Option<u64>,
    pub(super) erreur: Option<String>,
    pub(super) resultat: Option<Resultat>,
    /// Listening to the reference, independent of the model and of the
    /// generation.
    reference: ReferenceAudio,
    /// IDs of operations whose surface was closed: their final or progress
    /// answer is consumed by this pane, never by the global logic (toast,
    /// connection flags). Bounded set.
    retires: std::collections::VecDeque<u64>,
    texte: Entity<TextareaState>,
    transcription: Entity<InputState>,
    /// Explicit choice to correct the transcription for this generation.
    transcription_ouverte: bool,
    /// The voice already carried a transcription at the opening: the editor
    /// stays folded behind its secondary access, and the value is reused as it
    /// is by `tts-generate`.
    transcription_initiale: bool,
    _abonnements: Vec<gpui::Subscription>,
}

impl VoicePanel {
    pub(super) fn new(window: &mut Window, cx: &mut Context<SionApp>) -> Self {
        let texte = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(3, 6)
                .placeholder(t("tts.text"))
        });
        let transcription =
            cx.new(|cx| InputState::new(window, cx).placeholder(t("tts.referenceText")));
        let mut abonnements = Vec::new();
        abonnements.push(
            cx.subscribe_in(&texte, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.voice_panel_normaliser(window, cx);
                    this.forget_preview_bounds("voice-text-count-");
                    #[cfg(debug_assertions)]
                    if this.voice_panel_demo() {
                        let valeur = this.voice_panel.texte.read(cx).value().to_string();
                        this.voice_panel_demo_trace(|trace| {
                            trace["text_value"] = json!(valeur);
                        });
                    }
                    cx.notify();
                }
            }),
        );
        abonnements.push(
            cx.subscribe_in(&transcription, window, |this, _, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.forget_preview_bounds("voice-transcription-value-");
                    #[cfg(debug_assertions)]
                    if this.voice_panel_demo() {
                        let valeur = this.voice_panel.transcription.read(cx).value().to_string();
                        this.voice_panel_demo_trace(|trace| {
                            trace["transcription_value"] = json!(valeur);
                        });
                    }
                    cx.notify();
                }
            }),
        );
        Self {
            ouverte: None,
            modele: String::new(),
            modeles: Modeles::Inconnu,
            requete_modeles: None,
            installation: None,
            erreur_installation: None,
            generation: None,
            publication: None,
            progression: None,
            erreur: None,
            resultat: None,
            reference: ReferenceAudio::default(),
            retires: Default::default(),
            texte,
            transcription,
            transcription_ouverte: false,
            transcription_initiale: false,
            _abonnements: abonnements,
        }
    }

    /// Closes the screen and returns the ids to cancel, if any. The player of
    /// the excerpt is stopped here: no sound must survive Back.
    pub(super) fn fermer(&mut self) -> Fermeture {
        let generation = self.generation.take().map(|generation| generation.id);
        if let Some(id) = generation {
            self.retirer(id);
        }
        // A publication is never cancelled (it already left): only its return
        // to the pane is ignored, through the same bounded set.
        if let Some(publication) = self.publication.take() {
            self.retirer(publication.id);
        }
        let reference = self.arreter_reference();
        self.progression = None;
        self.erreur = None;
        self.resultat = None;
        self.ouverte = None;
        // The opening/folding belong to the open voice: another voice starts
        // from its own state, never from the previous correction.
        self.transcription_ouverte = false;
        self.transcription_initiale = false;
        Fermeture {
            generation,
            reference,
        }
    }

    /// Stops the only player of the excerpt and returns the `OpenMedia` request
    /// in flight to cancel. The id of the player is kept to consume a late
    /// `PlayerFailed` without a global error.
    pub(super) fn arreter_reference(&mut self) -> Option<u64> {
        let pending = self.reference.request.take();
        if let Some(request) = pending {
            self.reference.retirer(request);
        }
        if let Some(request) = self.reference.derniere_requete.take() {
            self.reference.retirer(request);
        }
        if let Some(player) = self.reference.player.take() {
            self.reference.retirer_lecteur(player.id);
            player.stop();
        }
        self.reference.erreur = None;
        pending
    }

    #[cfg(debug_assertions)]
    pub(super) fn est_reference_retire(&self, request: u64) -> bool {
        self.reference.retires.contains(&request)
    }

    #[cfg(debug_assertions)]
    pub(super) fn est_reference_lecteur_retire(&self, id: u64) -> bool {
        self.reference.players_retires.contains(&id)
    }

    fn retirer(&mut self, id: u64) {
        if !self.retires.contains(&id) {
            self.retires.push_back(id);
            while self.retires.len() > 32 {
                self.retires.pop_front();
            }
        }
    }

    pub(super) fn est_retire(&self, id: u64) -> bool {
        self.retires.contains(&id)
    }

    /// Consumes the answer of a closed operation: only once, by id.
    fn consommer(&mut self, id: u64) -> bool {
        if let Some(position) = self.retires.iter().position(|retire| *retire == id) {
            self.retires.remove(position);
            return true;
        }
        false
    }
}

impl SionApp {
    /// DEMO harness: never active in production. It requires the preview AND an
    /// explicit request through an environment variable, on the only
    /// `parity-board-voices*` scenario that mounts the channel.
    #[cfg(debug_assertions)]
    pub(super) fn voice_panel_demo(&self) -> bool {
        self.preview_mode
            && std::env::var("SION_PREVIEW_VOICE_PANEL").as_deref() == Ok("1")
    }

    /// Updates the trace of the harness through an atomic replacement. No
    /// effect outside the DEMO mode; the file lives in the profile of the
    /// scenario.
    #[cfg(debug_assertions)]
    pub(super) fn voice_panel_demo_trace(&self, maj: impl FnOnce(&mut Value)) {
        let chemin = self
            .backend
            .directory
            .join("preview-voice-panel-trace.json");
        let mut trace = std::fs::read(&chemin)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .filter(Value::is_object)
            .unwrap_or_else(|| {
                json!({"native": [], "opened": 0, "closed": 0, "cancel": [], "late": 0, "failed": 0, "progress": 0, "player": 0})
            });
        maj(&mut trace);
        let temporaire = chemin.with_extension("json.tmp");
        if std::fs::write(&temporaire, trace.to_string()).is_ok() {
            let _ = std::fs::rename(&temporaire, &chemin);
        }
    }

    #[cfg(debug_assertions)]
    pub(super) fn voice_panel_demo_compteur(&self, cle: &str) {
        self.voice_panel_demo_trace(|trace| {
            let valeur = trace[cle].as_u64().unwrap_or(0) + 1;
            trace[cle] = json!(valeur);
        });
    }

    /// Cancels a generation: in DEMO mode the engine is never called, only the
    /// intention is recorded.
    pub(super) fn voice_panel_annuler(&mut self, id: u64) {
        self.voice_panel.retirer(id);
        #[cfg(debug_assertions)]
        if self.voice_panel_demo() {
            self.voice_panel_demo_trace(|trace| {
                if let Some(liste) = trace["cancel"].as_array_mut() {
                    liste.push(json!(id));
                }
            });
            return;
        }
        self.backend.dispatch(Action::CancelOperation(id));
    }

    /// Applies a closing: generation cancelled and media request of the excerpt
    /// cancelled. The local player was already stopped by `fermer`.
    pub(super) fn voice_panel_fermeture(&mut self, fermeture: Fermeture) {
        #[cfg(debug_assertions)]
        if self.voice_panel_demo() {
            self.voice_panel_demo_trace(|trace| {
                trace["reference_state"] = json!("repos");
                let arrets = trace["reference_stop"].as_u64().unwrap_or(0) + 1;
                trace["reference_stop"] = json!(arrets);
            });
        }
        if let Some(id) = fermeture.generation {
            self.voice_panel_annuler(id);
        }
        if let Some(request) = fermeture.reference {
            self.backend.dispatch(Action::CancelMedia(request));
        }
    }

    /// Purges the installation/error probes when their control disappears: an
    /// absolute probe would otherwise stay in the trace with an old rectangle.
    pub(super) fn voice_panel_purger_sondes(&self) {
        self.voice_panel_purger_sondes_installation();
        for prefix in [
            "voice-form",
            "voice-back",
            "voice-model",
            "voice-panel-modele-",
            "voice-panel-voix-",
            "voice-text",
            "voice-text-count-",
            "voice-transcription",
            "voice-transcription-value-",
            "voice-transcription-toggle",
            "voice-reference",
            "voice-reference-play",
            "voice-reference-progress",
            "voice-reference-time",
            "voice-reference-error",
            "voice-reference-retry",
            "voice-generate",
            "voice-progress",
            "voice-result",
            "voice-listen",
            "voice-publish",
            "voice-error",
        ] {
            self.forget_preview_bounds(prefix);
        }
    }

    /// Probes that depend on the chosen model: visibility of the transcription
    /// field, installation mention, targets. They persist between two paints,
    /// so each change must remove them by itself.
    fn voice_panel_purger_sondes_installation(&self) {
        self.forget_preview_bounds("voice-install");
        self.forget_preview_bounds("voice-install-engine");
        self.forget_preview_bounds("voice-engine-error");
        self.forget_preview_bounds("voice-install-error");
        self.forget_preview_bounds("voice-panel-modele-");
        self.forget_preview_bounds("voice-model-notice");
        self.forget_preview_bounds("voice-transcription");
        self.forget_preview_bounds("voice-transcription-toggle");
    }

    /// Catalogue of the models: real request, or DEMO trace (the harness
    /// provides the answer by itself, without a network nor audio.cpp).
    fn voice_panel_query_models(&mut self, id: u64) {
        #[cfg(debug_assertions)]
        if self.voice_panel_demo() {
            self.voice_panel_demo_trace(|trace| {
                trace["model_request"] = json!(id);
            });
            return;
        }
        self.backend.dispatch(Action::Query {
            id,
            kind: Query::Models,
            room: String::new(),
            term: String::new(),
        });
    }

    /// `Action::Native` of the Voice pane. In DEMO mode, the command is traced
    /// but never sent: no synthesis, no upload, no Matrix.
    fn voice_panel_native(&mut self, id: u64, command: &str, fields: Value) {
        #[cfg(debug_assertions)]
        if self.voice_panel_demo() {
            let commande = command.to_owned();
            self.voice_panel_demo_trace(|trace| {
                if let Some(native) = trace["native"].as_array_mut() {
                    native.push(json!({"command": commande, "fields": fields.clone()}));
                }
                if commande == "tts-generate" {
                    let ouvertes = trace["opened"].as_u64().unwrap_or(0) + 1;
                    trace["opened"] = json!(ouvertes);
                    trace["request"] = json!(id);
                    trace["last_request"] = json!(id);
                }
                if matches!(commande.as_str(), "tts-model" | "tts-engine") {
                    trace["install_request"] = json!(id);
                    trace["install_command"] = json!(commande);
                }
            });
            return;
        }
        self.backend.dispatch(Action::Native {
            id,
            command: command.to_owned(),
            fields,
        });
    }

    fn voice_panel_contexte(&self) -> Contexte {
        Contexte {
            board: self.board.clone(),
            compte: self.user_id().to_owned(),
            voice_event: self
                .voice_panel
                .ouverte
                .as_ref()
                .map(|ouverte| ouverte.contexte.voice_event.clone())
                .unwrap_or_default(),
        }
    }

    /// Applies the limit of 500 characters to the **text**. The transcription
    /// has no limit: do not invent one here.
    fn voice_panel_normaliser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let entree = self.voice_panel.texte.clone();
        let valeur = entree.read(cx).value().to_string();
        if compter(&valeur) > MAX_TEXTE {
            let coupe = tronquer(&valeur, MAX_TEXTE);
            entree.update(cx, |input, cx| input.set_value(coupe, window, cx));
        }
    }

    pub(super) fn voice_panel_commande(
        &mut self,
        commande: Commande,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match commande {
            Commande::Ouvrir(event) => self.voice_panel_ouvrir(&event, window, cx),
            Commande::Retour => {
                #[cfg(debug_assertions)]
                if self.voice_panel_demo() {
                    self.voice_panel_demo_compteur("closed");
                }
                let fermeture = self.voice_panel.fermer();
                self.voice_panel_fermeture(fermeture);
                self.voice_panel_purger_sondes();
                cx.notify();
            }
            Commande::ChoisirModele(modele) => {
                self.voice_panel.modele = modele;
                self.voice_panel_purger_sondes_installation();
                cx.notify();
            }
            Commande::InstallerModele(modele) => {
                self.voice_panel_installer_modele(&modele, cx)
            }
            Commande::InstallerMoteur => self.voice_panel_installer_moteur(cx),
            Commande::ModifierTranscription => {
                self.voice_panel.transcription_ouverte = true;
                self.forget_preview_bounds("voice-transcription-toggle");
                cx.notify();
            }
            Commande::ReferencePlay => self.voice_panel_reference_play(cx),
            Commande::ReferenceSeek(position) => self.voice_panel_reference_seek(position, cx),
            Commande::Generer => self.voice_panel_generer(window, cx),
            Commande::Publier => self.voice_panel_publier(cx),
        }
    }

    fn voice_panel_ouvrir(&mut self, event: &str, window: &mut Window, cx: &mut Context<Self>) {
        // Contract of the surface: the Voice tab only exists for a known board
        // with the write permission.
        if !self.board_voice_tab || !self.board_can_upload || self.board.is_none() {
            return;
        }
        // A publication in flight is not replaced: its answer would have no
        // owner left and would fall into the overlay logic.
        if self.voice_panel.publication.is_some() {
            return;
        }
        let Some(voix) = self
            .sounds
            .iter()
            .find(|son| son.event_id == event && son.kind == "voice")
            .cloned()
        else {
            return;
        };
        // A replaced generation is cancelled, never silently given up.
        if let Some(id) = self
            .voice_panel
            .generation
            .take()
            .map(|generation| generation.id)
        {
            self.voice_panel_annuler(id);
        }
        let contexte = Contexte {
            board: self.board.clone(),
            compte: self.user_id().to_owned(),
            voice_event: voix.event_id.clone(),
        };
        let modele = match &self.voice_panel.modeles {
            Modeles::Pret { modeles, .. } => modele_initial(modeles).unwrap_or_default(),
            _ => String::new(),
        };
        // Changing the voice stops the only previous reference player; a media
        // request still in flight is cancelled before the new one opens.
        if let Some(request) = self.voice_panel.arreter_reference() {
            self.backend.dispatch(Action::CancelMedia(request));
        }
        self.voice_panel.ouverte = Some(Ouverte {
            contexte,
            label: voix.label.clone(),
            emoji: voix.emoji.clone().unwrap_or_else(|| "🗣️".to_owned()),
            avatar_url: voix.avatar_url.clone(),
            reference_mxc: voix.mxc_url.clone(),
        });
        self.voice_panel.modele = modele;
        self.voice_panel.erreur = None;
        self.voice_panel_purger_sondes();
        self.voice_panel.resultat = None;
        self.voice_panel.progression = None;
        // The text is kept when another voice opens. The transcription of the
        // voice is loaded in the input for the payload, but its editor is only
        // painted when it was missing at the opening or when the user
        // explicitly asks to correct it.
        let transcription = voix.ref_text.unwrap_or_default();
        let initiale_presente = !transcription.trim().is_empty();
        self.voice_panel
            .transcription
            .update(cx, |input, cx| input.set_value(transcription, window, cx));
        self.voice_panel.transcription_initiale = initiale_presente;
        self.voice_panel.transcription_ouverte = false;
        // DEMO trace: proves the value really loaded for this voice, even when
        // its editor stays folded.
        #[cfg(debug_assertions)]
        if self.voice_panel_demo() {
            let transcription_valeur = self
                .voice_panel
                .transcription
                .read(cx)
                .value()
                .to_string();
            let texte_valeur = self.voice_panel.texte.read(cx).value().to_string();
            self.voice_panel_demo_trace(|trace| {
                trace["transcription_value"] = json!(transcription_valeur);
                trace["text_value"] = json!(texte_valeur);
            });
        }
        if matches!(
            &self.voice_panel.modeles,
            Modeles::Inconnu | Modeles::Erreur(_)
        ) {
            let id = self.next_request();
            self.voice_panel.modeles = Modeles::Chargement;
            self.voice_panel.requete_modeles = Some(id);
            self.voice_panel_query_models(id);
        }
        cx.notify();
    }

    /// Complete context of the installation surface: open pane, board, account,
    /// voice and write permission still identical.
    fn voice_panel_installation_contexte(&self) -> Option<Contexte> {
        if !self.board_voice_tab || !self.board_can_upload {
            return None;
        }
        let ouverte = self.voice_panel.ouverte.as_ref()?;
        let actuel = self.voice_panel_contexte();
        if !correspond(&ouverte.contexte, &actuel, true) {
            return None;
        }
        Some(actuel)
    }

    /// Starts the download of the selected model. A model already installed,
    /// another selected model or an installation in flight is refused; nothing
    /// leaves without a click.
    fn voice_panel_installer_modele(&mut self, modele_id: &str, cx: &mut Context<Self>) {
        if self.voice_panel.installation.is_some() || self.voice_panel.modele != modele_id {
            return;
        }
        let Some(contexte) = self.voice_panel_installation_contexte() else {
            return;
        };
        let Some(modele) = (match &self.voice_panel.modeles {
            Modeles::Pret { modeles, .. } => modeles
                .iter()
                .find(|modele| modele.id == modele_id && !modele.installed)
                .cloned(),
            _ => None,
        }) else {
            return;
        };
        if !peut_installer_modele(Some(&modele), false) {
            return;
        }
        let id = self.next_request();
        let cible = Cible::Modele(modele.id.clone());
        if self
            .voice_panel
            .erreur_installation
            .as_ref()
            .is_some_and(|erreur| erreur.cible == cible)
        {
            self.voice_panel.erreur_installation = None;
        }
        self.forget_preview_bounds("voice-install-error");
        self.voice_panel.installation = Some(Installation {
            id,
            cible,
            progression: Some(0),
            contexte,
        });
        self.voice_panel_native(id, "tts-model", json!({ "model": modele.id }));
        cx.notify();
    }

    /// Installs the audio.cpp engine when it is missing. A single operation at
    /// a time.
    fn voice_panel_installer_moteur(&mut self, cx: &mut Context<Self>) {
        if self.voice_panel.installation.is_some() {
            return;
        }
        let Some(contexte) = self.voice_panel_installation_contexte() else {
            return;
        };
        let Some(moteur) = (match &self.voice_panel.modeles {
            Modeles::Pret { moteur, .. } => Some(moteur.clone()),
            _ => None,
        }) else {
            return;
        };
        if !peut_installer_moteur(moteur.as_deref(), false) {
            return;
        }
        let id = self.next_request();
        if self
            .voice_panel
            .erreur_installation
            .as_ref()
            .is_some_and(|erreur| erreur.cible == Cible::Moteur)
        {
            self.voice_panel.erreur_installation = None;
        }
        self.forget_preview_bounds("voice-engine-error");
        self.voice_panel.installation = Some(Installation {
            id,
            cible: Cible::Moteur,
            progression: Some(0),
            contexte,
        });
        self.voice_panel_native(id, "tts-engine", json!({}));
        cx.notify();
    }

    fn voice_panel_generer(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(ouverte) = self.voice_panel.ouverte.clone() else {
            return;
        };
        if self.voice_panel.generation.is_some() {
            return;
        }
        let catalogue = match &self.voice_panel.modeles {
            Modeles::Pret { modeles, .. } => modeles.clone(),
            _ => Vec::new(),
        };
        let Some(modele) = catalogue
            .iter()
            .find(|modele| modele.id == self.voice_panel.modele)
            .cloned()
        else {
            return;
        };
        let texte = tronquer(self.voice_panel.texte.read(cx).value().as_ref(), MAX_TEXTE);
        // The transcription is not limited; it is only trimmed.
        let transcription = self
            .voice_panel
            .transcription
            .read(cx)
            .value()
            .to_string()
            .trim()
            .to_owned();
        let moteur_present = matches!(
            &self.voice_panel.modeles,
            Modeles::Pret {
                moteur: Some(_),
                ..
            }
        );
        if raison_blocage(Some(&modele), &texte, &transcription, moteur_present, false).is_some() {
            return;
        }
        // The context and the permission are checked again right before the
        // sending: between the opening and the click, the board may have
        // changed or the rights may be gone.
        if !self.board_voice_tab || !self.board_can_upload {
            return;
        }
        let actuel = self.voice_panel_contexte();
        if !correspond(&ouverte.contexte, &actuel, true) {
            let fermeture = self.voice_panel.fermer();
            self.voice_panel_fermeture(fermeture);
            cx.notify();
            return;
        }
        let id = self.next_request();
        let generation = Generation {
            id,
            contexte: ouverte.contexte,
            modele: modele.id.clone(),
            libelle: etiquette(&texte),
            texte,
            reference_transcript: transcription,
            reference_mxc: ouverte.reference_mxc,
            engine: self.preferences.tts_engine.clone(),
        };
        self.voice_panel.erreur = None;
        self.voice_panel.resultat = None;
        self.forget_preview_bounds("voice-result");
        self.forget_preview_bounds("voice-listen");
        self.forget_preview_bounds("voice-publish");
        self.forget_preview_bounds("voice-error");
        self.voice_panel.progression = Some(0);
        self.voice_panel.publication = None;
        self.voice_panel.generation = Some(generation.clone());
        // `Action::Native` leaves directly: no overlay is opened, so
        // `overlay.request` stays intact for the other surfaces.
        let champs = valeur(champs_generation(&generation, modele.needs_reference_text));
        self.voice_panel_native(id, "tts-generate", champs);
        cx.notify();
    }

    fn voice_panel_publier(&mut self, cx: &mut Context<Self>) {
        let Some(resultat) = self.voice_panel.resultat.clone() else {
            return;
        };
        // A single operation at a time, and only on the original surface.
        if self.voice_panel.publication.is_some() || self.voice_panel.generation.is_some() {
            return;
        }
        if !self.board_voice_tab || !self.board_can_upload {
            return;
        }
        let Some(ouverte) = self.voice_panel.ouverte.clone() else {
            return;
        };
        let actuel = self.voice_panel_contexte();
        if !correspond(&ouverte.contexte, &actuel, true) {
            let fermeture = self.voice_panel.fermer();
            self.voice_panel_fermeture(fermeture);
            cx.notify();
            return;
        }
        let id = self.next_request();
        self.voice_panel.publication = Some(Publication {
            id,
            compte: self.user_id().to_owned(),
            board: self.board.clone(),
        });
        self.voice_panel.erreur = None;
        self.forget_preview_bounds("voice-error");
        // Neither `voix`, nor `ref_text`, nor a portrait. The sound can still
        // be played and seen in the Sounds tab.
        let champs = valeur(champs_publication(&resultat, self.board.as_deref()));
        self.voice_panel_native(id, "tts-publish", champs);
        cx.notify();
    }

    /// Answer of a request or of a native action. Returns `true` when it
    /// belonged to the Voice pane: the caller must then not treat it as an
    /// overlay answer.
    pub(super) fn voice_panel_complete(
        &mut self,
        id: u64,
        data: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // Answer of an operation whose pane is closed: consumed here by its
        // exact id, never by the global logic (a global `Event::Failed` would
        // show an error and erase the connection flags).
        if self.voice_panel.consommer(id) {
            return true;
        }
        if self.voice_panel.requete_modeles == Some(id) {
            self.voice_panel.requete_modeles = None;
            let Some(inventaire) = inventaire_depuis(data) else {
                self.voice_panel.modeles =
                    Modeles::Erreur(t("gpui.ui.voice_inventory_invalid").to_string());
                return true;
            };
            self.voice_panel.modele =
                modele_apres_rafraichissement(&self.voice_panel.modele, &inventaire.modeles);
            // A valid empty inventory is respected; an explicit `tts_engine:
            // null` erases the engine, it does not bring the old path back.
            self.voice_panel.modeles = Modeles::Pret {
                modeles: inventaire.modeles,
                moteur: inventaire.moteur,
            };
            self.voice_panel_purger_sondes_installation();
            cx.notify();
            return true;
        }
        if self
            .voice_panel
            .installation
            .as_ref()
            .is_some_and(|installation| installation.terminal_pour(id))
        {
            let installation = self
                .voice_panel
                .installation
                .take()
                .expect("installation vérifiée");
            let Some(inventaire) = inventaire_depuis(data) else {
                if correspond(&installation.contexte, &self.voice_panel_contexte(), self.board_can_upload)
                {
                    self.voice_panel.erreur_installation = Some(ErreurInstallation {
                        cible: installation.cible,
                        contexte: installation.contexte,
                        message: t("gpui.ui.voice_inventory_invalid").to_string(),
                    });
                }
                cx.notify();
                return true;
            };
            self.voice_panel.modele =
                modele_apres_rafraichissement(&self.voice_panel.modele, &inventaire.modeles);
            self.voice_panel.modeles = Modeles::Pret {
                modeles: inventaire.modeles,
                moteur: inventaire.moteur,
            };
            // A success only touches the error of its target; the concurrent
            // generation error stays intact.
            if self
                .voice_panel
                .erreur_installation
                .as_ref()
                .is_some_and(|erreur| erreur.cible == installation.cible)
            {
                self.voice_panel.erreur_installation = None;
            }
            self.voice_panel_purger_sondes_installation();
            cx.notify();
            return true;
        }
        if let Some(generation) = self.voice_panel.generation.clone()
            && generation.id == id {
                let actuel = self.voice_panel_contexte();
                if !correspond(&generation.contexte, &actuel, self.board_can_upload) {
                    // Board, account, voice or permission changed: the answer
                    // is late, it is thrown away and the engine is stopped.
                    self.voice_panel_annuler(id);
                    self.voice_panel.generation = None;
                    self.voice_panel.progression = None;
                    return true;
                }
                match data.get("local_audio").and_then(Value::as_str) {
                    Some(chemin) => {
                        self.voice_panel.resultat =
                            Some(resultat_depuis(&generation, PathBuf::from(chemin)));
                        self.voice_panel.erreur = None;
                    }
                    None => {
                        self.voice_panel.erreur = Some(t("soundboard.decodeFailed").to_string());
                    }
                }
                self.forget_preview_bounds("voice-error");
                self.voice_panel.generation = None;
                self.voice_panel.progression = None;
                cx.notify();
                return true;
            }
        if let Some(publication) = self.voice_panel.publication.clone()
            && publication.id == id {
                self.voice_panel.publication = None;
                if self.user_id() == publication.compte && self.board == publication.board {
                    // Text and result emptied, the editor stays open, no
                    // automatic broadcast. The refresh of the board and the
                    // notice are already sent by `tts-publish`: do not double
                    // them here.
                    self.voice_panel.resultat = None;
                    self.voice_panel.erreur = None;
                    self.forget_preview_bounds("voice-result");
                    self.forget_preview_bounds("voice-listen");
                    self.forget_preview_bounds("voice-publish");
                    self.forget_preview_bounds("voice-error");
                    self.voice_panel
                        .texte
                        .update(cx, |input, cx| input.set_value("", window, cx));
                }
                cx.notify();
                return true;
            }
        false
    }

    pub(super) fn voice_panel_failed(&mut self, id: u64, message: &str) -> bool {
        if self.voice_panel.consommer(id) {
            return true;
        }
        if self.voice_panel.requete_modeles == Some(id) {
            self.voice_panel.requete_modeles = None;
            self.voice_panel.modeles = Modeles::Erreur(message.to_owned());
            return true;
        }
        if self
            .voice_panel
            .installation
            .as_ref()
            .is_some_and(|installation| installation.terminal_pour(id))
        {
            let installation = self
                .voice_panel
                .installation
                .take()
                .expect("installation vérifiée");
            let actuel = self.voice_panel_contexte();
            self.forget_preview_bounds("voice-install-error");
            self.forget_preview_bounds("voice-engine-error");
            // The end of another surface is consumed by its id, without a
            // display. The same target keeps its localised error.
            if correspond(&installation.contexte, &actuel, self.board_can_upload) {
                self.voice_panel.erreur_installation = Some(ErreurInstallation {
                    cible: installation.cible,
                    contexte: installation.contexte,
                    message: t_args(
                        "gpui.ui.voice_install_failed",
                        &[("error", message.to_owned())],
                    )
                    ,
                });
            }
            return true;
        }
        if self
            .voice_panel
            .generation
            .as_ref()
            .is_some_and(|generation| generation.id == id)
        {
            self.voice_panel.generation = None;
            self.voice_panel.progression = None;
            self.forget_preview_bounds("voice-error");
            self.voice_panel.erreur =
                Some(t_args("gpui.pendingFailed", &[("error", message.to_owned())]));
            return true;
        }
        if self
            .voice_panel
            .publication
            .as_ref()
            .is_some_and(|publication| publication.id == id)
        {
            self.voice_panel.publication = None;
            self.forget_preview_bounds("voice-error");
            self.voice_panel.erreur =
                Some(t_args("gpui.pendingFailed", &[("error", message.to_owned())]));
            return true;
        }
        false
    }

    pub(super) fn voice_panel_progress(&mut self, id: u64, percent: u64) -> bool {
        // `Progress` is not an end: the removed id stays available for the
        // `Failed`/`Completed` that may follow the same cancelled generation.
        if self.voice_panel.est_retire(id) {
            return true;
        }
        if let Some(installation) = &mut self.voice_panel.installation
            && installation.id == id {
                installation.progression = Some(percent.min(100));
                return true;
            }
        if self
            .voice_panel
            .generation
            .as_ref()
            .is_some_and(|generation| generation.id == id)
        {
            self.voice_panel.progression = Some(percent.min(100));
            return true;
        }
        false
    }

    /// Closes the pane when the board, the account or the permission changed.
    /// Returns the id of the generation to cancel, which the caller dispatches
    /// as `Action::CancelOperation(id)`.
    pub(super) fn voice_panel_invalider(&mut self, droit: bool) -> Fermeture {
        let Some(attendu) = self.voice_panel.ouverte.as_ref().map(|ouverte| ouverte.contexte.clone())
        else {
            return Fermeture {
                generation: None,
                reference: None,
            };
        };
        let actuel = self.voice_panel_contexte();
        if !correspond(&attendu, &actuel, droit) {
            self.voice_panel_purger_sondes();
            return self.voice_panel.fermer();
        }
        Fermeture {
            generation: None,
            reference: None,
        }
    }

    /// Change of account: erases the drafts of the previous account. The
    /// catalogue of the models is not tied to the account, so it stays in place;
    /// a catalogue request in flight keeps its id, otherwise its answer would
    /// fall into the overlay logic. Returns the generation id to cancel.
    pub(super) fn voice_panel_reinitialiser(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Fermeture {
        let fermeture = self.voice_panel.fermer();
        self.voice_panel_purger_sondes();
        self.voice_panel.texte.update(cx, |input, cx| {
            input.set_value("", window, cx);
        });
        self.voice_panel.transcription.update(cx, |input, cx| {
            input.set_value("", window, cx);
        });
        cx.notify();
        fermeture
    }

    /// Shared template of the full actions of the Voice pane. "Generate" takes
    /// exactly the dimensions of "Install the model" (full width, 14/8 px, 36
    /// px high, radius 10, text 13): a local helper avoids the drift without
    /// touching the global primitives.
    fn voice_full_action(&self, bouton: Stateful<Div>) -> Stateful<Div> {
        bouton
            .w_full()
            .px(px(14.))
            .py(px(8.))
            .min_h(px(36.))
            .rounded(px(10.))
            .text_size(px(13.))
    }

    /// Opens the excerpt at the first click, pauses, resumes or replays. No
    /// start when mounted: the player only exists after this gesture.
    fn voice_panel_reference_play(&mut self, cx: &mut Context<Self>) {
        #[cfg(debug_assertions)]
        if self.voice_panel_demo() {
            self.voice_panel_demo_compteur("reference_clicks");
        }
        if let Some(player) = self.voice_panel.reference.player.clone() {
            if player.ended() {
                let path = player.path.clone();
                player.stop();
                self.voice_panel.reference.retirer_lecteur(player.id);
                self.voice_panel.reference.player = None;
                let request = self.next_request();
                self.voice_panel.reference.erreur = None;
                self.voice_panel_reference_decode(path, 0, false, request);
            } else if player.paused() {
                player.set_paused(false);
                #[cfg(debug_assertions)]
                if self.voice_panel_demo() {
                    let position = player.position_ms();
                    self.voice_panel_demo_trace(|trace| {
                        trace["reference_position"] = json!(position);
                        trace["reference_paused"] = json!(false);
                        trace["reference_state"] = json!("lecture");
                    });
                }
            } else {
                player.set_paused(true);
                #[cfg(debug_assertions)]
                if self.voice_panel_demo() {
                    let position = player.position_ms();
                    self.voice_panel_demo_trace(|trace| {
                        trace["reference_position"] = json!(position);
                        trace["reference_paused"] = json!(true);
                        trace["reference_state"] = json!("pause");
                    });
                }
            }
            cx.notify();
            return;
        }
        if self.voice_panel.reference.request.is_some() {
            return;
        }
        let reference_mxc = self
            .voice_panel
            .ouverte
            .as_ref()
            .map(|ouverte| ouverte.reference_mxc.clone());
        let Some(reference_mxc) = reference_mxc else {
            return;
        };
        if reference_mxc.trim().is_empty() {
            self.voice_panel.reference.erreur =
                Some(t("gpui.ui.voice_reference_unavailable").to_string());
            cx.notify();
            return;
        }
        let request = self.next_request();
        self.voice_panel.reference.request = Some(request);
        self.voice_panel.reference.erreur = None;
        #[cfg(debug_assertions)]
        if self.voice_panel_demo() {
            self.voice_panel_demo_trace(|trace| {
                trace["reference_request"] = json!(request);
                trace["reference_mxc"] = json!(reference_mxc.clone());
                trace["reference_state"] = json!("chargement");
            });
        }
        self.backend.dispatch(Action::OpenMedia {
            request,
            url: reference_mxc,
            name: "voice-reference.audio".into(),
        });
        cx.notify();
    }

    /// Playback slider: opens the player again at the chosen position. The
    /// start position is a PCM offset really decoded afterwards.
    fn voice_panel_reference_seek(&mut self, position: u64, cx: &mut Context<Self>) {
        let Some(player) = self.voice_panel.reference.player.clone() else {
            return;
        };
        if player.info.duration_ms == 0 {
            return;
        }
        let position = position.min(player.info.duration_ms.saturating_sub(10));
        let path = player.path.clone();
        player.stop();
        self.voice_panel.reference.retirer_lecteur(player.id);
        self.voice_panel.reference.player = None;
        let request = self.next_request();
        self.voice_panel_reference_decode(path, position, false, request);
        cx.notify();
    }

    fn voice_panel_reference_decode(
        &mut self,
        path: PathBuf,
        offset_ms: u64,
        paused: bool,
        request: u64,
    ) {
        self.voice_panel.reference.request = Some(request);
        self.voice_panel.reference.derniere_requete = Some(request);
        #[cfg(debug_assertions)]
        if self.voice_panel_demo() {
            self.voice_panel_demo_trace(|trace| {
                trace["reference_request"] = json!(request);
            });
        }
        self.forget_preview_bounds("voice-reference-error");
        self.forget_preview_bounds("voice-reference-retry");
        let gain = self.preferences.sound_volume.clamp(0., 3.);
        let events = self.backend.events.clone();
        self.backend.runtime.spawn_blocking(move || {
            let event = match crate::media::Player::open_with_state(
                path,
                offset_ms,
                gain,
                paused,
                events.clone(),
            ) {
                Ok(player) => Event::PlayerOpened { request, player },
                Err(error) => Event::MediaFailed {
                    request,
                    message: error.to_string(),
                },
            };
            let _ = events.send_blocking(event);
        });
    }

    /// Consumes the returns of the reference player before any other routing.
    /// Returns `true` when the event belongs to this surface (an outdated
    /// return included, consumed without a toast nor a late sound).
    pub(super) fn voice_panel_reference_event(
        &mut self,
        event: &Event,
        cx: &mut Context<Self>,
    ) -> bool {
        match event {
            Event::OpenFile { request, path, .. } => {
                if self.voice_panel.reference.retires.contains(request) {
                    return true;
                }
                if self.voice_panel.reference.request != Some(*request) {
                    return false;
                }
                self.voice_panel_reference_decode(path.clone(), 0, false, *request);
                true
            }
            Event::PlayerOpened { request, player } => {
                if self.voice_panel.reference.retires.contains(request) {
                    player.stop();
                    self.voice_panel.reference.retirer_lecteur(player.id);
                    return true;
                }
                if self.voice_panel.reference.request != Some(*request) {
                    return false;
                }
                self.voice_panel.reference.request = None;
                if let Some(error) = player.error() {
                    player.stop();
                    self.voice_panel.reference.retirer_lecteur(player.id);
                    self.voice_panel.reference.erreur = Some(error);
                    cx.notify();
                    return true;
                }
                if let Some(previous) = self.voice_panel.reference.player.replace(player.clone()) {
                    previous.stop();
                    self.voice_panel.reference.retirer_lecteur(previous.id);
                }
                self.voice_panel.reference.erreur = None;
                #[cfg(debug_assertions)]
                if self.voice_panel_demo() {
                    let (position, duration, id) =
                        (player.position_ms(), player.info.duration_ms, player.id);
                    self.voice_panel_demo_trace(|trace| {
                        trace["reference_player"] = json!(id);
                        trace["reference_position"] = json!(position);
                        trace["reference_duration"] = json!(duration);
                        trace["reference_state"] = json!("lecture");
                    });
                }
                cx.notify();
                true
            }
            Event::MediaFailed { request, message } => {
                if self.voice_panel.reference.retires.contains(request) {
                    return true;
                }
                if self.voice_panel.reference.request != Some(*request) {
                    return false;
                }
                self.voice_panel.reference.request = None;
                self.voice_panel.reference.erreur = Some(message.clone());
                cx.notify();
                true
            }
            Event::PlayerFailed { id, message } => {
                let actuel = self
                    .voice_panel
                    .reference
                    .player
                    .as_ref()
                    .is_some_and(|player| player.id == *id);
                let retire = self.voice_panel.reference.players_retires.contains(id);
                if !actuel && !retire {
                    return false;
                }
                if actuel {
                    if let Some(player) = self.voice_panel.reference.player.take() {
                        player.stop();
                    }
                    self.voice_panel.reference.retirer_lecteur(*id);
                    self.voice_panel.reference.erreur = Some(message.clone());
                }
                cx.notify();
                true
            }
            Event::PlayerTick(id) => {
                let Some(player) = self.voice_panel.reference.player.as_ref() else {
                    return false;
                };
                if player.id != *id {
                    return false;
                }
                #[cfg(debug_assertions)]
                if self.voice_panel_demo() {
                    let position = player.position_ms();
                    let duration = player.info.duration_ms;
                    let paused = player.paused();
                    let ended = player.ended();
                    let etat = self.voice_panel.reference.etat();
                    self.voice_panel_demo_trace(|trace| {
                        trace["reference_position"] = json!(position);
                        trace["reference_duration"] = json!(duration);
                        trace["reference_paused"] = json!(paused);
                        trace["reference_ended"] = json!(ended);
                        trace["reference_state"] = json!(etat);
                    });
                }
                cx.notify();
                true
            }
            _ => false,
        }
    }

    pub(super) fn render_voice_form(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let Some(ouverte) = self.voice_panel.ouverte.clone() else {
            return div().into_any_element();
        };
        let (catalogue, moteur) = match &self.voice_panel.modeles {
            Modeles::Pret { modeles, moteur } => (modeles.clone(), moteur.clone()),
            _ => (Vec::new(), None),
        };
        let modele = catalogue
            .iter()
            .find(|modele| modele.id == self.voice_panel.modele)
            .cloned();
        let actuel = self.voice_panel_contexte();
        let cible_modele = modele
            .as_ref()
            .map(|modele| Cible::Modele(modele.id.clone()));
        let erreur_moteur = self
            .voice_panel
            .erreur_installation
            .as_ref()
            .filter(|erreur| {
                erreur.visible_sur(&Cible::Moteur, &actuel, self.board_can_upload)
            })
            .map(|erreur| erreur.message.clone());
        let erreur_modele = self
            .voice_panel
            .erreur_installation
            .as_ref()
            .filter(|erreur| {
                cible_modele.as_ref().is_some_and(|cible| {
                    erreur.visible_sur(cible, &actuel, self.board_can_upload)
                })
            })
            .map(|erreur| erreur.message.clone());
        let texte = self.voice_panel.texte.read(cx).value().to_string();
        let transcription = self.voice_panel.transcription.read(cx).value().to_string();
        let occupe =
            self.voice_panel.generation.is_some() || self.voice_panel.publication.is_some();
        let raison = raison_blocage(
            modele.as_ref(),
            &texte,
            &transcription,
            moteur.is_some(),
            occupe,
        );
        // A model that is not installed can still be selected: its state is
        // painted under the closed field, without opening the menu.
        let mention = mention_installation(modele.as_ref());
        // Visibility frozen by the state at the opening, never by the current
        // content of the input: erasing the text does not close the editor.
        let besoin_reference = modele
            .as_ref()
            .is_some_and(|modele| modele.needs_reference_text);
        let montrer_transcription = transcription_visible(
            besoin_reference,
            self.voice_panel.transcription_ouverte,
            self.voice_panel.transcription_initiale,
        );
        let montrer_controle = controle_transcription_visible(
            besoin_reference,
            self.voice_panel.transcription_ouverte,
            self.voice_panel.transcription_initiale,
        );

        let portrait = self.avatar_tile(ouverte.avatar_url.as_deref(), &ouverte.emoji, 28., true);
        let mut body = div()
            .id("voice-form")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(px(12.))
            .p(px(16.))
            .w_full()
            .min_w_0()
            .overflow_y_scroll();
        // Surface probe: the harness `check-gpui-voice-panel-flow.py` expects
        // `voice-form` in the layout, not only the GPUI id.
        body = body.child(self.record_bounds("voice-form"));
        body = body.child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .min_w_0()
                .child(
                    self.button(
                        "voice-back",
                        format!("← {}", t("tts.tab")),
                        UiAction::VoicePanel(Commande::Retour),
                        cx,
                    )
                    .child(self.record_bounds("voice-back")),
                )
                .child(portrait)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(14.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(ouverte.label.clone()),
                )
                // Probe of the id really open: the gallery check verifies the
                // clicked card without depending on the default model nor on
                // the content of the catalogue.
                .child(self.record_bounds(&format!(
                    "voice-panel-voix-{}",
                    ouverte.contexte.voice_event
                ))),
        );

        let pret = matches!(&self.voice_panel.modeles, Modeles::Pret { .. });
        let installation_en_vol = self.voice_panel.installation.is_some();
        let pct_moteur = progression_installation(
            self.voice_panel.installation.as_ref(),
            &Cible::Moteur,
        );
        if moteur.is_none() && pret {
            let libelle_moteur = if let Some(pct) = pct_moteur {
                t_args("tts.installing", &[("pct", pct.to_string())])
            } else {
                t("tts.installEngine").to_string()
            };
            let action_moteur = if installation_en_vol {
                UiAction::Noop
            } else {
                UiAction::VoicePanel(Commande::InstallerMoteur)
            };
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .p(px(10.))
                    .rounded(px(8.))
                    .bg(p.error_container)
                    .text_color(p.error)
                    .text_size(px(12.))
                    .child(t("tts.engineMissing").to_string())
                    .child(
                        div().flex().items_start().child(
                            self.button("voice-install-engine", libelle_moteur, action_moteur, cx)
                                .primary()
                                .disabled(installation_en_vol)
                                .loading(pct_moteur.is_some())
                                .child(self.record_bounds("voice-install-engine")),
                        ),
                    )
                    .when_some(erreur_moteur, |zone, erreur| {
                        zone.child(
                            div()
                                .text_size(px(11.))
                                .child(erreur)
                                .child(self.record_bounds("voice-engine-error")),
                        )
                    }),
            );
        }

        if let Modeles::Chargement = self.voice_panel.modeles {
            body = body.child(self.caption(t("common.loading")));
        } else if let Modeles::Erreur(message) = &self.voice_panel.modeles {
            body = body.child(
                div()
                    .p(px(8.))
                    .rounded(px(8.))
                    .bg(p.error_container)
                    .text_color(p.error)
                    .text_size(px(12.))
                    .child(message.clone()),
            );
        } else if !catalogue.is_empty() {
            let choix: Vec<(String, UiAction)> = catalogue
                .iter()
                .map(|modele| {
                    let suffixe = if modele.installed {
                        String::new()
                    } else {
                        format!(" ({})", t("tts.notInstalled"))
                    };
                    (
                        format!(
                            "{} — {:.1} Go{}",
                            super::boards::tts_model_label(&modele.id),
                            modele.size_mb as f64 / 1000.,
                            suffixe
                        ),
                        UiAction::VoicePanel(Commande::ChoisirModele(modele.id.clone())),
                    )
                })
                .collect();
            // The field shows the **selected** model, not the word "Model": the
            // fixed label is carried by the caption above.
            let libelle_modele = modele
                .as_ref()
                .map(|modele| {
                    format!(
                        "{} — {:.1} Go",
                        super::boards::tts_model_label(&modele.id),
                        modele.size_mb as f64 / 1000.
                    )
                })
                .unwrap_or_else(|| t("common.loading").to_string());
            let choix_modele = self.panel_select(
                    "voice-model",
                    libelle_modele,
                    choix,
                    // "Higgs Audio v3 — 4.8 Go" fits whole at 280 px: the field
                    // must not trade the size for an ellipsis.
                    196.,
                    "voice-model",
                    "voice-model-label",
                    cx,
                );
            // Probe of the **selected** model for the gallery: the key carries
            // the id, which proves that the clicked card passed the right id
            // without reading a painted text.
            body = body.child(self.caption(t("settings.transcribeModel"))).child(
                div()
                    .relative()
                    .w_full()
                    .min_w_0()
                    .child(choix_modele)
                    .child(self.record_bounds(&format!(
                        "voice-panel-modele-{}",
                        self.voice_panel.modele
                    ))),
            );
            // Dedicated state line: the label of the field only has 110 px, the
            // mention must never be truncated there nor depend on its opening.
            // Selecting a model that is not installed stays possible.
            if let Some(mention) = mention {
                body = body.child(
                    div()
                        .relative()
                        .w_full()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(p.yellow)
                                .child(t(mention).to_string()),
                        )
                        .child(self.record_bounds("voice-model-notice")),
                );
            }
            // Installation of the selected model: full-width action, never a
            // disguised link. The percentage replaces the label during the
            // download.
            if let Some(modele) = modele.as_ref().filter(|modele| !modele.installed) {
                let pct =
                    progression_installation(
                        self.voice_panel.installation.as_ref(),
                        &Cible::Modele(modele.id.clone()),
                    );
                let libelle = if let Some(pct) = pct {
                    t_args("tts.installing", &[("pct", pct.to_string())])
                } else {
                    t_args(
                        "tts.install",
                        &[("size", format!("{:.1}", modele.size_mb as f64 / 1000.0))],
                    )
                };
                let action = if installation_en_vol {
                    UiAction::Noop
                } else {
                    UiAction::VoicePanel(Commande::InstallerModele(modele.id.clone()))
                };
                body = body.child(
                    self.voice_full_action(self.filled_control("voice-install", action, cx))
                        .child(libelle)
                        .child(self.record_bounds("voice-install")),
                );
                if let Some(erreur) = &erreur_modele {
                    body = body.child(
                        div()
                            .text_size(px(11.))
                            .text_color(p.error)
                            .child(erreur.clone())
                            .child(self.record_bounds("voice-install-error")),
                    );
                }
            }
        } else {
            body = body.child(self.caption(t("gpui.ui.manage_models")));
        }

        // Reference excerpt: real playback available before any generation,
        // without depending on an installed model nor on the transcription
        // editor. The player is only opened at the click, never when mounted.
        let reference = &self.voice_panel.reference;
        let player = reference.player.clone();
        let etat_reference = reference.etat();
        let (position_reference, duree_reference) = player
            .as_ref()
            .map(|player| (player.position_ms(), player.info.duration_ms))
            .unwrap_or((0, 0));
        let fraction_reference = if duree_reference > 0 {
            (position_reference as f32 / duree_reference as f32).clamp(0., 1.)
        } else {
            0.
        };
        let libelle_reference = match etat_reference {
            "chargement" => t("common.loading").to_string(),
            "erreur" => t("common.retry").to_string(),
            "lecture" => t("chat.pause").to_string(),
            "pause" => t("transcript.deleteResume").to_string(),
            "termine" => t("gpui.ui.voice_reference_replay").to_string(),
            _ => t("gpui.ui.voice_reference_listen").to_string(),
        };
        let icone_reference = if etat_reference == "lecture" {
            IconName::Pause
        } else {
            IconName::Play
        };
        let action_reference = if etat_reference == "chargement" {
            UiAction::Noop
        } else {
            UiAction::VoicePanel(Commande::ReferencePlay)
        };
        let mut bouton_reference = if etat_reference == "chargement" {
            self.voice_full_action(
                div()
                    .id("voice-reference-play")
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(p.high)
                    .text_color(p.muted),
            )
        } else {
            self.voice_full_action(self.filled_control(
                "voice-reference-play",
                action_reference,
                cx,
            ))
        };
        bouton_reference = bouton_reference.child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .gap(px(6.))
                .child(Icon::new(icone_reference).size(px(15.)))
                .child(libelle_reference),
        );
        bouton_reference = bouton_reference.child(self.record_bounds("voice-reference-play"));
        if etat_reference == "erreur" {
            bouton_reference = bouton_reference.child(self.record_bounds("voice-reference-retry"));
        }
        let duree_connue = duree_reference > 0 && player.is_some();
        let mut barre_reference = div()
            .id("voice-reference-progress")
            .relative()
            .h(px(14.))
            .w_full()
            .cursor_pointer()
            .child(self.record_bounds("voice-reference-progress"))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(5.))
                    .h(px(4.))
                    .rounded(px(2.))
                    .bg(p.high),
            )
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top(px(5.))
                    .h(px(4.))
                    .w(relative(fraction_reference))
                    .rounded(px(2.))
                    .bg(p.accent),
            );
        if duree_connue {
            barre_reference = barre_reference.child(
                div()
                    .absolute()
                    .left(relative(fraction_reference))
                    .top(px(2.))
                    .size(px(10.))
                    .rounded_full()
                    .bg(p.accent),
            );
            let duree = duree_reference;
            barre_reference = barre_reference.on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.focus.focus(window, cx);
                    let bounds = this
                        .module_bounds
                        .borrow()
                        .get("voice-reference-progress")
                        .copied();
                    if let Some(bounds) = bounds {
                        let fraction = ((f32::from(event.position.x - bounds.left()))
                            / f32::from(bounds.size.width).max(1.))
                        .clamp(0., 1.);
                        this.act(
                            UiAction::VoicePanel(Commande::ReferenceSeek(
                                (fraction * duree as f32) as u64,
                            )),
                            window,
                            cx,
                        );
                    }
                }),
            );
        }
        let temps_reference = if duree_connue {
            div()
                .flex()
                .items_center()
                .justify_between()
                .text_size(px(11.))
                .text_color(p.muted)
                .child(format!(
                    "{} / {}",
                    duree_lisible(position_reference),
                    duree_lisible(duree_reference)
                ))
                .child(self.record_bounds("voice-reference-time"))
        } else {
            div()
        };
        let mut extrait = div()
            .id("voice-reference")
            .flex()
            .flex_col()
            .gap(px(6.))
            .p(px(10.))
            .rounded(px(10.))
            .bg(p.card)
            .border_1()
            .border_color(p.border)
            .child(self.record_bounds("voice-reference"))
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(p.muted)
                    .child(t("gpui.ui.voice_reference_excerpt")),
            )
            .child(bouton_reference)
            .child(barre_reference)
            .child(temps_reference);
        if let Some(erreur) = reference.erreur.clone() {
            extrait = extrait.child(
                div()
                    .text_size(px(11.))
                    .text_color(p.error)
                    .child(erreur)
                    .child(self.record_bounds("voice-reference-error")),
            );
        }
        // "Edit the transcription" stays next to the excerpt, before the text
        // to say; folded by default on a saved transcription.
        if montrer_controle {
            extrait = extrait.child(
                self.bare_control(
                    "voice-transcription-toggle",
                    UiAction::VoicePanel(Commande::ModifierTranscription),
                    cx,
                )
                .justify_start()
                .px(px(0.))
                .py(px(2.))
                .text_size(px(11.))
                .text_color(p.muted)
                .hover(move |style| style.text_color(p.accent))
                .child(t("gpui.ui.voice_edit_transcription"))
                .child(self.record_bounds("voice-transcription-toggle")),
            );
        }
        body = body.child(extrait);

        // Conditional transcription: an excerpt already saved stays folded
        // (neither an open field nor a warning) and goes as it is to
        // `tts-generate`. The field is only painted before the text when it was
        // missing at the opening or on an explicit choice to correct it.
        if montrer_transcription {
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(p.muted)
                            .child(t("tts.referenceText")),
                    )
                    .child(
                        div()
                            .p(px(8.))
                            .rounded(px(10.))
                            .bg(p.high)
                            .border_1()
                            .border_color(p.border)
                            .child(
                                Input::new(&self.voice_panel.transcription)
                                    .appearance(false)
                                    .bordered(false)
                                    .p_0()
                                    .text_size(px(12.)),
                            )
                            .child(self.record_bounds("voice-transcription"))
                            .child(self.record_bounds(&format!(
                                "voice-transcription-value-{}",
                                compter(&transcription)
                            ))),
                    )
                    .child(self.caption(t("tts.referenceTextHint"))),
            );
        }

        body = body.child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(div().text_size(px(12.)).text_color(p.muted).child(format!(
                    "{} ({}/{})",
                    t("tts.text"),
                    compter(&texte),
                    MAX_TEXTE
                )))
                .child(self.record_bounds(&format!(
                    "voice-text-count-{}",
                    compter(&texte)
                )))
                .child(
                    div()
                        .min_h(px(72.))
                        // + 4 px inside the `xsmall` area = 8 px of text.
                        .px(px(4.))
                        .py(px(8.))
                        .rounded(px(10.))
                        .bg(p.high)
                        .border_1()
                        .border_color(p.border)
                        .child(
                            Textarea::new(&self.voice_panel.texte)
                                .xsmall()
                                .appearance(false)
                                .bordered(false)
                                .p_0()
                                .text_size(px(12.)),
                        )
                        .child(self.record_bounds("voice-text")),
                ),
        );

        // Secondary access in the card of the excerpt: it always comes before
        // the text to say.

        if let Some(erreur) = &self.voice_panel.erreur {
            body = body.child(
                div()
                    .p(px(8.))
                    .rounded(px(8.))
                    .bg(p.error_container)
                    .text_color(p.error)
                    .text_size(px(12.))
                    .child(erreur.clone())
                    .child(self.record_bounds("voice-error")),
            );
        }

        if let Some(progression) = self.voice_panel.progression {
            body = body.child(
                self.caption(format!("{} {} %", t("tts.generating"), progression))
                    .child(self.record_bounds("voice-progress")),
            );
        }

        let libelle_generation = if self.voice_panel.generation.is_some() {
            t("tts.generating")
        } else {
            t("tts.generate")
        };
        // Same template as "Install the model". Disabled (blocking reason or
        // generation in progress), calm variant: neither hover, nor click, nor
        // pointer cursor; the label stays centred.
        let bouton_generation = if raison.is_none() {
            self.voice_full_action(self.filled_control(
                "voice-generate",
                UiAction::VoicePanel(Commande::Generer),
                cx,
            ))
        } else {
            self.voice_full_action(
                div()
                    .id("voice-generate")
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(p.high)
                    .text_color(p.muted),
            )
        };
        body = body.child(
            bouton_generation
                .child(libelle_generation)
                .child(self.record_bounds("voice-generate")),
        );
        // A single warning: the labels already painted in the body (mention
        // under the field, visible transcription, engine banner, progress,
        // label of the text) are not repeated in the footer.
        if let Some(raison) = raison_pied(
            raison,
            mention,
            montrer_transcription,
            pret && moteur.is_none(),
            self.voice_panel.progression.is_some(),
        )
            && pret {
                body = body.child(
                    self.caption(t(raison))
                        .child(self.record_bounds("voice-reason")),
                );
            }

        if let Some(resultat) = self.voice_panel.resultat.clone() {
            let publication = self.voice_panel.publication.is_some();
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .p(px(12.))
                    .rounded(px(12.))
                    .bg(p.card)
                    .border_1()
                    .border_color(p.border)
                    .child(self.heading(t("gpui.ui.generated_voice")))
                    .child(self.caption(resultat.libelle.clone()))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(8.))
                            .child(
                                self.button(
                                    "voice-listen",
                                    t("settings.cuePreview"),
                                    UiAction::LocalPreview(resultat.chemin),
                                    cx,
                                )
                                .child(self.record_bounds("voice-listen")),
                            )
                            .child(
                                self.button(
                                    "voice-publish",
                                    t("tts.addToSoundboard"),
                                    UiAction::VoicePanel(Commande::Publier),
                                    cx,
                                )
                                .primary()
                                .disabled(publication)
                                .loading(publication)
                                .child(self.record_bounds("voice-publish")),
                            ),
                    )
                    .child(self.record_bounds("voice-result")),
            );
        }

        // `with_scrollbar` returns a `Stateful<Div>`: the public signature is
        // `AnyElement`, so the conversion is explicit.
        self.with_scrollbar("voice-form", ScrollbarAxis::Vertical, body)
            .into_any_element()
    }
}

/// Turns the pure fields into a JSON object for `Action::Native`.
fn valeur(champs: Vec<(&'static str, Option<String>)>) -> Value {
    Value::Object(
        champs
            .into_iter()
            .map(|(cle, valeur)| {
                (
                    cle.to_owned(),
                    valeur.map(Value::String).unwrap_or(Value::Null),
                )
            })
            .collect(),
    )
}

/// Authoritative inventory of `inference_status`: `tts` must be an array and
/// `tts_engine` must be present (string or `null`). An explicit `tts_engine:
/// null` means "detection failed", not "keep the old path".
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Inventaire {
    pub modeles: Vec<ModeleVoix>,
    pub moteur: Option<String>,
}

pub(super) fn inventaire_depuis(data: &Value) -> Option<Inventaire> {
    let liste = data.get("tts")?.as_array()?;
    let moteur = match data.get("tts_engine")? {
        Value::Null => None,
        Value::String(chemin) if chemin.is_empty() => None,
        Value::String(chemin) => Some(chemin.clone()),
        _ => return None,
    };
    let modeles = liste.iter().filter_map(modele_depuis).collect();
    Some(Inventaire { modeles, moteur })
}

fn modele_depuis(modele: &Value) -> Option<ModeleVoix> {
    Some(ModeleVoix {
        id: modele.get("id")?.as_str()?.to_owned(),
        family: modele
            .get("family")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        size_mb: modele
            .get("size_mb")
            .and_then(Value::as_u64)
            .unwrap_or_default(),
        needs_reference_text: modele
            .get("needs_reference_text")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        installed: modele
            .get("installed")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}

#[cfg(test)]
fn modeles_depuis(data: &Value) -> Vec<ModeleVoix> {
    inventaire_depuis(data)
        .map(|inventaire| inventaire.modeles)
        .unwrap_or_default()
}

/// Tests of the JSON bridge. The pure section above can also be checked by
/// `build-scripts/check-gpui-voice-panel.py`.
#[cfg(test)]
mod tests_modeles_json {
    use super::{inventaire_depuis, modeles_depuis};
    use serde_json::json;

    #[test]
    fn le_catalogue_lit_les_cles_serde_snake_case() {
        let data = json!({
            "tts_engine": "/opt/audiocpp/audiocpp_cli",
            "tts": [
                { "id": "chatterbox", "family": "chatterbox", "size_mb": 2000,
                  "needs_reference_text": false, "installed": true, "path": "/m/cb" },
                { "id": "higgs_v3", "family": "higgs", "size_mb": 3500,
                  "needs_reference_text": true, "installed": false, "path": null }
            ]
        });
        let modeles = modeles_depuis(&data);
        assert_eq!(modeles.len(), 2);
        assert_eq!(modeles[0].id, "chatterbox");
        assert!(modeles[0].installed);
        assert!(!modeles[0].needs_reference_text);
        assert_eq!(modeles[1].size_mb, 3500);
        assert!(modeles[1].needs_reference_text);
    }

    #[test]
    fn les_cles_camel_case_ne_sont_pas_devinees() {
        let data = json!({
            "tts_engine": null,
            "tts": [{ "id": "x", "needsReferenceText": true, "sizeMb": 1 }]
        });
        let modeles = modeles_depuis(&data);
        assert_eq!(modeles.len(), 1);
        assert!(!modeles[0].needs_reference_text);
        assert_eq!(modeles[0].size_mb, 0);
    }

    #[test]
    fn un_moteur_null_est_autoritaire_et_un_tableau_vide_est_valide() {
        let absent = json!({ "tts_engine": null, "tts": [] });
        let inventaire = inventaire_depuis(&absent).expect("inventaire valide");
        assert!(inventaire.modeles.is_empty());
        assert_eq!(inventaire.moteur, None);

        let present = json!({
            "tts_engine": "/opt/audiocpp",
            "tts": []
        });
        assert_eq!(
            inventaire_depuis(&present).and_then(|inventaire| inventaire.moteur),
            Some("/opt/audiocpp".into())
        );
    }

    #[test]
    fn une_reponse_malformee_n_est_pas_un_inventaire_vide() {
        assert!(inventaire_depuis(&json!({ "tts": [] })).is_none());
        assert!(inventaire_depuis(&json!({ "tts_engine": 3, "tts": [] })).is_none());
        assert!(inventaire_depuis(&json!({ "tts_engine": null, "tts": {} })).is_none());
    }
}
