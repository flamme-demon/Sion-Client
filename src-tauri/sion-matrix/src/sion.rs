//! Fonctions propres à Sion (tranche T6), partie pure : ports exacts de
//! `soundboardService.ts` (lecture des sons, surcouche des éditions, contenus
//! d'ajout et d'édition), `memeboardService.ts` (lecture et contenu des
//! memes) et des versions de client (`com.sion.client_version`).
use std::collections::HashMap;

use serde::Serialize;
use serde_json::{json, Map, Value};

use crate::messages::EvenementBrut;

/// Espace de noms des métadonnées d'un son (`m.audio`).
pub(crate) const ESPACE_SON: &str = "com.sion.soundboard";
/// Espace de noms d'un meme (`m.video` / `m.image`).
pub(crate) const ESPACE_MEME: &str = "com.sion.meme";
/// Version du client, événement d'état dont la clé est l'utilisateur.
pub(crate) const EVENEMENT_VERSION: &str = "com.sion.client_version";

/// Bornes du gain à l'ENVOI (`SOUND_GAIN_MIN` / `SOUND_GAIN_MAX`) ; à la
/// lecture, le JS tolère jusqu'à 5.
const GAIN_MAX_ENVOI: f64 = 3.0;
const GAIN_MAX_LECTURE: f64 = 5.0;
/// Taille et durée maximales d'un son (`SOUNDBOARD_MAX_FILE_SIZE`,
/// `SOUNDBOARD_MAX_DURATION_MS`).
pub(crate) const TAILLE_MAX_SON: u64 = 1024 * 1024;
pub(crate) const DUREE_MAX_SON_MS: i64 = 20_000;

/// Miroir de `SoundEntry`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Son {
    pub event_id: String,
    pub mxc_url: String,
    pub label: String,
    pub category: String,
    pub emoji: Option<String>,
    pub body: String,
    pub mimetype: String,
    pub size: u64,
    pub duration: Option<i64>,
    pub sender_id: String,
    pub timestamp: i64,
    pub gain: f64,
    pub ref_text: Option<String>,
    pub avatar_url: Option<String>,
    pub kind: &'static str,
    pub tts_model: Option<String>,
}

/// Miroir de `MemeEntry`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Meme {
    pub event_id: String,
    pub mxc_url: String,
    pub apercu_mxc: Option<String>,
    pub label: String,
    pub category: String,
    pub emoji: Option<String>,
    pub gain: f64,
    pub duration_ms: Option<i64>,
    pub largeur: Option<i64>,
    pub hauteur: Option<i64>,
    pub sender_id: String,
    pub timestamp: i64,
}

/// Miroir de `SionMemberVersion`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionMembre {
    pub user_id: String,
    pub version: String,
    pub os: String,
    pub ts: i64,
}

// ── Petits outils calqués sur le JS ─────────────────────────────────────────

/// Chaîne « vraie » au sens JS (présente et non vide).
fn texte(v: Option<&Value>) -> Option<String> {
    v.and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_owned)
}

/// Nombre fini (`typeof x === "number" && Number.isFinite(x)`).
fn nombre(v: Option<&Value>) -> Option<f64> {
    v.and_then(Value::as_f64).filter(|x| x.is_finite())
}

/// `stripExtension` : `/\.[^.]+$/` retiré.
fn sans_extension(nom: &str) -> String {
    match nom.rfind('.') {
        Some(i) if i + 1 < nom.len() => nom[..i].to_owned(),
        _ => nom.to_owned(),
    }
}

/// `normalizeCategory`.
pub(crate) fn categorie(brute: Option<&str>) -> String {
    let nette = brute.unwrap_or("").split('/').map(str::trim).filter(|s| !s.is_empty()).collect::<Vec<_>>().join("/");
    if nette.is_empty() { "Autre".to_owned() } else { nette }
}

/// `clampGain` (valeur non finie → 1).
fn borne_gain(g: f64) -> f64 {
    if g.is_finite() { g.clamp(0.0, GAIN_MAX_ENVOI) } else { 1.0 }
}

/// `label.trim().slice(0, 60)`.
fn etiquette(label: &str) -> String {
    label.trim().chars().take(60).collect()
}

fn est_edition(contenu: &Value) -> bool {
    contenu.pointer("/m.relates_to/rel_type").and_then(Value::as_str) == Some("m.replace")
}

/// Dernière édition de chaque événement (strictement la plus récente, quel
/// qu'en soit l'auteur, comme le JS) : les métadonnées `espace` de son
/// `m.new_content`, s'il en a.
fn dernieres_editions<'a>(evenements: &'a [EvenementBrut], espace: &str) -> HashMap<&'a str, (i64, Option<&'a Value>)> {
    let mut editions: HashMap<&str, (i64, Option<&Value>)> = HashMap::new();
    for ev in evenements {
        if !est_edition(&ev.contenu) {
            continue;
        }
        let Some(cible) = ev.contenu.pointer("/m.relates_to/event_id").and_then(Value::as_str) else { continue };
        let Some(nouveau) = ev.contenu.get("m.new_content") else { continue };
        if editions.get(cible).is_none_or(|(ts, _)| ev.ts > *ts) {
            editions.insert(cible, (ev.ts, nouveau.get(espace)));
        }
    }
    editions
}

// ── Soundboard ──────────────────────────────────────────────────────────────

/// `parseSound`.
fn lire_son(ev: &EvenementBrut) -> Option<Son> {
    if ev.id.is_empty() {
        return None;
    }
    let c = &ev.contenu;
    if c.get("msgtype").and_then(Value::as_str) != Some("m.audio") {
        return None;
    }
    let url = c.get("url").and_then(Value::as_str).filter(|u| u.starts_with("mxc://"))?;
    let meta = c.get(ESPACE_SON).cloned().unwrap_or(Value::Null);
    let corps = texte(c.get("body")).unwrap_or_else(|| "sound".to_owned());
    let gain = nombre(meta.get("gain_pct")).map(|p| p / 100.0).or(nombre(meta.get("gain"))).unwrap_or(1.0);
    let cat = categorie(meta.get("category").and_then(Value::as_str));
    Some(Son {
        event_id: ev.id.clone(),
        mxc_url: url.to_owned(),
        label: texte(meta.get("label")).unwrap_or_else(|| sans_extension(&corps)),
        emoji: texte(meta.get("emoji")),
        mimetype: texte(c.pointer("/info/mimetype")).unwrap_or_else(|| "audio/mpeg".to_owned()),
        size: nombre(c.pointer("/info/size")).filter(|&t| t > 0.0).map_or(0, |t| t as u64),
        duration: c.pointer("/info/duration").and_then(Value::as_i64),
        sender_id: ev.expediteur.clone(),
        timestamp: ev.ts,
        gain: gain.clamp(0.0, GAIN_MAX_LECTURE),
        ref_text: texte(meta.get("ref_text")),
        avatar_url: texte(meta.get("avatar")),
        // Repli sur la catégorie pour les voix d'avant le drapeau.
        kind: if meta.get("kind").and_then(Value::as_str) == Some("voice") || cat == "Voix" { "voice" } else { "sound" },
        tts_model: texte(meta.get("tts_model")),
        category: cat,
        body: corps,
    })
}

/// `listSounds` : les sons d'origine, avec les métadonnées de leur dernière
/// édition (quel qu'en soit l'auteur, comme le JS), du plus récent au plus
/// ancien. Un son supprimé (contenu vidé) disparaît de lui-même.
pub(crate) fn sons(evenements: &[EvenementBrut]) -> Vec<Son> {
    let mut sons: Vec<Son> = evenements.iter().filter(|e| !est_edition(&e.contenu)).filter_map(lire_son).collect();
    let editions = dernieres_editions(evenements, ESPACE_SON);
    for son in &mut sons {
        let Some((_, Some(meta))) = editions.get(son.event_id.as_str()) else { continue };
        let a = |cle: &str| meta.get(cle).is_some();
        if let Some(l) = texte(meta.get("label")) {
            son.label = l;
        }
        if let Some(c) = texte(meta.get("category")) {
            son.category = categorie(Some(&c));
        }
        if a("emoji") {
            son.emoji = texte(meta.get("emoji"));
        }
        // Une édition sans gain ramène au niveau d'origine.
        son.gain = if a("gain_pct") {
            nombre(meta.get("gain_pct")).map_or(1.0, |p| p / 100.0)
        } else if a("gain") {
            nombre(meta.get("gain")).unwrap_or(1.0)
        } else {
            1.0
        }
        .clamp(0.0, GAIN_MAX_LECTURE);
        if a("ref_text") {
            son.ref_text = texte(meta.get("ref_text"));
        }
        if a("avatar") {
            son.avatar_url = texte(meta.get("avatar"));
        }
        if a("tts_model") {
            son.tts_model = texte(meta.get("tts_model"));
        }
    }
    sons.sort_by_key(|s| std::cmp::Reverse(s.timestamp));
    sons
}

/// Ce qui distingue une voix de référence (synthèse) d'un son.
#[derive(Clone, Debug, Default)]
pub struct Voix {
    pub ref_text: Option<String>,
    pub avatar: Option<String>,
}

/// Contenu d'un nouveau son (`uploadSound`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn contenu_nouveau_son(
    nom_fichier: &str,
    mxc: &str,
    mime: &str,
    taille: u64,
    duree: Option<i64>,
    label: &str,
    cat: &str,
    emoji: Option<&str>,
    gain: f64,
    voix: Option<&Voix>,
    modele: Option<&str>,
) -> Value {
    let mut meta = Map::new();
    meta.insert("label".into(), Some(etiquette(label)).filter(|l| !l.is_empty()).unwrap_or_else(|| sans_extension(nom_fichier)).into());
    meta.insert("category".into(), categorie(Some(cat)).into());
    if let Some(e) = emoji.filter(|e| !e.is_empty()) {
        meta.insert("emoji".into(), e.into());
    }
    // Pourcentage entier : Matrix refuse les nombres à virgule (M_BAD_JSON).
    if gain != 1.0 {
        meta.insert("gain_pct".into(), ((borne_gain(gain) * 100.0).round() as i64).into());
    }
    if let Some(v) = voix {
        meta.insert("kind".into(), "voice".into());
        if let Some(t) = v.ref_text.as_deref().filter(|t| !t.is_empty()) {
            meta.insert("ref_text".into(), t.into());
        }
        if let Some(a) = v.avatar.as_deref().filter(|a| !a.is_empty()) {
            meta.insert("avatar".into(), a.into());
        }
    }
    if let Some(m) = modele.filter(|m| !m.is_empty()) {
        meta.insert("tts_model".into(), m.into());
    }
    let mut info = json!({ "mimetype": mime, "size": taille });
    if let Some(d) = duree {
        info["duration"] = d.into();
    }
    json!({ "msgtype": "m.audio", "body": nom_fichier, "url": mxc, "info": info, ESPACE_SON: meta })
}

/// Changement d'un champ de voix à l'édition : absent = inchangé, `Some(None)`
/// = effacé (le JS distingue `undefined` et `null`).
pub type ChampVoix = Option<Option<String>>;

/// Contenu d'une édition de son (`editSound`) : un remplacement complet, qui
/// reprend `kind` et le modèle — sans quoi renommer une voix la rendrait à la
/// soundboard.
pub(crate) fn contenu_edition_son(
    original: &Son,
    label: &str,
    cat: &str,
    emoji: Option<&str>,
    gain: f64,
    ref_text: ChampVoix,
    avatar: ChampVoix,
) -> Value {
    let mut meta = Map::new();
    meta.insert("label".into(), Some(etiquette(label)).filter(|l| !l.is_empty()).unwrap_or_else(|| original.label.clone()).into());
    meta.insert("category".into(), categorie(Some(cat)).into());
    if let Some(e) = emoji.filter(|e| !e.is_empty()) {
        meta.insert("emoji".into(), e.into());
    }
    let borne = borne_gain(gain);
    if borne != 1.0 {
        meta.insert("gain_pct".into(), ((borne * 100.0).round() as i64).into());
    }
    if original.kind == "voice" {
        meta.insert("kind".into(), "voice".into());
    }
    if let Some(m) = &original.tts_model {
        meta.insert("tts_model".into(), m.clone().into());
    }
    if let Some(t) = ref_text {
        meta.insert("ref_text".into(), t.unwrap_or_default().into());
    }
    if let Some(a) = avatar {
        meta.insert("avatar".into(), a.unwrap_or_default().into());
    }
    let mut info = json!({ "mimetype": original.mimetype, "size": original.size });
    if let Some(d) = original.duration {
        info["duration"] = d.into();
    }
    let base = json!({ "msgtype": "m.audio", "body": original.body, "url": original.mxc_url, "info": info, ESPACE_SON: meta });
    let mut contenu = base.clone();
    contenu["m.new_content"] = base;
    contenu["m.relates_to"] = json!({ "rel_type": "m.replace", "event_id": original.event_id });
    contenu
}

// ── Memeboard ───────────────────────────────────────────────────────────────

/// `lireMeme`.
fn lire_meme(ev: &EvenementBrut) -> Option<Meme> {
    if ev.id.is_empty() || est_edition(&ev.contenu) {
        return None;
    }
    let c = &ev.contenu;
    let meta = c.get(ESPACE_MEME).filter(|m| m.is_object())?;
    let url = c.get("url").and_then(Value::as_str).filter(|u| u.starts_with("mxc://"))?;
    Some(Meme {
        event_id: ev.id.clone(),
        mxc_url: url.to_owned(),
        apercu_mxc: c.pointer("/info/thumbnail_url").and_then(Value::as_str).map(str::to_owned),
        label: texte(meta.get("label")).or_else(|| texte(c.get("body"))).unwrap_or_else(|| "meme".to_owned()),
        category: categorie(meta.get("category").and_then(Value::as_str)),
        emoji: texte(meta.get("emoji")),
        gain: nombre(meta.get("gain_pct")).map_or(1.0, |p| (p / 100.0).clamp(0.0, GAIN_MAX_ENVOI)),
        duration_ms: c.pointer("/info/duration").and_then(Value::as_i64),
        largeur: c.pointer("/info/w").and_then(Value::as_i64),
        hauteur: c.pointer("/info/h").and_then(Value::as_i64),
        sender_id: ev.expediteur.clone(),
        timestamp: ev.ts,
    })
}

/// `listMemes`, du plus récent au plus ancien, avec le nom et l'emoji de leur
/// dernière édition — même règle que les sons.
pub(crate) fn memes(evenements: &[EvenementBrut]) -> Vec<Meme> {
    let mut memes: Vec<Meme> = evenements.iter().filter_map(lire_meme).collect();
    let editions = dernieres_editions(evenements, ESPACE_MEME);
    for meme in &mut memes {
        let Some((_, Some(meta))) = editions.get(meme.event_id.as_str()) else { continue };
        if meta.get("category").is_some() {
            meme.category = categorie(meta.get("category").and_then(Value::as_str));
        }
        if let Some(l) = texte(meta.get("label")) {
            meme.label = l;
        }
        // `"emoji": null` présent = emoji retiré.
        if meta.get("emoji").is_some() {
            meme.emoji = texte(meta.get("emoji"));
        }
        if let Some(p) = nombre(meta.get("gain_pct")) {
            meme.gain = (p / 100.0).clamp(0.0, GAIN_MAX_ENVOI);
        }
    }
    memes.sort_by_key(|m| std::cmp::Reverse(m.timestamp));
    memes
}

/// Contenu d'une édition de meme : le message d'origine repris tel quel
/// (vidéo, aperçu, dimensions), seules ses métadonnées changent. Le volume en
/// vigueur est reconduit : une édition remplace toutes les métadonnées.
pub(crate) fn contenu_edition_meme(original: &EvenementBrut, actuel: &Meme, label: &str, emoji: Option<&str>, cat: Option<&str>) -> Value {
    let mut base = original.contenu.clone();
    if let Some(objet) = base.as_object_mut() {
        objet.remove("m.relates_to");
        objet.remove("m.new_content");
    }
    let label = etiquette(label);
    base[ESPACE_MEME] = json!({
        "label": if label.is_empty() { actuel.label.clone() } else { label },
        "category": cat.map_or_else(|| actuel.category.clone(), |c| categorie(Some(c))),
        "emoji": emoji.filter(|e| !e.is_empty()),
        "gain_pct": (actuel.gain * 100.0).round() as i64,
    });
    let mut contenu = base.clone();
    contenu["m.new_content"] = base;
    contenu["m.relates_to"] = json!({ "rel_type": "m.replace", "event_id": original.id });
    contenu
}

/// Ce que produit la préparation d'un meme (`MemePrepare`), téléversé.
pub struct MemeTeleverse<'a> {
    pub mxc: &'a str,
    pub mime: &'a str,
    pub taille: u64,
    pub largeur: i64,
    pub hauteur: i64,
    pub duree_ms: i64,
    pub apercu: Option<(&'a str, &'a str)>,
}

/// Nom de fichier d'un meme (`envoyerMeme`) : lettres, chiffres, espace, `_`
/// et `-` gardés.
pub(crate) fn nom_fichier_meme(label: &str, gif: bool) -> String {
    let net: String = label.chars().filter(|c| c.is_alphanumeric() || " _-".contains(*c)).collect();
    let net = net.trim();
    format!("{}.{}", if net.is_empty() { "meme" } else { net }, if gif { "gif" } else { "mp4" })
}

/// Contenu d'un meme (`envoyerMeme`).
pub(crate) fn contenu_meme(m: &MemeTeleverse, nom_fichier: &str, label: &str, emoji: Option<&str>, cat: Option<&str>) -> Value {
    let mut info = json!({ "mimetype": m.mime, "size": m.taille, "w": m.largeur, "h": m.hauteur, "duration": m.duree_ms });
    if let Some((mxc, mime)) = m.apercu {
        info["thumbnail_url"] = mxc.into();
        info["thumbnail_info"] = json!({ "mimetype": mime });
    }
    let label = label.trim();
    json!({
        "msgtype": if m.mime == "image/gif" { "m.image" } else { "m.video" },
        "body": nom_fichier,
        "url": m.mxc,
        "info": info,
        ESPACE_MEME: { "label": if label.is_empty() { "meme" } else { label }, "category": categorie(cat), "emoji": emoji.filter(|e| !e.is_empty()), "gain_pct": 100 },
    })
}

// ── Versions de client ──────────────────────────────────────────────────────

/// `getRoomClientVersions` : (clé d'état, contenu) → versions, la plus
/// récente d'abord ; un membre sans version est absent.
pub(crate) fn versions(etats: &[(String, Value)]) -> Vec<VersionMembre> {
    let mut liste: Vec<VersionMembre> = etats
        .iter()
        .filter(|(id, _)| !id.is_empty())
        .filter_map(|(id, c)| {
            Some(VersionMembre {
                user_id: id.clone(),
                version: texte(c.get("version"))?,
                os: texte(c.get("os")).unwrap_or_else(|| "?".to_owned()),
                ts: nombre(c.get("ts")).map_or(0, |t| t as i64),
            })
        })
        .collect();
    liste.sort_by_key(|v| std::cmp::Reverse(v.ts));
    liste
}

/// `ouvrirDroitAnnonceVersion` : les niveaux à écrire pour que tout membre
/// puisse annoncer sa version et publier un témoin de départ, ou `None` s'il
/// n'y a rien à faire (déjà ouvert) ou pas le droit. `mon_niveau` vient de
/// matrix-sdk : il connaît le créateur d'un salon v12, de niveau infini, que
/// le JS (qui lit la table) croyait à 0 — et qui ne pouvait donc jamais
/// ouvrir ce droit.
pub(crate) fn niveaux_avec_version_ouverte(niveaux: &Value, mon_niveau: i64) -> Option<Value> {
    let ouvert = |type_: &str| niveaux.pointer(&format!("/events/{type_}")).and_then(Value::as_i64) == Some(0);
    if ouvert(EVENEMENT_VERSION) && ouvert(crate::appels::TYPE_TEMOIN_APPEL) {
        return None;
    }
    let requis = niveaux
        .pointer("/events/m.room.power_levels")
        .and_then(Value::as_i64)
        .or(niveaux.get("state_default").and_then(Value::as_i64))
        .unwrap_or(50);
    if mon_niveau < requis {
        return None;
    }
    let mut nouveau = niveaux.clone();
    if !nouveau.get("events").is_some_and(Value::is_object) {
        nouveau["events"] = json!({});
    }
    nouveau["events"][EVENEMENT_VERSION] = 0.into();
    nouveau["events"][crate::appels::TYPE_TEMOIN_APPEL] = 0.into();
    Some(nouveau)
}

// ── Suppression d'une carte et de ses fichiers ──────────────────────────────

/// Ce qu'il faut retirer pour qu'une carte disparaisse vraiment. Une édition
/// recopie tout le message d'origine, adresse du fichier comprise : la carte
/// seule ne suffit pas. `fichiers` ne garde que les `mxc://` qu'aucun autre
/// événement vivant du salon n'utilise encore.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct PlanSuppression {
    /// La carte d'abord (si elle est encore là), puis ses éditions.
    pub carte: Option<String>,
    pub editions: Vec<String>,
    pub fichiers: Vec<FichierCarte>,
}

/// Un fichier d'une carte retirée et ceux qui l'y ont désigné. N'importe quel
/// membre peut écrire n'importe quelle adresse dans une carte ou une
/// édition : le fichier n'est effacé du serveur que s'il a été téléversé par
/// l'un d'eux (voir `televerseurs`), jamais l'avatar ou l'image d'un autre.
#[derive(Debug, PartialEq)]
pub(crate) struct FichierCarte {
    pub mxc: String,
    pub auteurs: Vec<String>,
}

/// Le serveur vide le contenu d'un message supprimé. Continuwuity ne pose pas
/// `redacted_because` : un `m.room.message` sans aucune clé est la preuve.
fn est_vide(ev: &EvenementBrut) -> bool {
    ev.supprime || ev.contenu.as_object().is_some_and(Map::is_empty)
}

fn cible_edition(ev: &EvenementBrut) -> Option<&str> {
    est_edition(&ev.contenu)
        .then(|| ev.contenu.pointer("/m.relates_to/event_id").and_then(Value::as_str))
        .flatten()
}

/// Les fichiers d'une carte ou d'une édition : `url`, `info.thumbnail_url` et
/// l'avatar de voix, dans le contenu et dans son `m.new_content`. Une adresse
/// glissée ailleurs (texte, étiquette) n'est jamais un fichier de la carte.
fn adresses_fichiers(contenu: &Value, sortie: &mut std::collections::BTreeSet<String>) {
    for c in std::iter::once(contenu).chain(contenu.get("m.new_content")) {
        let champs = [c.get("url"), c.pointer("/info/thumbnail_url"), c.get(ESPACE_SON).and_then(|m| m.get("avatar"))];
        for adresse in champs.into_iter().flatten().filter_map(Value::as_str) {
            if adresse.starts_with("mxc://") {
                sortie.insert(adresse.to_owned());
            }
        }
    }
}

/// Toutes les adresses `mxc://` d'un contenu, où qu'elles soient : ce qu'un
/// événement vivant mentionne n'est jamais effacé.
fn adresses(valeur: &Value, sortie: &mut std::collections::BTreeSet<String>) {
    match valeur {
        Value::String(s) if s.starts_with("mxc://") => {
            sortie.insert(s.clone());
        }
        Value::Array(liste) => liste.iter().for_each(|v| adresses(v, sortie)),
        Value::Object(objet) => objet.values().for_each(|v| adresses(v, sortie)),
        _ => {}
    }
}

fn plan_pour(evenements: &[EvenementBrut], carte: Option<&str>, editions: &[&str]) -> PlanSuppression {
    use std::collections::{BTreeMap, BTreeSet, HashSet};
    let retires: HashSet<&str> = carte.into_iter().chain(editions.iter().copied()).collect();
    let vides: HashSet<&str> = evenements.iter().filter(|e| est_vide(e)).map(|e| e.id.as_str()).collect();
    let mut candidats: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut utilises = BTreeSet::new();
    for ev in evenements.iter().filter(|e| !est_vide(e)) {
        if retires.contains(ev.id.as_str()) {
            let mut fichiers = BTreeSet::new();
            adresses_fichiers(&ev.contenu, &mut fichiers);
            for mxc in fichiers {
                candidats.entry(mxc).or_default().insert(ev.expediteur.clone());
            }
            continue;
        }
        // L'édition d'une carte supprimée ne fait plus vivre son fichier.
        if cible_edition(ev).is_some_and(|c| retires.contains(c) || vides.contains(c)) {
            continue;
        }
        adresses(&ev.contenu, &mut utilises);
    }
    let encore_la = |id: &str| evenements.iter().any(|e| e.id == id && !est_vide(e));
    PlanSuppression {
        carte: carte.filter(|id| encore_la(id)).map(str::to_owned),
        editions: editions.iter().filter(|id| encore_la(id)).map(|id| (*id).to_owned()).collect(),
        fichiers: candidats
            .into_iter()
            .filter(|(mxc, _)| !utilises.contains(mxc))
            .map(|(mxc, auteurs)| FichierCarte { mxc, auteurs: auteurs.into_iter().collect() })
            .collect(),
    }
}

/// Supprimer la carte `id` : elle, ses éditions et ses fichiers libérés.
pub(crate) fn plan_suppression_carte(evenements: &[EvenementBrut], id: &str) -> PlanSuppression {
    let editions: Vec<&str> =
        evenements.iter().filter(|e| cible_edition(e) == Some(id)).map(|e| e.id.as_str()).collect();
    plan_pour(evenements, Some(id), &editions)
}

/// Restes d'une carte déjà supprimée (par un autre client, ou sans les droits
/// d'administration du serveur) : ses éditions encore lisibles, et les
/// fichiers qu'elles désignent. Il faut voir la carte vidée dans le salon :
/// une carte simplement hors des pages lues ne compte pas.
pub(crate) fn plan_restes(evenements: &[EvenementBrut]) -> PlanSuppression {
    let vides: std::collections::HashSet<&str> =
        evenements.iter().filter(|e| est_vide(e)).map(|e| e.id.as_str()).collect();
    let editions: Vec<&str> = evenements
        .iter()
        .filter(|e| !est_vide(e) && cible_edition(e).is_some_and(|c| vides.contains(c)))
        .map(|e| e.id.as_str())
        .collect();
    plan_pour(evenements, None, &editions)
}

/// Qui a téléversé `mxc`, d'après la réponse du robot à
/// `!admin query raw raw-keys mediaid_user <mxc>` : Continuwuity y range une
/// clé `<mxc>\xFF<utilisateur>` par téléversement local. La clé s'affiche
/// échappée (`\u{fffd}` ou le caractère lui-même), en texte ou en HTML. Vide
/// si la réponse ne dit rien de lisible : le fichier reste alors en place.
pub(crate) fn televerseurs(reponse: &str, mxc: &str) -> Vec<String> {
    // L'octet 0xFF, illisible en UTF-8 : le caractère de remplacement, tel
    // quel ou échappé par `{:?}`, ou l'octet échappé.
    const SEPARATEURS: [&str; 4] = ["\u{FFFD}", "\\u{fffd}", "\\u{FFFD}", "\\xff"];
    let mut trouves = Vec::new();
    for (position, _) in reponse.match_indices(mxc) {
        let reste = &reponse[position + mxc.len()..];
        // Un autre fichier dont l'identifiant commence pareil n'a pas de
        // séparateur ici : ignoré.
        let Some(apres) = SEPARATEURS.iter().find_map(|s| reste.strip_prefix(s)) else {
            continue;
        };
        let Some(identifiant) = apres.strip_prefix('@') else { continue };
        let identifiant: String =
            identifiant.chars().take_while(|c| c.is_ascii_alphanumeric() || "._=-/+:[]".contains(*c)).collect();
        let valide = identifiant.split_once(':').is_some_and(|(l, s)| !l.is_empty() && !s.is_empty());
        let utilisateur = format!("@{identifiant}");
        if valide && !trouves.contains(&utilisateur) {
            trouves.push(utilisateur);
        }
    }
    trouves
}

/// Une adresse `mxc://` de ce serveur, sûre à passer au robot d'administration
/// (aucun espace ni argument glissé dans la commande).
pub(crate) fn mxc_local<'a>(mxc: &'a str, serveur: &str) -> Option<&'a str> {
    let (hote, id) = mxc.strip_prefix("mxc://")?.split_once('/')?;
    (hote == serveur
        && !id.is_empty()
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
    .then_some(mxc)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(id: &str, ts: i64, contenu: Value) -> EvenementBrut {
        EvenementBrut { type_: "m.room.message".into(), contenu, id: id.into(), expediteur: "@a:hs".into(), ts, ..Default::default() }
    }

    fn son_brut(id: &str, ts: i64, meta: Value) -> EvenementBrut {
        ev(id, ts, json!({ "msgtype": "m.audio", "body": "ouf.mp3", "url": "mxc://hs/o", "info": { "mimetype": "audio/mpeg", "size": 42, "duration": 900 }, ESPACE_SON: meta }))
    }

    #[test]
    fn lecture_d_un_son() {
        let s = &sons(&[son_brut("$s", 1, json!({ "label": "Ouf", "category": " Réactions / Drôle ", "gain_pct": 240 }))])[0];
        assert_eq!((s.label.as_str(), s.category.as_str(), s.gain, s.kind), ("Ouf", "Réactions/Drôle", 2.4, "sound"));
        assert_eq!((s.size, s.duration, s.mimetype.as_str()), (42, Some(900), "audio/mpeg"));
        // Sans métadonnées : nom de fichier sans extension, catégorie « Autre ».
        let s = &sons(&[son_brut("$t", 1, Value::Null)])[0];
        assert_eq!((s.label.as_str(), s.category.as_str(), s.gain), ("ouf", "Autre", 1.0));
        // Ancien gain multiplicateur, et voix d'avant le drapeau.
        let s = &sons(&[son_brut("$u", 1, json!({ "gain": 2, "category": "Voix" }))])[0];
        assert_eq!((s.gain, s.kind), (2.0, "voice"));
    }

    #[test]
    fn ignore_ce_qui_n_est_pas_un_son() {
        let pas_audio = ev("$x", 1, json!({ "msgtype": "m.text", "body": "salut" }));
        let sans_mxc = ev("$y", 1, json!({ "msgtype": "m.audio", "body": "a", "url": "https://x" }));
        let supprime = ev("$z", 1, json!({}));
        assert!(sons(&[pas_audio, sans_mxc, supprime]).is_empty());
    }

    #[test]
    fn la_derniere_edition_s_applique() {
        let orig = son_brut("$s", 1, json!({ "label": "Ouf", "emoji": "😮", "gain_pct": 200 }));
        let edition = |ts, meta: Value| {
            ev("$e", ts, json!({ "m.relates_to": { "rel_type": "m.replace", "event_id": "$s" }, "m.new_content": { ESPACE_SON: meta } }))
        };
        let liste = sons(&[orig, edition(3, json!({ "label": "Final", "category": "B" })), edition(2, json!({ "label": "Ancienne" }))]);
        assert_eq!(liste.len(), 1);
        let s = &liste[0];
        // Édition sans gain : retour à 1 ; sans « emoji » : emoji inchangé.
        assert_eq!((s.label.as_str(), s.category.as_str(), s.gain, s.emoji.as_deref()), ("Final", "B", 1.0, Some("😮")));
    }

    #[test]
    fn tri_du_plus_recent() {
        let liste = sons(&[son_brut("$a", 1, Value::Null), son_brut("$b", 3, Value::Null), son_brut("$c", 2, Value::Null)]);
        assert_eq!(liste.iter().map(|s| s.event_id.as_str()).collect::<Vec<_>>(), ["$b", "$c", "$a"]);
    }

    #[test]
    fn contenu_d_un_nouveau_son() {
        let voix = Voix { ref_text: Some("bonjour".into()), avatar: None };
        let c = contenu_nouveau_son("clip.ogg", "mxc://hs/c", "audio/ogg", 10, Some(1500), "  Mon clip  ", "", None, 4.0, Some(&voix), Some("qwen"));
        assert_eq!(c[ESPACE_SON], json!({ "label": "Mon clip", "category": "Autre", "gain_pct": 300, "kind": "voice", "ref_text": "bonjour", "tts_model": "qwen" }));
        assert_eq!(c["info"], json!({ "mimetype": "audio/ogg", "size": 10, "duration": 1500 }));
        let c = contenu_nouveau_son("clip.ogg", "mxc://hs/c", "audio/ogg", 10, None, "", "A", Some("🔊"), 1.0, None, None);
        assert_eq!(c[ESPACE_SON], json!({ "label": "clip", "category": "A", "emoji": "🔊" }));
    }

    #[test]
    fn edition_garde_le_genre_voix_et_le_modele() {
        let mut orig = sons(&[son_brut("$s", 1, json!({ "label": "Voix", "kind": "voice", "tts_model": "m1" }))])[0].clone();
        orig.duration = None;
        let c = contenu_edition_son(&orig, "Nouveau", "Voix", None, 1.0, Some(None), None);
        assert_eq!(c["m.new_content"][ESPACE_SON], json!({ "label": "Nouveau", "category": "Voix", "kind": "voice", "tts_model": "m1", "ref_text": "" }));
        assert_eq!(c["m.relates_to"], json!({ "rel_type": "m.replace", "event_id": "$s" }));
        assert!(c["info"].get("duration").is_none());
    }

    #[test]
    fn lecture_et_contenu_des_memes() {
        let m = ev("$m", 5, json!({
            "msgtype": "m.video", "body": "chat.mp4", "url": "mxc://hs/v",
            "info": { "duration": 3000, "w": 640, "h": 360, "thumbnail_url": "mxc://hs/a" },
            ESPACE_MEME: { "label": "", "gain_pct": 500 }
        }));
        let son = son_brut("$s", 6, Value::Null);
        let liste = memes(&[m, son]);
        assert_eq!(liste.len(), 1);
        let x = &liste[0];
        assert_eq!(x.category, "Autre");
        assert_eq!((x.label.as_str(), x.gain, x.apercu_mxc.as_deref(), x.largeur), ("chat.mp4", 3.0, Some("mxc://hs/a"), Some(640)));
        assert_eq!(nom_fichier_meme("Chat !! trop/drôle", false), "Chat  tropdrôle.mp4");
        let t = MemeTeleverse { mxc: "mxc://hs/g", mime: "image/gif", taille: 9, largeur: 1, hauteur: 1, duree_ms: 800, apercu: None };
        let c = contenu_meme(&t, "x.gif", " ", None, None);
        assert_eq!((c["msgtype"].as_str(), c[ESPACE_MEME]["label"].as_str()), (Some("m.image"), Some("meme")));
    }

    #[test]
    fn categories_des_memes_partagees_et_reconduites_a_ledition() {
        let original = meme_brut("$m", 1, json!({ "label": "Chat", "category": " Animaux / Chats " }));
        let actuel = memes(std::slice::from_ref(&original)).remove(0);
        assert_eq!(actuel.category, "Animaux/Chats");
        let conserve = contenu_edition_meme(&original, &actuel, "Matou", None, None);
        assert_eq!(conserve["m.new_content"][ESPACE_MEME]["category"], "Animaux/Chats");
        let change = contenu_edition_meme(&original, &actuel, "Chat", None, Some(" Films // Comédie "));
        assert_eq!(change["m.new_content"][ESPACE_MEME]["category"], "Films/Comédie");
        assert_eq!(change["m.new_content"]["url"], original.contenu["url"]);
        let relu = memes(&[original, ev("$e", 2, change)]);
        assert_eq!((relu[0].event_id.as_str(), relu[0].category.as_str()), ("$m", "Films/Comédie"));
        let t = MemeTeleverse { mxc: "mxc://hs/m", mime: "video/mp4", taille: 9, largeur: 1, hauteur: 1, duree_ms: 800, apercu: None };
        let c = contenu_meme(&t, "m.mp4", "Chat", None, Some(" Animaux / Chats "));
        assert_eq!(memes(&[ev("$nouveau", 1, c)])[0].category, "Animaux/Chats");
    }

    fn meme_brut(id: &str, ts: i64, meta: Value) -> EvenementBrut {
        ev(id, ts, json!({
            "msgtype": "m.video", "body": "chat.mp4", "url": "mxc://hs/v",
            "info": { "mimetype": "video/mp4", "size": 7, "duration": 3000, "w": 640, "h": 360, "thumbnail_url": "mxc://hs/a" },
            ESPACE_MEME: meta,
        }))
    }

    fn edition_meme(id: &str, ts: i64, cible: &str, meta: Value) -> EvenementBrut {
        ev(id, ts, json!({ "m.relates_to": { "rel_type": "m.replace", "event_id": cible }, "m.new_content": { ESPACE_MEME: meta } }))
    }

    #[test]
    fn la_derniere_edition_d_un_meme_s_applique() {
        let orig = meme_brut("$m", 1, json!({ "label": "Chat", "emoji": "🐱", "gain_pct": 150 }));
        let liste = memes(&[
            orig,
            edition_meme("$e2", 3, "$m", json!({ "label": "Chat final", "emoji": null })),
            edition_meme("$e1", 2, "$m", json!({ "label": "Ancien", "emoji": "🙀" })),
        ]);
        // L'édition n'est pas un meme de plus.
        assert_eq!(liste.len(), 1);
        let m = &liste[0];
        // Emoji retiré par `null` ; sans `gain_pct`, le volume reste.
        assert_eq!((m.event_id.as_str(), m.label.as_str(), m.emoji.as_deref(), m.gain), ("$m", "Chat final", None, 1.5));
        assert_eq!((m.mxc_url.as_str(), m.timestamp), ("mxc://hs/v", 1));
        // Sans emoji dans l'édition, celui d'origine est gardé.
        let liste = memes(&[meme_brut("$m", 1, json!({ "label": "Chat", "emoji": "🐱" })), edition_meme("$e", 2, "$m", json!({ "label": "Matou" }))]);
        assert_eq!((liste[0].label.as_str(), liste[0].emoji.as_deref()), ("Matou", Some("🐱")));
    }

    #[test]
    fn edition_d_un_meme_garde_la_video_et_le_volume() {
        let orig = meme_brut("$m", 1, json!({ "label": "Chat", "emoji": "🐱", "gain_pct": 150 }));
        let actuel = memes(std::slice::from_ref(&orig)).remove(0);
        let c = contenu_edition_meme(&orig, &actuel, "  Matou  ", Some("😼"), None);
        assert_eq!(c["m.relates_to"], json!({ "rel_type": "m.replace", "event_id": "$m" }));
        let nouveau = &c["m.new_content"];
        assert_eq!(nouveau[ESPACE_MEME], json!({ "label": "Matou", "category": "Autre", "emoji": "😼", "gain_pct": 150 }));
        assert_eq!((nouveau["url"].as_str(), nouveau["msgtype"].as_str()), (Some("mxc://hs/v"), Some("m.video")));
        assert_eq!(nouveau["info"]["thumbnail_url"], "mxc://hs/a");
        assert!(nouveau.get("m.relates_to").is_none());
        // Nom vide : l'actuel est gardé ; emoji vide : retiré.
        let c = contenu_edition_meme(&orig, &actuel, " ", Some(""), None);
        assert_eq!(c["m.new_content"][ESPACE_MEME], json!({ "label": "Chat", "category": "Autre", "emoji": null, "gain_pct": 150 }));
        // L'édition relue donne bien le meme modifié.
        let relu = memes(&[orig, ev("$e", 2, c)]);
        assert_eq!((relu.len(), relu[0].label.as_str(), relu[0].emoji.as_deref()), (1, "Chat", None));
    }

    #[test]
    fn versions_et_droit_d_annonce() {
        let etats = vec![
            ("@a:hs".to_owned(), json!({ "version": "2.0.0", "os": "Linux", "ts": 5 })),
            ("@b:hs".to_owned(), json!({ "version": "1.9.0", "ts": 9 })),
            ("@c:hs".to_owned(), json!({})),
        ];
        let v = versions(&etats);
        assert_eq!(v.iter().map(|x| (x.user_id.as_str(), x.os.as_str())).collect::<Vec<_>>(), [("@b:hs", "?"), ("@a:hs", "Linux")]);
        let niveaux = json!({ "state_default": 50, "users": { "@a:hs": 100 } });
        let ouvert = niveaux_avec_version_ouverte(&niveaux, 100).unwrap();
        assert_eq!(ouvert["events"][EVENEMENT_VERSION], 0);
        assert_eq!(ouvert["events"][crate::appels::TYPE_TEMOIN_APPEL], 0);
        assert!(niveaux_avec_version_ouverte(&niveaux, 0).is_none(), "pas le droit");
        // Type déjà ouvert avant le témoin : on complète, on ne renonce pas.
        let partiel = json!({ "events": { EVENEMENT_VERSION: 0 } });
        let complete = niveaux_avec_version_ouverte(&partiel, 100).expect("le témoin reste à ouvrir");
        assert_eq!(complete["events"][crate::appels::TYPE_TEMOIN_APPEL], 0);
        let mut deja = json!({ "events": { EVENEMENT_VERSION: 0 } });
        deja["events"][crate::appels::TYPE_TEMOIN_APPEL] = 0.into();
        assert!(niveaux_avec_version_ouverte(&deja, 100).is_none(), "déjà ouvert");
    }

    fn carte_meme(id: &str, fichier: &str, apercu: &str) -> EvenementBrut {
        ev(id, 1, json!({ "msgtype": "m.video", "body": "x.mp4", "url": fichier,
            "info": { "thumbnail_url": apercu }, ESPACE_MEME: { "label": "x" } }))
    }

    fn edition(id: &str, cible: &str, fichier: &str) -> EvenementBrut {
        let base = json!({ "msgtype": "m.video", "url": fichier, ESPACE_MEME: { "label": "renommé" } });
        let mut contenu = base.clone();
        contenu["m.new_content"] = base;
        contenu["m.relates_to"] = json!({ "rel_type": "m.replace", "event_id": cible });
        ev(id, 2, contenu)
    }

    fn vide(id: &str) -> EvenementBrut {
        ev(id, 1, json!({}))
    }

    fn mxcs(plan: &PlanSuppression) -> Vec<&str> {
        plan.fichiers.iter().map(|f| f.mxc.as_str()).collect()
    }

    #[test]
    fn supprimer_une_carte_retire_ses_editions_et_ses_fichiers() {
        let evenements = [
            carte_meme("$a", "mxc://hs/video", "mxc://hs/apercu"),
            edition("$a1", "$a", "mxc://hs/video"),
            carte_meme("$b", "mxc://hs/autre", "mxc://hs/apercu-b"),
        ];
        let plan = plan_suppression_carte(&evenements, "$a");
        assert_eq!(plan.carte.as_deref(), Some("$a"));
        assert_eq!(plan.editions, ["$a1"]);
        assert_eq!(mxcs(&plan), ["mxc://hs/apercu", "mxc://hs/video"]);
        assert!(plan.fichiers.iter().all(|f| f.auteurs == ["@a:hs"]));
    }

    #[test]
    fn un_fichier_encore_utilise_par_une_autre_carte_reste() {
        let evenements = [
            carte_meme("$a", "mxc://hs/video", "mxc://hs/apercu"),
            carte_meme("$b", "mxc://hs/video", "mxc://hs/apercu-b"),
        ];
        assert_eq!(mxcs(&plan_suppression_carte(&evenements, "$a")), ["mxc://hs/apercu"]);
    }

    #[test]
    fn les_restes_d_une_carte_supprimee_sont_retrouves_par_ses_editions() {
        // La carte vidée par le serveur, son édition garde l'adresse.
        let evenements = [vide("$a"), edition("$a1", "$a", "mxc://hs/video"), carte_meme("$b", "mxc://hs/b", "mxc://hs/bb")];
        let plan = plan_restes(&evenements);
        assert_eq!((plan.carte.as_deref(), plan.editions.as_slice(), mxcs(&plan)), (None, &["$a1".to_owned()][..], vec!["mxc://hs/video"]));
        // Carte hors des pages lues : rien ne prouve qu'elle est supprimée.
        assert_eq!(plan_restes(&[edition("$c1", "$c", "mxc://hs/c")]), PlanSuppression::default());
        // Rien à faire sur une board propre.
        assert_eq!(plan_restes(&[carte_meme("$b", "mxc://hs/b", "mxc://hs/bb")]), PlanSuppression::default());
    }

    #[test]
    fn une_carte_deja_supprimee_n_est_pas_supprimee_deux_fois() {
        let plan = plan_suppression_carte(&[vide("$a"), edition("$a1", "$a", "mxc://hs/video")], "$a");
        assert_eq!((plan.carte, plan.editions.len(), plan.fichiers.len()), (None, 1, 1));
    }

    #[test]
    fn seuls_les_champs_de_fichier_designent_un_fichier_et_leur_auteur_est_note() {
        // Un membre glisse l'avatar d'un autre dans le texte, l'étiquette et
        // le fichier d'une édition de sa propre carte, puis la supprime.
        let mut piege = edition("$p1", "$p", "mxc://hs/avatar-de-victime");
        piege.expediteur = "@pirate:hs".into();
        piege.contenu["body"] = "mxc://hs/image-de-victime".into();
        piege.contenu["m.new_content"][ESPACE_MEME]["label"] = "mxc://hs/autre-image".into();
        let plan = plan_restes(&[vide("$p"), piege]);
        // Seul le champ `url` compte, et il est attribué au pirate : le robot
        // n'effacera que si le serveur dit que c'est le pirate qui l'a
        // téléversé (`televerseurs`).
        assert_eq!(plan.fichiers, [FichierCarte { mxc: "mxc://hs/avatar-de-victime".into(), auteurs: vec!["@pirate:hs".into()] }]);
        // Avatar de voix et vignette sont bien des fichiers de la carte.
        let voix = ev("$v", 1, json!({ "msgtype": "m.audio", "url": "mxc://hs/son", "info": { "thumbnail_url": "mxc://hs/vignette" }, ESPACE_SON: { "avatar": "mxc://hs/portrait" } }));
        assert_eq!(mxcs(&plan_suppression_carte(&[voix], "$v")), ["mxc://hs/portrait", "mxc://hs/son", "mxc://hs/vignette"]);
    }

    #[test]
    fn le_televerseur_est_lu_dans_la_cle_brute_du_serveur() {
        let mxc = "mxc://hs/AbC123";
        // Réponse texte : la clé échappée par `{:?}`, ou avec le caractère.
        let texte = "```\n\"mxc://hs/AbC123\\u{fffd}@alice:hs\"\n```\n\nQuery completed in 1ms";
        assert_eq!(televerseurs(texte, mxc), ["@alice:hs"]);
        let brut = "\"mxc://hs/AbC123\u{FFFD}@alice:hs\"";
        assert_eq!(televerseurs(brut, mxc), ["@alice:hs"]);
        // Réponse HTML (formatted_body) : guillemets échappés.
        let html = "<pre><code>&quot;mxc://hs/AbC123\u{FFFD}@bob.b-2:hs&quot;\n</code></pre>";
        assert_eq!(televerseurs(html, mxc), ["@bob.b-2:hs"]);
        // Un fichier au nom plus long n'est pas celui-ci ; rien de lisible : vide.
        assert!(televerseurs("\"mxc://hs/AbC1234\u{FFFD}@eve:hs\"", mxc).is_empty());
        assert!(televerseurs("```\n\n```\n\nQuery completed in 1ms", mxc).is_empty());
        assert!(televerseurs("Unknown command", mxc).is_empty());
        // Deux téléversements : les deux auteurs, sans doublon.
        let deux = "\"mxc://hs/AbC123\u{FFFD}@a:hs\"\n\"mxc://hs/AbC123\u{FFFD}@b:hs\"\n\"mxc://hs/AbC123\u{FFFD}@a:hs\"";
        assert_eq!(televerseurs(deux, mxc), ["@a:hs", "@b:hs"]);
    }

    #[test]
    fn seules_les_adresses_locales_et_propres_vont_au_robot() {
        assert_eq!(mxc_local("mxc://hs/AbC-d_9", "hs"), Some("mxc://hs/AbC-d_9"));
        for refus in ["mxc://autre/abc", "mxc://hs/", "mxc://hs/a b", "mxc://hs/a\n!admin", "https://hs/abc", "mxc://hs/a/b"] {
            assert_eq!(mxc_local(refus, "hs"), None, "{refus:?}");
        }
    }
}
