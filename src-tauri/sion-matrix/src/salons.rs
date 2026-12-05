//! Classement d'un salon — port de `mapRoomToChannel`
//! (src/stores/useMatrixStore.ts). Pur : l'adaptateur (`synchro.rs`) lit le
//! salon matrix-sdk, ce module décide. Chaque règle a son test.
use std::collections::HashMap;

use serde::Serialize;
use serde_json::Value;

use crate::appels::{self, EvenementAppel, EvenementTemoin, UtilisateurVocal};

/// `type` de `m.room.create` d'un salon de session de transcription.
pub(crate) const TYPE_SALON_TRANSCRIPTION: &str = "com.sion.transcript";

/// Miroir de `Channel` (src/types/matrix.ts) : l'interface le consomme tel
/// quel.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Salon {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub topic: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    pub has_voice: bool,
    pub voice_users: Vec<UtilisateurVocal>,
    pub created_at: i64,
    pub last_activity: i64,
    #[serde(rename = "isDM")]
    pub is_dm: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dm_user_id: Option<String>,
    /// Avatar du correspondant d'un MP, résolu depuis le profil **local**
    /// (aucune requête réseau) et absent du JSON Tauri : la coquille native
    /// s'en sert pour peindre la pastille, l'interface React garde son propre
    /// cache.
    #[serde(skip)]
    pub dm_avatar_url: Option<String>,
    pub is_soundboard: bool,
    pub is_space: bool,
    pub space_children: Vec<String>,
    pub common_room_ids: Vec<String>,
    pub membership: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub board_room_id: Option<String>,
    /// Salon de session de transcription (`m.room.create.type ==
    /// com.sion.transcript`) : privé, jamais listé, compté ni notifié.
    pub is_transcript: bool,
    /// Salon vocal d'origine d'un salon de transcription.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transcript_parent: Option<String>,
    /// Demandes d'accès en attente (`knock`), comptées seulement si je peux
    /// y répondre : 0 pour un simple membre.
    #[serde(skip_serializing_if = "est_zero")]
    pub knock_requests: u32,
    /// Auteur d'une invitation en attente (nom affiché, sinon identifiant),
    /// pour « Camille t'invite à rejoindre… ». Absent hors invitation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub invited_by: Option<String>,
}

fn est_zero(n: &u32) -> bool {
    *n == 0
}

/// Ce que l'adaptateur a lu d'un salon.
#[derive(Clone, Debug, Default)]
pub(crate) struct EntreesSalon {
    pub id: String,
    /// Nom calculé (nom, alias, héros) ; vide si le salon n'en a aucun.
    pub nom: String,
    pub sujet: Option<String>,
    /// URL http de l'avatar, déjà convertie depuis le mxc.
    pub icone: Option<String>,
    /// `type` du contenu de `m.room.create`.
    pub type_creation: String,
    pub enfants_espace: Vec<String>,
    pub salons_communs: Vec<String>,
    pub adhesion: String,
    pub bibliotheque_espace: Option<String>,
    /// `type` de l'état personnalisé `m.room.type` — celui que Sion pose sur
    /// ses salons vocaux (`m.voice_channel`).
    pub type_personnalise: String,
    /// Présence d'un état `org.matrix.msc3401.call`.
    pub a_evenement_appel: bool,
    pub membres_appel: Vec<EvenementAppel>,
    /// Témoins de départ déjà restreints aux membres rejoints du salon.
    pub temoins: Vec<EvenementTemoin>,
    pub alias: Option<String>,
    pub cree_a: i64,
    pub derniere_activite: i64,
    /// Correspondants de ce salon d'après `m.direct`.
    pub cibles_directes: Vec<String>,
    pub moi: String,
    /// Membres ayant rejoint (`join`).
    pub membres_joints: Vec<String>,
    /// Tous les membres connus, avec « encore là » (`join` ou `invite`).
    pub membres_historiques: Vec<(String, bool)>,
    /// Nom affiché et avatar http par utilisateur, pour les participants
    /// vocaux.
    pub profils: HashMap<String, (Option<String>, Option<String>)>,
    /// Salon vocal parent d'un salon de transcription (vide si le serveur n'a
    /// conservé ni la clé de `m.room.create` ni l'état de repli).
    pub transcript_parent: Option<String>,
    /// Demandes d'accès auxquelles je peux répondre (droit d'inviter).
    pub demandes_acces: u32,
    /// Qui m'a invité, lu dans l'état de l'invitation.
    pub invite_par: Option<String>,
}

/// Lit le contenu de `m.room.create`. `None` = salon ordinaire ;
/// `Some(parent)` = salon de session de transcription, le parent venant de la
/// clé non standard `com.sion.transcript` (chaîne vide si elle manque :
/// l'appelant retombe alors sur l'état `com.sion.transcript.parent`).
pub(crate) fn est_salon_transcription(create_content: &Value) -> Option<String> {
    if create_content.get("type").and_then(Value::as_str) != Some(TYPE_SALON_TRANSCRIPTION) {
        return None;
    }
    Some(
        create_content
            .get(TYPE_SALON_TRANSCRIPTION)
            .and_then(|v| v.get("parent"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
    )
}

/// Règle « vocal » du moteur JS, à l'identique.
fn est_vocal(e: &EntreesSalon) -> bool {
    let sujet = e.sujet.as_deref().unwrap_or("").to_lowercase();
    e.type_creation.contains("voice")
        || e.type_personnalise.contains("voice")
        || sujet.contains("voice")
        || e.type_creation == "org.matrix.msc3417.call"
        || e.membres_appel.iter().any(appels::a_contenu_appel)
        || e.a_evenement_appel
}

/// Règle « MP » et correspondant : `m.direct`, sinon un salon à deux sans
/// type, sinon un MP orphelin (le correspondant est parti, il ne reste que
/// moi, et le salon n'a jamais compté plus de deux membres).
fn conversation_privee(e: &EntreesSalon) -> Option<String> {
    let mut directes = e.cibles_directes.clone();
    directes.sort();
    if let Some(cible) = directes.into_iter().next() {
        return Some(cible);
    }
    let sans_type = e.type_creation.is_empty() && e.type_personnalise.is_empty();
    if !sans_type {
        return None;
    }
    if e.membres_joints.len() == 2 {
        if let Some(autre) = e.membres_joints.iter().find(|m| **m != e.moi) {
            return Some(autre.clone());
        }
    }
    let encore_la: Vec<&String> = e.membres_historiques.iter().filter(|(_, la)| *la).map(|(m, _)| m).collect();
    if encore_la.len() == 1 && *encore_la[0] == e.moi && e.membres_historiques.len() <= 2 {
        return e.membres_historiques.iter().map(|(m, _)| m).find(|m| **m != e.moi).cloned();
    }
    None
}

pub(crate) fn classer(e: &EntreesSalon, maintenant_serveur: i64) -> Salon {
    let dm = conversation_privee(e);
    let transcription = e.type_creation == TYPE_SALON_TRANSCRIPTION;
    let nom = if !e.nom.is_empty() {
        e.nom.clone()
    } else {
        e.alias.clone().unwrap_or_else(|| e.id.clone())
    };
    Salon {
        id: e.id.clone(),
        name: nom,
        topic: e.sujet.clone().filter(|s| !s.is_empty()),
        icon: e.icone.clone(),
        has_voice: !transcription && e.type_creation != "m.space" && est_vocal(e),
        voice_users: appels::participants(&e.membres_appel, &e.temoins, maintenant_serveur, |_| true, |id| {
            e.profils.get(id).cloned().unwrap_or((None, None))
        }),
        created_at: e.cree_a,
        last_activity: e.derniere_activite,
        is_dm: !transcription && e.type_creation != "m.space" && dm.is_some(),
        dm_user_id: dm,
        dm_avatar_url: None,
        // Masqués de la barre latérale : on y accède par le panneau dédié.
        is_soundboard: e.alias.as_deref().is_some_and(|a| a.starts_with("#soundboard:"))
            || e.type_personnalise == "com.sion.board",
        is_space: e.type_creation == "m.space",
        space_children: e.enfants_espace.clone(),
        common_room_ids: e.salons_communs.clone(),
        membership: e.adhesion.clone(),
        board_room_id: e.bibliotheque_espace.clone(),
        is_transcript: transcription,
        transcript_parent: if transcription {
            e.transcript_parent.clone().filter(|parent| !parent.is_empty())
        } else {
            None
        },
        knock_requests: e.demandes_acces,
        invited_by: if e.adhesion == "invite" {
            e.invite_par.clone().filter(|nom| !nom.is_empty())
        } else {
            None
        },
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn base() -> EntreesSalon {
        EntreesSalon {
            id: "!salon:hs".into(),
            nom: "Général".into(),
            moi: "@moi:hs".into(),
            membres_joints: vec!["@moi:hs".into(), "@a:hs".into(), "@b:hs".into()],
            membres_historiques: vec![("@moi:hs".into(), true), ("@a:hs".into(), true), ("@b:hs".into(), true)],
            ..Default::default()
        }
    }

    #[test]
    fn les_grands_salons_publics_se_classent_sans_materialiser_tous_les_profils() {
        let mut complet = base();
        complet.membres_joints = (0..1512).map(|i| format!("@membre{i}:local")).collect();
        complet.membres_historiques = complet.membres_joints.iter().map(|id| (id.clone(), true)).collect();
        let mut leger = complet.clone();
        leger.membres_joints.clear();
        leger.membres_historiques.clear();
        assert_eq!(classer(&complet, 1000), classer(&leger, 1000));
        complet.cibles_directes = vec!["@direct:local".into()];
        leger.cibles_directes = complet.cibles_directes.clone();
        assert_eq!(classer(&complet, 1000), classer(&leger, 1000));
    }

    #[test]
    fn espace_et_bibliotheque_ne_sont_pas_des_conversations() {
        let e = EntreesSalon { id: "!e:hs".into(), type_creation: "m.space".into(),
            sujet: Some("voice".into()), enfants_espace: vec!["!commun:hs".into()],
            salons_communs: vec!["!commun:hs".into()], bibliotheque_espace: Some("!board:hs".into()), adhesion: "invite".into(), ..Default::default() };
        let s = classer(&e, 0);
        assert!(s.is_space); assert!(!s.is_dm); assert!(!s.has_voice);
        assert_eq!(s.board_room_id.as_deref(), Some("!board:hs"));
        assert_eq!(s.membership, "invite"); assert_eq!(s.common_room_ids, vec!["!commun:hs"]);
        assert_eq!(s.invited_by, None);
        let b = classer(&EntreesSalon { type_personnalise: "com.sion.board".into(), ..Default::default() }, 0);
        assert!(b.is_soundboard); assert!(!b.is_dm);
    }

    #[test]
    fn salon_texte_ordinaire() {
        let s = classer(&base(), 0);
        assert!(!s.has_voice && !s.is_dm && !s.is_soundboard);
        assert_eq!(s.name, "Général");
    }

    #[test]
    fn vocal_par_type_personnalise_meme_sujet_modifie() {
        // La raison du choix de la synchro classique : le sujet peut changer,
        // `m.room.type` reste.
        let e = EntreesSalon { type_personnalise: "m.voice_channel".into(), sujet: Some("Salon des potes".into()), ..base() };
        assert!(classer(&e, 0).has_voice);
    }

    #[test]
    fn vocal_par_sujet_type_de_creation_ou_evenement_d_appel() {
        assert!(classer(&EntreesSalon { sujet: Some("Voice".into()), ..base() }, 0).has_voice);
        assert!(classer(&EntreesSalon { type_creation: "org.matrix.msc3417.call".into(), ..base() }, 0).has_voice);
        assert!(classer(&EntreesSalon { a_evenement_appel: true, ..base() }, 0).has_voice);
        let appel = EvenementAppel {
            expediteur: "@a:hs".into(),
            cle_etat: "_@a:hs_d_m.call".into(),
            contenu: json!({ "application": "m.call", "device_id": "d" }),
            ts: 1,
        };
        assert!(classer(&EntreesSalon { membres_appel: vec![appel], ..base() }, 0).has_voice);
    }

    #[test]
    fn un_fantome_temoigne_ne_compte_plus_comme_participant() {
        let appel = EvenementAppel {
            expediteur: "@a:hs".into(),
            cle_etat: "_@a:hs_d_m.call".into(),
            contenu: json!({ "application": "m.call", "device_id": "d" }),
            ts: 1,
        };
        let temoin = EvenementTemoin {
            expediteur: "@b:hs".into(),
            cle_etat: appel.cle_etat.clone(),
            contenu: json!({ "user_id": "@a:hs", "device_id": "d", "membership_ts": 1, "left_ts": 2, "reason": "timeout" }),
            ts: 2,
        };
        let salon = classer(&EntreesSalon { membres_appel: vec![appel], temoins: vec![temoin], ..base() }, 10);
        assert!(salon.voice_users.is_empty());
        assert!(salon.has_voice, "le salon reste vocal");
    }

    #[test]
    fn mp_par_m_direct() {
        let e = EntreesSalon { cibles_directes: vec!["@picsou:hs".into()], ..base() };
        let s = classer(&e, 0);
        assert!(s.is_dm);
        assert_eq!(s.dm_user_id.as_deref(), Some("@picsou:hs"));
    }

    #[test]
    fn mp_par_repli_a_deux_sans_type() {
        let e = EntreesSalon {
            membres_joints: vec!["@moi:hs".into(), "@narkow:hs".into()],
            membres_historiques: vec![("@moi:hs".into(), true), ("@narkow:hs".into(), true)],
            ..base()
        };
        assert_eq!(classer(&e, 0).dm_user_id.as_deref(), Some("@narkow:hs"));
        // Un salon vocal à deux n'est pas un MP.
        let vocal = EntreesSalon { type_personnalise: "m.voice_channel".into(), ..e };
        assert!(!classer(&vocal, 0).is_dm);
    }

    #[test]
    fn mp_orphelin_correspondant_parti() {
        let e = EntreesSalon {
            membres_joints: vec!["@moi:hs".into()],
            membres_historiques: vec![("@moi:hs".into(), true), ("@parti:hs".into(), false)],
            ..base()
        };
        assert_eq!(classer(&e, 0).dm_user_id.as_deref(), Some("@parti:hs"));
        // Trois membres dans l'histoire : ce n'était pas un MP.
        let e3 = EntreesSalon {
            membres_joints: vec!["@moi:hs".into()],
            membres_historiques: vec![("@moi:hs".into(), true), ("@a:hs".into(), false), ("@b:hs".into(), false)],
            ..base()
        };
        assert!(!classer(&e3, 0).is_dm);
    }

    #[test]
    fn soundboard_par_alias() {
        let e = EntreesSalon { alias: Some("#soundboard:sionchat.fr".into()), ..base() };
        assert!(classer(&e, 0).is_soundboard);
    }

    #[test]
    fn nom_absent_on_prend_l_alias_puis_l_identifiant() {
        let e = EntreesSalon { nom: String::new(), alias: Some("#general:hs".into()), ..base() };
        assert_eq!(classer(&e, 0).name, "#general:hs");
        let e = EntreesSalon { nom: String::new(), ..base() };
        assert_eq!(classer(&e, 0).name, "!salon:hs");
    }

    #[test]
    fn serialisation_conforme_au_type_channel() {
        let v = serde_json::to_value(classer(&base(), 0)).unwrap();
        for cle in ["id", "name", "hasVoice", "voiceUsers", "createdAt", "lastActivity", "isDM", "isSoundboard"] {
            assert!(v.get(cle).is_some(), "clé {cle} absente : {v}");
        }
    }

    #[test]
    fn salon_transcription_reconnu_par_le_type_de_creation() {
        // Clé non standard de `creation_content` : le parent vient de là.
        let contenu = json!({
            "type": "com.sion.transcript",
            "com.sion.transcript": { "v": 1, "parent": "!vocal:hs", "session": "s1" }
        });
        assert_eq!(est_salon_transcription(&contenu).as_deref(), Some("!vocal:hs"));
        // Type présent, clé absente (serveur qui perd les clés inconnues).
        assert_eq!(
            est_salon_transcription(&json!({ "type": "com.sion.transcript" })).as_deref(),
            Some("")
        );
        // Un espace et un salon ordinaire ne sont pas des transcriptions.
        assert_eq!(est_salon_transcription(&json!({ "type": "m.space" })), None);
        assert_eq!(est_salon_transcription(&json!({})), None);
        assert_eq!(
            est_salon_transcription(&json!({ "type": "com.sion.transcript.session" })),
            None
        );
    }

    #[test]
    fn un_salon_transcription_ne_devient_ni_vocal_ni_mp() {
        // Le sujet et le type personnalisé diraient « vocal » ; le type de
        // création prime. Deux membres sans type ne doivent pas en faire un MP.
        let e = EntreesSalon {
            type_creation: "com.sion.transcript".into(),
            type_personnalise: "m.voice_channel".into(),
            sujet: Some("voice".into()),
            membres_joints: vec!["@moi:hs".into(), "@a:hs".into()],
            membres_historiques: vec![("@moi:hs".into(), true), ("@a:hs".into(), true)],
            transcript_parent: Some("!vocal:hs".into()),
            adhesion: "invite".into(),
            ..base()
        };
        let salon = classer(&e, 0);
        assert!(salon.is_transcript);
        assert_eq!(salon.transcript_parent.as_deref(), Some("!vocal:hs"));
        assert!(!salon.has_voice && !salon.is_dm && !salon.is_space);
        assert_eq!(salon.membership, "invite");
        // Un salon ordinaire ne porte pas les nouveaux champs.
        let ordinaire = classer(&base(), 0);
        assert!(!ordinaire.is_transcript);
        assert_eq!(ordinaire.transcript_parent, None);
    }

    #[test]
    fn l_auteur_d_une_invitation_n_est_garde_que_pour_une_invitation() {
        let invite = EntreesSalon { adhesion: "invite".into(), invite_par: Some("Camille".into()), ..base() };
        assert_eq!(classer(&invite, 0).invited_by.as_deref(), Some("Camille"));
        // Rejoint depuis : l'ancien auteur ne s'affiche plus.
        let rejoint = EntreesSalon { adhesion: "join".into(), ..invite.clone() };
        assert_eq!(classer(&rejoint, 0).invited_by, None);
        let vide = EntreesSalon { invite_par: Some(String::new()), ..invite };
        assert_eq!(classer(&vide, 0).invited_by, None);
    }
}
