//! Volet **Voix** de la soundboard — parcours inline (première tranche).
//!
//! Port de `src/components/chat/VoicePanel.tsx` : une voix enregistrée s'ouvre
//! dans le panneau, on saisit un texte, on génère, on écoute, on ajoute.
//! Ce module ne peint que l'écran et l'état ; il ne fait aucune synthèse et
//! n'écrit rien dans Matrix de lui-même.
//!
//! Contrat de branchement (tranche isolée, hors de ce fichier) :
//!   1. `ui/mod.rs` : `mod voice_panel;`, un champ
//!      `voice_panel: voice_panel::VoicePanel` initialisé par
//!      `VoicePanel::new(window, cx)`, et une variante
//!      `UiAction::VoicePanel(voice_panel::Commande)` dont le bras appelle
//!      `self.voice_panel_commande(commande, window, cx)`.
//!   2. `ui/boards.rs` : la carte d'une voix émet
//!      `UiAction::VoicePanel(Commande::Ouvrir(event_id))` ; en tête de
//!      `render_voice_library`, `if self.voice_panel.ouverte.is_some() { return
//!      self.render_voice_form(cx); }`. Le bouton « nouvelle voix » existant
//!      garde son ancienne action tant que le sélecteur local (T3) n'existe
//!      pas : aucune entrée morte.
//!   3. `ui/mod.rs::receive` : router `Event::Completed/Failed/Progress` vers
//!      `voice_panel_complete/failed/progress` avant la logique d'overlay ;
//!      appeler `voice_panel_invalider(self.board_can_upload)` au changement de
//!      board (`select_room`, `Event::Boards`) et dispatcher
//!      `Action::CancelOperation(id)` sur l'id retourné.
//!
//! Ce qui n'est **pas** dans cette tranche : sources fichier/URL/son, aperçu de
//! la référence, installation de modèle/moteur, portrait, édition, suppression,
//! transcription automatique, diffusion. Voir `docs/parite-voix-soundboard.md`.
//!
//! Correction d'audit appliquée ici : `VoicePanel.tsx:509-522` publie le
//! résultat **sans** métadonnées de référence (`undefined`). La publication
//! ci-dessous n'envoie donc ni `voix`, ni `ref_text`, ni `avatar` : le son
//! reste un son ordinaire et continue d'apparaître dans l'onglet Sons. Ranger
//! une transcription privée dans le board n'est pas ce parcours.

use super::*;

// ===== début règles pures (extractible pour rustc --test) =====
use std::path::PathBuf;

/// Nombre maximal de caractères du texte à prononcer (`MAX_TEXT`, Tauri).
/// Compté en `char` Rust (points de code Unicode), pas en octets ni en unités
/// UTF-16 : un idéogramme ou un emoji vaut 1.
pub(super) const MAX_TEXTE: usize = 500;

/// Longueur du libellé dérivé du texte (`text.trim().slice(0, 60)` en Tauri).
pub(super) const MAX_LIBELLE: usize = 60;

/// Un modèle du catalogue, tel que sérialisé par
/// `sion_inference::tts::list_tts_models` (`tts.rs:150-158`) : les clés sont
/// **snake_case** (`id`, `family`, `size_mb`, `needs_reference_text`,
/// `installed`, `path`), pas les noms camelCase du service TypeScript.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ModeleVoix {
    pub id: String,
    pub family: String,
    pub size_mb: u64,
    pub needs_reference_text: bool,
    pub installed: bool,
}

/// Ce que l'installation en vol concerne. Un seul téléchargement à la fois :
/// le backend sérialise déjà les installations, et l'interface ne doit pas
/// afficher deux progressions concurrentes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Cible {
    Modele(String),
    Moteur,
}

/// Ce qui identifie la surface d'une génération. Une réponse ne s'applique que
/// si le board, le compte et la voix sont encore ceux du départ, et si le
/// droit d'écriture est toujours là.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Contexte {
    pub board: Option<String>,
    pub compte: String,
    pub voice_event: String,
}

/// Installation en vol. Le contexte complet (board + compte + voix) est figé
/// pour juger une erreur et pour consommer le terminal sans le peindre sur une
/// autre surface.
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

/// Erreur d'installation, distincte de l'erreur de génération. Elle n'est
/// peinte que pour sa cible et sa surface d'origine.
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

/// Une génération soumise. Tout ce qui part au moteur et tout ce qui étiquettera
/// le résultat est **figé ici** : changer le modèle ou le texte après coup ne
/// modifie ni la requête en vol ni l'étiquette d'un ancien résultat.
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

/// Le WAV produit. Aucune transcription : elle ne doit pas être recopiée.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Resultat {
    pub chemin: PathBuf,
    pub libelle: String,
    pub modele: String,
}

pub(super) fn compter(texte: &str) -> usize {
    texte.chars().count()
}

/// Tronque sur une frontière de `char` : jamais au milieu d'un octet, donc
/// jamais de panique ni de texte invalide. Un groupe de graphèmes (emoji ZWJ)
/// peut être coupé, comme le fait déjà Tauri avec `slice` en UTF-16.
pub(super) fn tronquer(texte: &str, max: usize) -> String {
    if compter(texte) <= max {
        return texte.to_owned();
    }
    texte.chars().take(max).collect()
}

/// Libellé du son produit : le texte dit, borné à 60 caractères. Pas de champ
/// « nom » séparé dans ce parcours.
pub(super) fn etiquette(texte: &str) -> String {
    tronquer(texte.trim(), MAX_LIBELLE).trim_end().to_owned()
}

/// Modèle sélectionné à l'ouverture : le **premier installé** dans l'ordre du
/// catalogue, sinon la première entrée (non installée, avec son état affiché).
/// Aucun catalogue vide n'invente de choix.
pub(super) fn modele_initial(modeles: &[ModeleVoix]) -> Option<String> {
    modeles
        .iter()
        .find(|modele| modele.installed)
        .or_else(|| modeles.first())
        .map(|modele| modele.id.clone())
}

/// Rafraîchissement du catalogue : la sélection manuelle encore présente
/// survit ; si elle a disparu, on retombe sur la règle du premier installé.
/// Aucune préférence persistante n'est introduite.
pub(super) fn modele_apres_rafraichissement(selection: &str, modeles: &[ModeleVoix]) -> String {
    if !selection.is_empty() && modeles.iter().any(|modele| modele.id == selection) {
        selection.to_owned()
    } else {
        modele_initial(modeles).unwrap_or_default()
    }
}

/// Un modèle ne s'installe que s'il existe, n'est pas déjà installé et qu'aucun
/// téléchargement n'est en vol.
pub(super) fn peut_installer_modele(
    modele: Option<&ModeleVoix>,
    installation_en_vol: bool,
) -> bool {
    !installation_en_vol && modele.is_some_and(|modele| !modele.installed)
}

/// Le moteur ne s'installe que s'il manque et qu'aucune opération n'est en vol.
pub(super) fn peut_installer_moteur(moteur: Option<&str>, installation_en_vol: bool) -> bool {
    !installation_en_vol && moteur.is_none()
}

/// Pourcentage à peindre sur la cible concernée ; `None` si c'est une autre
/// cible ou si l'opération n'a pas encore commencé.
pub(super) fn progression_installation(
    installation: Option<&Installation>,
    cible: &Cible,
) -> Option<u64> {
    installation
        .filter(|installation| &installation.cible == cible)
        .and_then(|installation| installation.progression)
}

/// État d'installation affiché **sous le champ fermé** : un modèle non
/// installé reste sélectionnable à la main, mais la mention doit être lisible
/// sans ouvrir le menu.
pub(super) fn mention_installation(modele: Option<&ModeleVoix>) -> Option<&'static str> {
    modele
        .filter(|modele| !modele.installed)
        .map(|_| "tts.notInstalled")
}

/// Le pied ne répète pas un motif déjà lisible dans le corps : mention sous le
/// champ, libellé/compteur du texte, éditeur de transcription ouvert, bandeau
/// moteur ou ligne de progression. Les autres raisons de blocage restent.
pub(super) fn raison_pied(
    raison: Option<&'static str>,
    mention: Option<&'static str>,
    transcription_visible: bool,
    moteur_visible: bool,
    progression_visible: bool,
) -> Option<&'static str> {
    match raison? {
        "tts.notInstalled" if mention.is_some() => None,
        // « Texte à prononcer » est le libellé du champ vide, déjà peint avec
        // son compteur au-dessus de l'éditeur : jamais une deuxième fois.
        "tts.text" => None,
        "tts.referenceText" if transcription_visible => None,
        "tts.engineMissing" if moteur_visible => None,
        "tts.generating" if progression_visible => None,
        autre => Some(autre),
    }
}

/// Pourquoi « Générer » est inactif. La clé est un libellé existant : aucune
/// clé nouvelle n'est introduite pour cette tranche.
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
        return Some("tts.model");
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

/// L'éditeur de transcription est-il peint ? L'ouverture est **figée** : elle
/// ne se déduit jamais du contenu courant, sinon le champ disparaîtrait dès le
/// premier caractère effacé. Une transcription absente à l'ouverture est
/// exposée d'office, avant le texte à prononcer ; une transcription déjà
/// enregistrée reste repliée derrière l'accès secondaire.
pub(super) fn transcription_visible(
    needs_reference_text: bool,
    ouverte: bool,
    initiale_presente: bool,
) -> bool {
    needs_reference_text && (ouverte || !initiale_presente)
}

/// Accès secondaire discret « Modifier la transcription » : seulement pour un
/// modèle qui l'exige, quand un extrait renseigné est replié. Un extrait
/// absent n'a rien à replier : son champ est déjà peint.
pub(super) fn controle_transcription_visible(
    needs_reference_text: bool,
    ouverte: bool,
    initiale_presente: bool,
) -> bool {
    needs_reference_text && initiale_presente && !ouverte
}

/// La réponse appartient-elle encore à la surface qui l'a demandée ?
pub(super) fn correspond(attendu: &Contexte, actuel: &Contexte, droit: bool) -> bool {
    droit && attendu == actuel
}

/// Fige l'étiquette et le modèle au moment où le WAV arrive : le résultat ne
/// relit jamais l'état courant.
pub(super) fn resultat_depuis(generation: &Generation, chemin: PathBuf) -> Resultat {
    Resultat {
        chemin,
        libelle: generation.libelle.clone(),
        modele: generation.modele.clone(),
    }
}

/// Champs exacts de `tts-generate` (`inference.rs:54-100`). `reference` porte la
/// transcription de l'extrait **seulement** pour les modèles qui l'exigent ;
/// Tauri envoie sinon une chaîne vide (`VoicePanel.tsx:486-492`).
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

/// Champs exacts de `tts-publish` (`inference.rs:105-152`). Volontairement
/// **sans** `voix`, `ref_text` ni `avatar` : le résultat est un son ordinaire.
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
    // Imports nommés, jamais `use super::*` : le crate importe l'attribut GPUI
    // `test`, qui masquerait `#[test]` dans ce module.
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
        assert_eq!(coupe.len(), 1_000); // 2 octets par 'é'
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
        // Deux installés : le premier du catalogue gagne, sans préférence
        // « chatterbox » inventée.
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
        // Catalogue réel de la capture : aucun des deux premiers n'est
        // installé, seul Qwen l'est. Le champ fermé doit l'annoncer.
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
        // Le libellé/compteur « Texte à prononcer (0/500) » est déjà peint :
        // le pied ne le répète jamais, même sans mention d'installation.
        assert_eq!(raison_pied(Some("tts.text"), None, false, false, false), None);
        // Éditeur de transcription ouvert : le libellé du champ suffit.
        assert_eq!(
            raison_pied(Some("tts.referenceText"), None, true, false, false),
            None
        );
        assert_eq!(
            raison_pied(Some("tts.referenceText"), None, false, false, false),
            Some("tts.referenceText")
        );
        // Bandeau moteur et ligne de progression déjà peints.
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
        // Voix déjà renseignée : aucun champ ni avertissement ouvert, seulement
        // l'accès secondaire discret.
        assert!(!transcription_visible(true, false, true));
        assert!(controle_transcription_visible(true, false, true));
        // Choix explicite de correction : le champ reste peint, même vide.
        assert!(transcription_visible(true, true, true));
        assert!(!controle_transcription_visible(true, true, true));
    }

    #[test]
    fn une_transcription_absente_est_exposee_et_le_reste_pendant_la_saisie() {
        // L'ouverture est figée sur l'absence initiale : effacer le champ ne
        // doit pas le faire disparaître.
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
        // L'utilisateur change ensuite texte et modèle dans l'éditeur.
        let mut courant = soumise.clone();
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
            contexte: contexte.clone(),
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
/// Durée d'écoute affichée depuis une position PCM (millisecondes).
fn duree_lisible(ms: u64) -> String {
    let secondes = ms / 1000;
    format!("{}:{:02}", secondes / 60, secondes % 60)
}

// ===== fin règles pures =====

/// Où en est le catalogue de modèles (`Query::Models`).
#[derive(Clone, Debug)]
pub(super) enum Modeles {
    Inconnu,
    Chargement,
    Pret {
        modeles: Vec<ModeleVoix>,
        /// Chemin du moteur audio.cpp s'il est utilisable (`tts_engine`).
        moteur: Option<String>,
    },
    Erreur(String),
}

/// Voix de la galerie ouverte dans le formulaire. Sa transcription privée
/// (`ref_text`) n'est chargée que dans le champ d'édition ; elle n'est jamais
/// recopiée dans le résultat ni dans la publication.
#[derive(Clone, Debug)]
pub(super) struct Ouverte {
    pub contexte: Contexte,
    pub label: String,
    pub emoji: String,
    pub avatar_url: Option<String>,
    pub reference_mxc: String,
}

/// Publication en vol : son id suffit à distinguer la réponse.
#[derive(Clone, Debug)]
struct Publication {
    id: u64,
    compte: String,
    board: Option<String>,
}

/// Lecture de l'extrait de référence de la voix ouverte. Le fichier vient du
/// cache privé du profil (même chemin `Action::OpenMedia` que les autres
/// médias) et le lecteur est le vrai `Player` local. Aucun état n'est déduit
/// d'un clic : la phase et la position viennent du lecteur lui-même.
#[derive(Default)]
struct ReferenceAudio {
    /// Demande `OpenMedia` ou ouverture du `Player` en vol.
    request: Option<u64>,
    /// Dernière demande acceptée par un lecteur : retenue pour consommer un
    /// `OpenFile` tardif après la fermeture.
    derniere_requete: Option<u64>,
    player: Option<Arc<crate::media::Player>>,
    /// Erreur locale de l'extrait (jamais un toast global).
    erreur: Option<String>,
    /// Demandes dont la surface a été fermée : consommées sans son tardif.
    retires: std::collections::VecDeque<u64>,
    /// Lecteurs déjà arrêtés : leur `PlayerFailed` tardif ne doit pas devenir
    /// une erreur globale.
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

/// Fin d'une surface : la génération à annuler et la requête média de
/// l'extrait à annuler, séparément. Le lecteur local est déjà arrêté.
pub(super) struct Fermeture {
    pub generation: Option<u64>,
    pub reference: Option<u64>,
}

/// Commandes de l'écran, portées par une seule variante `UiAction` pour que le
/// branchement dans `ui/mod.rs` reste d'une ligne.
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

/// État complet du volet Voix. Les entrées sont des entités GPUI : le texte est
/// lu au moment de générer, jamais recopié dans un état parallèle.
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
    /// Écoute de la référence, indépendante du modèle et de la génération.
    reference: ReferenceAudio,
    /// IDs d'opérations dont la surface a été fermée : leur réponse terminale
    /// ou de progression est consommée par ce volet, jamais par la logique
    /// globale (toast, drapeaux de connexion). Ensemble borné.
    retires: std::collections::VecDeque<u64>,
    texte: Entity<TextareaState>,
    transcription: Entity<InputState>,
    /// Choix explicite de corriger la transcription pour cette génération.
    transcription_ouverte: bool,
    /// La voix portait déjà une transcription à l'ouverture : l'éditeur reste
    /// replié derrière son accès secondaire, et la valeur est réutilisée
    /// telle quelle par `tts-generate`.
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

    /// Ferme l'écran et rend les ids à annuler, s'il y en a. Le lecteur de
    /// l'extrait est arrêté ici : aucun son ne doit survivre au Retour.
    pub(super) fn fermer(&mut self) -> Fermeture {
        let generation = self.generation.take().map(|generation| generation.id);
        if let Some(id) = generation {
            self.retirer(id);
        }
        // Une publication n'est jamais annulée (elle est déjà partie) : seul
        // son retour de volet est ignoré, via le même ensemble borné.
        if let Some(publication) = self.publication.take() {
            self.retirer(publication.id);
        }
        let reference = self.arreter_reference();
        self.progression = None;
        self.erreur = None;
        self.resultat = None;
        self.ouverte = None;
        // L'ouverture/le repli appartiennent à la voix ouverte : une autre
        // voix repart de son propre état, jamais de la correction précédente.
        self.transcription_ouverte = false;
        self.transcription_initiale = false;
        Fermeture {
            generation,
            reference,
        }
    }

    /// Arrête le seul lecteur de l'extrait et rend la requête `OpenMedia` en
    /// vol à annuler. L'id du lecteur est retenu pour consommer un
    /// `PlayerFailed` tardif sans erreur globale.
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

    #[cfg(any(debug_assertions, test))]
    pub(super) fn est_reference_retire(&self, request: u64) -> bool {
        self.reference.retires.contains(&request)
    }

    #[cfg(any(debug_assertions, test))]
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

    /// Consomme la réponse d'une opération fermée : une seule fois, par id.
    fn consommer(&mut self, id: u64) -> bool {
        if let Some(position) = self.retires.iter().position(|retire| *retire == id) {
            self.retires.remove(position);
            return true;
        }
        false
    }
}

impl SionApp {
    /// Harnais DÉMO : jamais actif en production. Il exige l'aperçu ET une
    /// demande explicite par variable d'environnement, sur le seul scénario
    /// `parity-board-voices*` qui monte le canal.
    #[cfg(debug_assertions)]
    pub(super) fn voice_panel_demo(&self) -> bool {
        self.preview_mode
            && std::env::var("SION_PREVIEW_VOICE_PANEL").as_deref() == Ok("1")
    }

    /// Met à jour la trace du harnais par remplacement atomique. Aucun effet
    /// hors du mode DÉMO ; le fichier vit dans le profil du scénario.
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

    /// Annule une génération : en DÉMO le moteur n'est jamais appelé, seule
    /// l'intention est consignée.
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

    /// Applique une fermeture : génération annulée et requête média de
    /// l'extrait annulée. Le lecteur local a déjà été arrêté par `fermer`.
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

    /// Purge les sondes d'installation/erreur quand leur contrôle disparaît :
    /// une sonde absolue resterait sinon dans la trace avec un ancien rectangle.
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

    /// Sondes qui dépendent du modèle choisi : visibilité du champ de
    /// transcription, mention d'installation, cibles. Elles sont persistantes
    /// entre deux repeintes, donc chaque changement doit les retirer lui-même.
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

    /// Catalogue des modèles : requête réelle, ou trace DÉMO (le harnais
    /// fournit lui-même la réponse, sans réseau ni audio.cpp).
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

    /// `Action::Native` du parcours Voix. En DÉMO, la commande est tracée mais
    /// jamais envoyée : aucune synthèse, aucun téléversement, aucune Matrix.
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

    /// Applique la limite de 500 caractères au **texte**. La transcription n'a
    /// aucun plafond dans la référence (`VoicePanel.tsx:1008-1035` : simple
    /// `<input>` sans `maxLength`) : ne pas l'inventer ici.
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
        // Contrat de surface : l'onglet Voix n'existe que pour un board connu
        // dont on a le droit d'écriture (`boards.rs:587`).
        if !self.board_voice_tab || !self.board_can_upload || self.board.is_none() {
            return;
        }
        // Une publication en vol ne se remplace pas : sa réponse n'aurait plus
        // de propriétaire et retomberait dans la logique d'overlay.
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
        // Une génération remplacée est annulée, jamais abandonnée en silence.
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
        // Changer de voix arrête le seul lecteur de référence précédent ; une
        // requête média encore en vol est annulée avant d'ouvrir la nouvelle.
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
        // Tauri ne vide pas le texte en ouvrant une autre voix
        // (`openVoice`, VoicePanel.tsx:309-327) : on garde la même règle.
        // La transcription de la voix est chargée dans l'entrée pour le
        // payload, mais son éditeur n'est peint que si elle manquait à
        // l'ouverture ou si l'utilisateur demande explicitement à la corriger.
        let transcription = voix.ref_text.clone().unwrap_or_default();
        let initiale_presente = !transcription.trim().is_empty();
        self.voice_panel
            .transcription
            .update(cx, |input, cx| input.set_value(transcription, window, cx));
        self.voice_panel.transcription_initiale = initiale_presente;
        self.voice_panel.transcription_ouverte = false;
        // Trace DÉMO : prouve la valeur réellement chargée pour cette voix,
        // même quand son éditeur reste replié.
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

    /// Contexte complet de la surface d'installation : volet ouvert, board,
    /// compte, voix et droit d'écriture encore identiques.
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

    /// Lance le téléchargement du modèle sélectionné. Un modèle déjà installé,
    /// un autre modèle sélectionné ou une installation en vol est refusé ;
    /// rien ne part sans un clic.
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
            cible: cible.clone(),
            progression: Some(0),
            contexte,
        });
        self.voice_panel_native(id, "tts-model", json!({ "model": modele.id }));
        cx.notify();
    }

    /// Installe le moteur audio.cpp s'il manque. Une seule opération à la fois.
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
        // La transcription n'est pas plafonnée par la référence ; Tauri la
        // transmet seulement `trim()` (`VoicePanel.tsx:486-492`).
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
        // Le contexte et le droit sont revérifiés juste avant l'envoi : entre
        // l'ouverture et le clic, le board a pu changer ou les droits tomber.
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
        // `Action::Native` part directement : aucun overlay n'est ouvert, donc
        // `overlay.request` reste intact pour les autres surfaces.
        let champs = valeur(champs_generation(&generation, modele.needs_reference_text));
        self.voice_panel_native(id, "tts-generate", champs);
        cx.notify();
    }

    fn voice_panel_publier(&mut self, cx: &mut Context<Self>) {
        let Some(resultat) = self.voice_panel.resultat.clone() else {
            return;
        };
        // Une seule opération à la fois, et seulement sur la surface d'origine.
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
        // Comme Tauri : ni `voix`, ni `ref_text`, ni portrait. Le son reste
        // jouable et visible dans l'onglet Sons.
        let champs = valeur(champs_publication(&resultat, self.board.as_deref()));
        self.voice_panel_native(id, "tts-publish", champs);
        cx.notify();
    }

    /// Réponse d'une requête ou d'une action native. Rend `true` si elle
    /// appartenait au volet Voix : l'appelant ne doit alors pas la traiter
    /// comme une réponse d'overlay.
    pub(super) fn voice_panel_complete(
        &mut self,
        id: u64,
        data: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // Réponse d'une opération dont le volet est fermé : consommée ici par
        // son id exact, jamais par la logique globale (`Event::Failed` global
        // afficherait une erreur et effacerait les drapeaux de connexion).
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
            // Un inventaire valide vide est respecté ; un `tts_engine: null`
            // explicite efface le moteur, il ne reprend pas l'ancien chemin.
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
            // Un succès ne touche que l'erreur de sa cible ; l'erreur de
            // génération concurrente reste intacte.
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
        if let Some(generation) = self.voice_panel.generation.clone() {
            if generation.id == id {
                let actuel = self.voice_panel_contexte();
                if !correspond(&generation.contexte, &actuel, self.board_can_upload) {
                    // Board, compte, voix ou droit ont changé : la réponse est
                    // tardive, on la jette et on arrête le moteur.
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
                        self.voice_panel.erreur = Some(t("gpui.trimDecodeFailed").to_string());
                    }
                }
                self.forget_preview_bounds("voice-error");
                self.voice_panel.generation = None;
                self.voice_panel.progression = None;
                cx.notify();
                return true;
            }
        }
        if let Some(publication) = self.voice_panel.publication.clone() {
            if publication.id == id {
                self.voice_panel.publication = None;
                if self.user_id() == publication.compte && self.board == publication.board {
                    // Comme `publish` dans Tauri : texte et résultat vidés, on
                    // reste dans l'éditeur, aucune diffusion automatique.
                    // Le rafraîchissement du board et la notice sont déjà émis
                    // par `tts-publish` (`inference.rs:146-151`) : ne pas les
                    // doubler ici.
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
            // Le terminal d'une autre surface est consommé par son id, sans
            // affichage. La même cible garde son erreur localisée.
            if correspond(&installation.contexte, &actuel, self.board_can_upload) {
                self.voice_panel.erreur_installation = Some(ErreurInstallation {
                    cible: installation.cible,
                    contexte: installation.contexte,
                    message: t_args(
                        "gpui.ui.voice_install_failed",
                        &[("error", message.to_owned())],
                    )
                    .to_string(),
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
                Some(t_args("gpui.pendingFailed", &[("error", message.to_owned())]).to_string());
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
                Some(t_args("gpui.pendingFailed", &[("error", message.to_owned())]).to_string());
            return true;
        }
        false
    }

    pub(super) fn voice_panel_progress(&mut self, id: u64, percent: u64) -> bool {
        // `Progress` n'est pas terminal : l'id retiré reste disponible pour le
        // `Failed`/`Completed` qui peut suivre la même génération annulée.
        if self.voice_panel.est_retire(id) {
            return true;
        }
        if let Some(installation) = &mut self.voice_panel.installation {
            if installation.id == id {
                installation.progression = Some(percent.min(100));
                return true;
            }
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

    /// Ferme le volet si le board, le compte ou le droit ont changé. Rend l'id
    /// de la génération à annuler, que l'appelant dispatche en
    /// `Action::CancelOperation(id)`.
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

    /// Changement de compte : efface les brouillons de l'ancien compte. Le
    /// catalogue de modèles n'est pas lié au compte, il reste donc en place ;
    /// une requête de catalogue en vol garde son id, sinon sa réponse
    /// retomberait dans la logique d'overlay. Rend l'id de génération à annuler.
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

    /// Gabarit commun des actions pleines du volet Voix. « Générer » reprend
    /// exactement les dimensions de « Installer le modèle » (pleine largeur,
    /// 14/8 px, 36 px de haut, rayon 10, texte 13) : un helper local évite la
    /// dérive sans toucher aux primitives globales.
    fn voice_full_action(&self, bouton: Stateful<Div>) -> Stateful<Div> {
        bouton
            .w_full()
            .px(px(14.))
            .py(px(8.))
            .min_h(px(36.))
            .rounded(px(10.))
            .text_size(px(13.))
    }

    /// Ouvre l'extrait au premier clic, met en pause, reprend ou rejoue.
    /// Aucun démarrage au montage : le lecteur n'existe qu'après ce geste.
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

    /// Curseur de lecture : rouvre le lecteur à la position choisie. La
    /// position de départ est un offset PCM réellement décodé par la suite.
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

    /// Consomme les retours du lecteur de référence avant tout autre routage.
    /// Rend `true` si l'événement appartient à cette surface (y compris un
    /// retour périmé, consommé sans toast ni son tardif).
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
        // Un modèle non installé reste sélectionnable : son état est peint
        // sous le champ fermé, sans ouvrir le menu.
        let mention = mention_installation(modele.as_ref());
        // Visibilité figée par l'état d'ouverture, jamais par le contenu
        // courant de l'entrée : effacer le texte ne referme pas l'éditeur.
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
        // Sonde de surface : le harnais `check-gpui-voice-panel-flow.py`
        // attend `voice-form` dans le layout, pas seulement l'id GPUI.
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
                        format!("← {}", t("tts.back").to_string()),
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
                // Sonde de l'id réellement ouvert : l'oracle galerie vérifie
                // la carte cliquée sans dépendre du modèle par défaut ni du
                // contenu du catalogue.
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
            body = body.child(self.caption(t("gpui.ui.loading")));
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
            // Le champ montre le modèle **sélectionné**, pas le mot « Modèle » :
            // le libellé fixe est porté par la légende au-dessus.
            let libelle_modele = modele
                .as_ref()
                .map(|modele| {
                    format!(
                        "{} — {:.1} Go",
                        super::boards::tts_model_label(&modele.id),
                        modele.size_mb as f64 / 1000.
                    )
                })
                .unwrap_or_else(|| t("gpui.ui.loading").to_string());
            let choix_modele = self.panel_select(
                    "voice-model",
                    libelle_modele,
                    choix,
                    // « Higgs Audio v3 — 4.8 Go » tient entier à 280 px : le
                    // champ ne doit pas troquer la taille contre une ellipse.
                    196.,
                    "voice-model",
                    "voice-model-label",
                    cx,
                );
            // Sonde du modèle **sélectionné** pour la galerie : la clé porte
            // l'id, ce qui prouve que la carte cliquée a transmis le bon id
            // sans lire un texte peint.
            body = body.child(self.caption(t("tts.model"))).child(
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
            // Ligne d'état dédiée : le libellé du champ n'a que 110 px, la
            // mention ne doit jamais y être tronquée ni dépendre de son
            // ouverture. La sélection d'un non installé reste possible.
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
            // Installation du modèle sélectionné : action pleine largeur,
            // jamais un lien déguisé. Le pourcentage remplace le libellé
            // pendant le téléchargement, comme Tauri.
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

        // Extrait de référence : lecture réelle disponible avant toute
        // génération, sans dépendre d'un modèle installé ni de l'éditeur de
        // transcription. Le lecteur n'est ouvert qu'au clic, jamais au montage.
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
            "chargement" => t("gpui.ui.loading").to_string(),
            "erreur" => t("gpui.ui.voice_reference_retry").to_string(),
            "lecture" => t("gpui.ui.voice_reference_pause").to_string(),
            "pause" => t("gpui.ui.voice_reference_resume").to_string(),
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
        // « Modifier la transcription » reste collé à l'extrait, avant le
        // texte à prononcer ; replié par défaut sur une transcription
        // enregistrée.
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

        // Transcription conditionnelle : un extrait déjà enregistré reste
        // replié (aucun champ ni avertissement ouvert) et part tel quel dans
        // `tts-generate`. Le champ n'est peint avant le texte que s'il
        // manquait à l'ouverture ou sur un choix explicite de correction.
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
                        // + 4 px internes de la zone `xsmall` = 8 px de texte.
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

        // Accès secondaire déplacé dans la carte de l'extrait : il précède
        // toujours le texte à prononcer.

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
        // Même gabarit qu'« Installer le modèle ». Désactivé (raison de
        // blocage ou génération en cours), variante calme : ni survol, ni
        // clic, ni curseur pointeur ; le libellé reste centré.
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
        // Un seul avertissement : les libellés déjà peints dans le corps
        // (mention sous le champ, transcription visible, bandeau moteur,
        // progression, libellé du texte) ne sont pas répétés en pied.
        if let Some(raison) = raison_pied(
            raison,
            mention,
            montrer_transcription,
            pret && moteur.is_none(),
            self.voice_panel.progression.is_some(),
        ) {
            if pret {
                body = body.child(
                    self.caption(t(raison))
                        .child(self.record_bounds("voice-reason")),
                );
            }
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
                                    UiAction::LocalPreview(resultat.chemin.clone()),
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

        // `with_scrollbar` rend un `Stateful<Div>` : la signature publique est
        // `AnyElement`, la conversion est donc explicite.
        self.with_scrollbar("voice-form", ScrollbarAxis::Vertical, body)
            .into_any_element()
    }
}

/// Traduit les champs purs en objet JSON pour `Action::Native`.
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

/// Inventaire autoritaire de `inference_status` : `tts` doit être un tableau
/// et `tts_engine` doit être présent (chaîne ou `null`). Un `tts_engine: null`
/// explicite signifie « détection échouée », pas « garder l'ancien chemin ».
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

/// Tests du pont JSON. Ils s'exécuteront avec le module, quand la tranche de
/// branchement l'aura déclaré ; la section pure ci-dessus est, elle, déjà
/// vérifiable par `build-scripts/check-gpui-voice-panel.py`.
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
