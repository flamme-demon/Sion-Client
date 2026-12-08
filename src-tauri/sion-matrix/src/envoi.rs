//! Contenus envoyés — construits À L'IDENTIQUE du moteur JS
//! (`matrixService.ts`, `utils/mentions.ts`), pour qu'une instance sur l'un ou
//! l'autre moteur lise la même chose. Pur : l'adaptateur (`coeur.rs`) envoie
//! par matrix-sdk, qui chiffre d'office dans un salon chiffré.
//!
//! Différences VOULUES avec le moteur JS :
//! - une édition part chiffrée dans un salon chiffré ; le JS l'envoyait en
//!   clair (requête REST brute, contournant son SDK) ;
//! - un fichier ou un GIF est chiffré dans un salon chiffré (`file` au lieu de
//!   `url`) ; le JS le téléversait en clair.
use serde_json::{json, Map, Value};

/// Un membre rejoint, pour les mentions.
pub(crate) struct Membre {
    pub id: String,
    pub nom: String,
}

/// `parseMentions` : `formatted_body` avec liens matrix.to, et les
/// identifiants pour `m.mentions` (MSC3952). `None` sans mention.
pub(crate) fn mentions(corps: &str, membres: &[Membre]) -> Option<(String, Vec<String>)> {
    if !corps.contains('@') || membres.is_empty() {
        return None;
    }
    // Le nom le plus long d'abord (« @John Doe » avant « @John ») ; longueur
    // en UTF-16 et tri stable, comme en JS.
    let mut tries: Vec<&Membre> = membres.iter().filter(|m| !m.nom.is_empty() && !m.id.is_empty()).collect();
    tries.sort_by_key(|m| std::cmp::Reverse(m.nom.encode_utf16().count()));

    let mot = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
    let mut pris = vec![false; corps.len()];
    let mut touches: Vec<(usize, usize, &Membre)> = Vec::new();
    for membre in tries {
        let aiguille = format!("@{}", membre.nom);
        let mut depuis = 0;
        while let Some(pos) = corps[depuis..].find(&aiguille) {
            let debut = depuis + pos;
            let fin = debut + aiguille.len();
            depuis = debut + 1; // « @ » tient sur un octet
            if pris[debut..fin].iter().any(|&p| p) {
                continue;
            }
            // Ni collé à un mot avant (« email@picsou »), ni prolongé après (« @picsouz »).
            if mot(corps[..debut].chars().next_back()) || mot(corps[fin..].chars().next()) {
                continue;
            }
            touches.push((debut, fin, membre));
            pris[debut..fin].iter_mut().for_each(|p| *p = true);
        }
    }
    if touches.is_empty() {
        return None;
    }
    touches.sort_by_key(|t| t.0);
    let texte = |s: &str| echapper(s).replace('\n', "<br>");
    let mut html = String::new();
    let mut curseur = 0;
    let mut ids: Vec<String> = Vec::new();
    for (debut, fin, membre) in touches {
        html.push_str(&texte(&corps[curseur..debut]));
        html.push_str(&format!(
            "<a href=\"https://matrix.to/#/{}\">{}</a>",
            encoder_composant(&membre.id),
            echapper(&membre.nom)
        ));
        if !ids.contains(&membre.id) {
            ids.push(membre.id.clone());
        }
        curseur = fin;
    }
    html.push_str(&texte(&corps[curseur..]));
    Some((html, ids))
}

fn echapper(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

/// `encodeURIComponent`.
fn encoder_composant(s: &str) -> String {
    let mut sortie = String::new();
    for octet in s.bytes() {
        if octet.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&octet) {
            sortie.push(octet as char);
        } else {
            sortie.push_str(&format!("%{octet:02X}"));
        }
    }
    sortie
}

fn avec_mentions(mut contenu: Map<String, Value>, corps: &str, membres: &[Membre]) -> Value {
    if let Some((html, ids)) = mentions(corps, membres) {
        contenu.insert("format".into(), "org.matrix.custom.html".into());
        contenu.insert("formatted_body".into(), html.into());
        contenu.insert("m.mentions".into(), json!({ "user_ids": ids }));
    }
    Value::Object(contenu)
}

/// `sendTextMessage`.
pub(crate) fn texte(corps: &str, membres: &[Membre]) -> Value {
    let mut c = Map::new();
    c.insert("msgtype".into(), "m.text".into());
    c.insert("body".into(), corps.into());
    avec_mentions(c, corps, membres)
}

/// `sendReply` (sans citation de repli dans le corps, comme le JS).
pub(crate) fn reponse(cible: &str, corps: &str, membres: &[Membre]) -> Value {
    let mut c = Map::new();
    c.insert("msgtype".into(), "m.text".into());
    c.insert("body".into(), corps.into());
    c.insert("m.relates_to".into(), json!({ "m.in_reply_to": { "event_id": cible } }));
    avec_mentions(c, corps, membres)
}

/// Réponse dans un fil (`m.thread`). `repli` : la cible n'est que le dernier
/// message du fil, citée pour les clients sans fils (`is_falling_back`), et
/// non une vraie réponse.
pub(crate) fn reponse_fil(racine: &str, cible: &str, corps: &str, repli: bool, aussi: bool, membres: &[Membre]) -> Value {
    let mut c = Map::new();
    c.insert("msgtype".into(), "m.text".into());
    c.insert("body".into(), corps.into());
    lier_au_fil(&mut c, racine, cible, repli, aussi);
    avec_mentions(c, corps, membres)
}

/// Marqueur Sion d'une réponse de fil « envoyée aussi dans le salon » : les
/// clients Sion en affichage « Fils à part » la montrent aussi dans le salon,
/// les autres l'ignorent et la gardent dans le fil, sans doublon.
pub(crate) const AUSSI_DANS_LE_SALON: &str = "com.sion.thread.also_in_room";

/// Relation `m.thread` d'un message (texte ou média) vers le fil `racine`.
pub(crate) fn lier_au_fil(contenu: &mut Map<String, Value>, racine: &str, cible: &str, repli: bool, aussi: bool) {
    contenu.insert(
        "m.relates_to".into(),
        json!({
            "rel_type": "m.thread",
            "event_id": racine,
            "is_falling_back": repli,
            "m.in_reply_to": { "event_id": cible }
        }),
    );
    if aussi {
        contenu.insert(AUSSI_DANS_LE_SALON.into(), true.into());
    }
}

/// Change the text or caption without discarding media, keys or custom metadata.
pub(crate) fn edition(cible: &str, texte: &str, origine: &Value) -> Result<Value, String> {
    let mut nouveau = origine.as_object().cloned().ok_or("Message original indisponible")?;
    let type_ = origine.get("msgtype").and_then(Value::as_str).filter(|s| !s.is_empty())
        .ok_or("Message original indisponible ou indéchiffrable")?;
    if origine.pointer("/m.relates_to/rel_type").and_then(Value::as_str) == Some("m.replace") {
        return Err("L'édition doit viser le message d'origine".into());
    }
    if matches!(type_, "m.image" | "m.video" | "m.audio" | "m.file") {
        if ![origine.get("url"), origine.pointer("/file/url")].into_iter()
            .flatten().any(|v| v.as_str().is_some_and(|s| !s.is_empty())) {
            return Err("Le média du message original est indisponible".into());
        }
        // A caption needs a separate filename, including older captionless uploads.
        if !nouveau.get("filename").and_then(Value::as_str).is_some_and(|s| !s.is_empty()) {
            nouveau.insert("filename".into(), origine.get("body").cloned().unwrap_or_else(|| "fichier".into()));
        }
    }
    for cle in ["format", "formatted_body", "m.mentions", "m.new_content", "m.relates_to"] {
        nouveau.remove(cle);
    }
    nouveau.insert("body".into(), texte.into());
    let mut contenu = nouveau.clone();
    contenu.insert("body".into(), format!("* {texte}").into());
    contenu.insert("m.new_content".into(), Value::Object(nouveau));
    contenu.insert("m.relates_to".into(), json!({ "rel_type": "m.replace", "event_id": cible }));
    Ok(Value::Object(contenu))
}

/// `sendReaction` (type `m.reaction`).
pub(crate) fn reaction(cible: &str, cle: &str) -> Value {
    json!({ "m.relates_to": { "rel_type": "m.annotation", "event_id": cible, "key": cle } })
}

/// `sendPoke`.
pub(crate) fn poke() -> Value {
    json!({ "msgtype": "m.poke", "body": "👉 Poke!" })
}

/// `createPoll` (type `m.poll.start`). `fin` : échéance Sion en ms, gardée
/// seulement si elle est dans le futur.
pub(crate) fn sondage(question: &str, options: &[String], secret: bool, max: u32, fin: Option<i64>, maintenant: i64) -> Value {
    let reponses: Vec<Value> = options.iter().enumerate().map(|(i, t)| json!({ "id": i.to_string(), "m.text": t })).collect();
    let repli = std::iter::once(question.to_owned())
        .chain(options.iter().enumerate().map(|(i, o)| format!("{}. {o}", i + 1)))
        .collect::<Vec<_>>()
        .join("\n");
    let mut c = json!({
        "m.poll.start": {
            "question": { "m.text": question },
            "kind": if secret { "m.poll.undisclosed" } else { "m.poll.disclosed" },
            "max_selections": max,
            "answers": reponses,
        },
        "m.text": repli,
    });
    if let Some(fin) = fin.filter(|&f| f > maintenant) {
        c["app.sion.poll_ends_ts"] = fin.into();
    }
    c
}

/// `votePoll` (type `m.poll.response`) ; une liste vide retire le vote.
pub(crate) fn vote(sondage: &str, reponses: &[String]) -> Value {
    json!({
        "m.poll.response": { "answers": reponses },
        "m.relates_to": { "rel_type": "m.reference", "event_id": sondage },
    })
}

/// `endPoll` (type `m.poll.end`).
pub(crate) fn fin_sondage(sondage: &str) -> Value {
    json!({
        "m.poll.end": {},
        "m.text": "Sondage terminé",
        "m.relates_to": { "rel_type": "m.reference", "event_id": sondage },
    })
}

/// `pinMessage` : épingle, ou désépingle s'il l'était déjà.
pub(crate) fn epinglage(actuels: &[String], cible: &str) -> Value {
    let mut epingles: Vec<&str> = actuels.iter().map(String::as_str).filter(|e| *e != cible).collect();
    if epingles.len() == actuels.len() {
        epingles.push(cible);
    }
    json!({ "pinned": epingles })
}

/// Où se trouve le fichier téléversé.
pub(crate) enum Televerse {
    /// Salon en clair : `url`.
    Clair(String),
    /// Salon chiffré : `file` (EncryptedFile).
    Chiffre(Value),
}

/// Dimensions, durée et légende du média envoyé.
#[derive(Clone, Debug, Default)]
pub struct InfosMedia {
    pub largeur: Option<u32>,
    pub hauteur: Option<u32>,
    pub duree_ms: Option<u64>,
    pub legende: Option<String>,
    pub miniature: Option<MiniatureMedia>,
}

/// Image extraite côté expéditeur, indépendante du fichier vidéo.
#[derive(Clone, Debug)]
pub struct MiniatureMedia {
    pub octets: Vec<u8>,
    pub largeur: u32,
    pub hauteur: u32,
}

/// Le chiffrement de la miniature suit celui du fichier principal.
pub(crate) fn avec_miniature(contenu: &mut Value, source: Televerse, miniature: &MiniatureMedia) {
    let info = &mut contenu["info"];
    match source {
        Televerse::Clair(url) => info["thumbnail_url"] = url.into(),
        Televerse::Chiffre(fichier) => info["thumbnail_file"] = fichier,
    }
    info["thumbnail_info"] = json!({
        "mimetype": "image/jpeg", "size": miniature.octets.len(),
        "w": miniature.largeur, "h": miniature.hauteur,
    });
}

/// `sendFileMessage` / `sendImageUrl`.
pub(crate) fn fichier(corps: &str, mime: &str, taille: u64, source: Televerse, infos: &InfosMedia) -> Value {
    let msgtype = match mime.split('/').next() {
        Some("image") => "m.image",
        Some("video") => "m.video",
        Some("audio") => "m.audio",
        _ => "m.file",
    };
    let mut info = json!({ "mimetype": mime, "size": taille });
    if let (Some(l), Some(h)) = (infos.largeur.filter(|&l| l > 0), infos.hauteur.filter(|&h| h > 0)) {
        info["w"] = l.into();
        info["h"] = h.into();
    }
    if let Some(d) = infos.duree_ms.filter(|&d| d > 0) {
        info["duration"] = d.into();
    }
    let mut c = json!({ "msgtype": msgtype, "body": corps, "info": info });
    if let Some(legende) = infos.legende.as_deref().filter(|texte| !texte.trim().is_empty()) {
        c["filename"] = corps.into();
        c["body"] = legende.into();
    }
    match source {
        Televerse::Clair(url) => c["url"] = url.into(),
        Televerse::Chiffre(fichier) => c["file"] = fichier,
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    fn membres() -> Vec<Membre> {
        [("@john:hs", "John"), ("@johndoe:hs", "John Doe"), ("@greg:hs", "Grégory D")]
            .into_iter()
            .map(|(id, nom)| Membre { id: id.into(), nom: nom.into() })
            .collect()
    }
    fn ids(corps: &str) -> Vec<String> {
        mentions(corps, &membres()).map(|m| m.1).unwrap_or_default()
    }

    // — mentions : les 6 tests de mentions.test.ts

    #[test]
    fn sans_mention() {
        assert!(mentions("salut tout le monde", &membres()).is_none());
        assert!(ids("email@picsou.fr").is_empty());
    }

    #[test]
    fn mention_en_lien_matrix_to() {
        let (html, ids) = mentions("salut @John !", &membres()).unwrap();
        assert_eq!(ids, ["@john:hs"]);
        assert!(html.contains("href=\"https://matrix.to/#/%40john%3Ahs\""));
        assert!(html.contains(">John</a>"));
    }

    #[test]
    fn le_nom_le_plus_long_gagne() {
        assert_eq!(ids("cc @John Doe"), ["@johndoe:hs"]);
    }

    #[test]
    fn unicode_et_faux_positifs_colles() {
        assert_eq!(ids("yo @Grégory D"), ["@greg:hs"]);
        assert!(ids("yo @Johnz").is_empty());
    }

    #[test]
    fn echappe_le_html_et_les_sauts_de_ligne() {
        let (html, _) = mentions("<b>x</b>\n@John", &membres()).unwrap();
        assert!(html.contains("&lt;b&gt;x&lt;/b&gt;<br>"));
    }

    #[test]
    fn plusieurs_membres_chacun_une_fois() {
        let mut v = ids("@John et @John Doe et @John");
        v.sort();
        assert_eq!(v, ["@john:hs", "@johndoe:hs"]);
    }

    #[test]
    fn html_complet_identique_au_js() {
        // Sortie de parseMentions("a @John b", …) côté JS.
        let (html, _) = mentions("a @John b", &membres()).unwrap();
        assert_eq!(html, "a <a href=\"https://matrix.to/#/%40john%3Ahs\">John</a> b");
    }

    // — contenus

    #[test]
    fn texte_simple_ou_mentionne() {
        assert_eq!(texte("salut", &membres()), json!({ "msgtype": "m.text", "body": "salut" }));
        let c = texte("salut @John", &membres());
        assert_eq!(c["format"], "org.matrix.custom.html");
        assert_eq!(c["m.mentions"], json!({ "user_ids": ["@john:hs"] }));
    }

    #[test]
    fn reponse_et_edition() {
        let r = reponse("$a", "ok", &[]);
        assert_eq!(r, json!({ "msgtype": "m.text", "body": "ok", "m.relates_to": { "m.in_reply_to": { "event_id": "$a" } } }));
        let e = edition("$a", "corrigé", &texte("original", &[])).unwrap();
        assert_eq!(e["body"], "* corrigé");
        assert_eq!(e["m.new_content"], json!({ "msgtype": "m.text", "body": "corrigé" }));
        assert_eq!(e["m.relates_to"], json!({ "rel_type": "m.replace", "event_id": "$a" }));
    }

    #[test]
    fn reponse_dans_un_fil() {
        let r = reponse_fil("$racine", "$lou", "ok", false, false, &[]);
        assert!(r.get(AUSSI_DANS_LE_SALON).is_none());
        assert_eq!(
            r["m.relates_to"],
            json!({ "rel_type": "m.thread", "event_id": "$racine", "is_falling_back": false,
                    "m.in_reply_to": { "event_id": "$lou" } })
        );
        assert_eq!((r["msgtype"].as_str(), r["body"].as_str()), (Some("m.text"), Some("ok")));
        let suite = reponse_fil("$racine", "$dernier", "suite", true, true, &[]);
        assert_eq!(suite["m.relates_to"]["is_falling_back"], true);
        assert_eq!(suite[AUSSI_DANS_LE_SALON], true);
        let mention = reponse_fil("$racine", "$lou", "salut @John", false, false, &membres());
        assert_eq!(mention["m.mentions"], json!({ "user_ids": ["@john:hs"] }));
        assert_eq!(mention["m.relates_to"]["rel_type"], "m.thread");
    }

    #[test]
    fn caption_edits_keep_all_media_sources_and_metadata() {
        for type_ in ["m.image", "m.video", "m.audio", "m.file"] {
            for encrypted in [false, true] {
                let mut original = json!({
                    "msgtype": type_, "body": "photo.png", "info": { "mimetype": "image/png", "size": 42, "w": 640, "h": 480, "thumbnail_url": "mxc://hs/thumb" },
                    "format": "org.matrix.custom.html", "formatted_body": "<b>old</b>",
                    "m.mentions": { "user_ids": ["@old:hs"] }, "com.sion.test": { "keep": true }
                });
                let source = if encrypted { "file" } else { "url" };
                original[source] = if encrypted { json!({ "url": "mxc://hs/photo", "key": { "k": "secret" }, "iv": "iv", "hashes": { "sha256": "hash" }, "v": "v2" }) } else { "mxc://hs/photo".into() };
                let edit = edition("$photo", "Quel fumier ce chat !", &original).unwrap();
                for content in [&edit, &edit["m.new_content"]] {
                    assert_eq!(content["msgtype"], type_);
                    assert_eq!(content[source], original[source]);
                    assert_eq!(content["info"], original["info"]);
                    assert_eq!(content["filename"], "photo.png");
                    assert_eq!(content["com.sion.test"], original["com.sion.test"]);
                    assert!(content.get("formatted_body").is_none());
                    assert!(content.get("m.mentions").is_none());
                }
                assert_eq!(edit["m.new_content"]["body"], "Quel fumier ce chat !");
                assert!(original.get("filename").is_none());
            }
        }
    }

    #[test]
    fn unreadable_originals_cannot_be_replaced_with_plain_text() {
        for original in [Value::Null, json!({}), json!({ "msgtype": "m.image", "body": "photo" })] {
            assert!(edition("$photo", "caption", &original).is_err());
        }
    }

    #[test]
    fn sondage_comme_le_js() {
        let options = vec!["Oui".to_owned(), "Non".to_owned()];
        let c = sondage("On y va ?", &options, false, 1, Some(2_000), 1_000);
        assert_eq!(c["m.text"], "On y va ?\n1. Oui\n2. Non");
        assert_eq!(c["m.poll.start"]["kind"], "m.poll.disclosed");
        assert_eq!(c["m.poll.start"]["answers"][1], json!({ "id": "1", "m.text": "Non" }));
        assert_eq!(c["app.sion.poll_ends_ts"], 2_000);
        // Échéance passée : ignorée.
        assert!(sondage("q", &options, true, 2, Some(500), 1_000).get("app.sion.poll_ends_ts").is_none());
        assert_eq!(vote("$s", &["0".into()])["m.relates_to"]["rel_type"], "m.reference");
        assert_eq!(fin_sondage("$s")["m.text"], "Sondage terminé");
    }

    #[test]
    fn epinglage_bascule() {
        let actuels = vec!["$a".to_owned(), "$b".to_owned()];
        assert_eq!(epinglage(&actuels, "$c"), json!({ "pinned": ["$a", "$b", "$c"] }));
        assert_eq!(epinglage(&actuels, "$a"), json!({ "pinned": ["$b"] }));
    }

    #[test]
    fn fichier_clair_ou_chiffre() {
        let c = fichier("son.mp3", "audio/mpeg", 42, Televerse::Clair("mxc://hs/a".into()), &InfosMedia::default());
        assert_eq!(c, json!({ "msgtype": "m.audio", "body": "son.mp3", "url": "mxc://hs/a", "info": { "mimetype": "audio/mpeg", "size": 42 } }));
        let infos = InfosMedia { largeur: Some(640), hauteur: Some(360), duree_ms: Some(1_500), ..Default::default() };
        let v = fichier("v.webm", "video/webm", 9, Televerse::Chiffre(json!({ "url": "mxc://hs/c" })), &infos);
        assert_eq!((v["msgtype"].as_str(), v["file"]["url"].as_str()), (Some("m.video"), Some("mxc://hs/c")));
        assert_eq!(v["info"], json!({ "mimetype": "video/webm", "size": 9, "w": 640, "h": 360, "duration": 1_500 }));
        assert!(v.get("url").is_none());
        assert_eq!(fichier("x", "application/pdf", 1, Televerse::Clair("mxc://hs/x".into()), &InfosMedia::default())["msgtype"], "m.file");
    }

    #[test]
    fn miniature_video_claire_et_chiffree_garde_les_sources_separees() {
        let miniature = MiniatureMedia { octets: vec![255, 216, 255], largeur: 480, hauteur: 270 };
        let infos = InfosMedia::default();
        let mut clair = fichier("clip.webm", "video/webm", 19_749_104, Televerse::Clair("mxc://hs/video".into()), &infos);
        avec_miniature(&mut clair, Televerse::Clair("mxc://hs/jpeg".into()), &miniature);
        assert_eq!(clair["url"], "mxc://hs/video");
        assert_eq!(clair["info"]["thumbnail_url"], "mxc://hs/jpeg");
        assert_eq!(clair["info"]["thumbnail_info"], json!({"mimetype": "image/jpeg", "size": 3, "w": 480, "h": 270}));
        let video = json!({"url": "mxc://hs/video-chiffre", "key": {"k": "cle-video"}});
        let jpeg = json!({"url": "mxc://hs/jpeg-chiffre", "key": {"k": "cle-jpeg"}});
        let mut chiffre = fichier("clip.webm", "video/webm", 19_749_104, Televerse::Chiffre(video.clone()), &infos);
        avec_miniature(&mut chiffre, Televerse::Chiffre(jpeg.clone()), &miniature);
        assert_eq!(chiffre["file"], video);
        assert_eq!(chiffre["info"]["thumbnail_file"], jpeg);
        assert!(chiffre.get("url").is_none());
        assert!(chiffre["info"].get("thumbnail_url").is_none());
    }

    #[test]
    fn legende_d_image_claire_et_chiffree_dans_le_meme_evenement() {
        let infos = InfosMedia { legende: Some("Pour avoir la bêta !".into()), ..Default::default() };
        for source in [Televerse::Clair("mxc://hs/photo".into()), Televerse::Chiffre(json!({"url": "mxc://hs/photo"}))] {
            let contenu = fichier("photo.png", "image/png", 42, source, &infos);
            assert_eq!(contenu["filename"], "photo.png");
            assert_eq!(contenu["body"], "Pour avoir la bêta !");
            assert_eq!(contenu["msgtype"], "m.image");
            assert!(contenu.get("url").is_some() || contenu.get("file").is_some());
        }
    }
}
