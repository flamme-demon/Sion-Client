use crate::backend::{Backend, Event};
use crate::i18n::t;
use crate::sync_ext::LockExt;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sion_inference::MediaJob;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

/// Durée transmise au cœur pour un son : la durée **audible** du clip préparé,
/// bornée à la limite du cœur (20 000 ms). L'enveloppe Ogg/Opus dépasse la
/// coupe demandée de quelques millisecondes (pre-skip) et faisait refuser un
/// extrait de exactement 20 s ; un extrait réellement plus long reste refusé.
fn sound_publish_duration(path: &Path) -> Result<i64> {
    let measured = audible_duration_ms(
        path,
        SOUND_MAX_SECONDS as u32 * 1000 + SOUND_DURATION_MARGIN_MS,
    )?;
    anyhow::ensure!(
        measured > 0 && measured <= 20_000,
        t("gpui.ui.the_clip_duration_exceeds_the_limit")
    );
    Ok(measured)
}

/// Marge de décodage au-delà de la limite : le comptage s'arrête là, un clip
/// plus long n'a pas besoin d'être décodé en entier pour être refusé.
const SOUND_DURATION_MARGIN_MS: u32 = 1_000;

/// Durée **audible** d'un clip son, comptée en samples réellement décodés
/// (48 kHz mono, PCM remis au callback : rien n'est gardé en mémoire).
///
/// L'enveloppe d'un conteneur Ogg/Opus dépasse de quelques millisecondes la
/// durée demandée à l'encodeur (pre-skip et dernière trame : 20 000 ms
/// demandés donnent ≈ 20 007 ms de conteneur). La limite de 20 s porte sur ce
/// que l'utilisateur entend, pas sur cette enveloppe : c'est le nombre de
/// samples décodés qui décide, et c'est aussi la durée publiée.
pub fn audible_duration_ms(path: &Path, limit_ms: u32) -> Result<i64> {
    let module =
        crate::video_loader::available().context(t("gpui.ui.native_video_module_required"))?;
    let stopped = AtomicBool::new(false);
    let mut samples: u64 = 0;
    module.decode_audio(path, 0, limit_ms, 1, 48_000, &stopped, |pcm, _| {
        // Mono : un échantillon par trame.
        samples = samples.saturating_add(pcm.len() as u64);
        true
    })?;
    // 48 samples par milliseconde, arrondi au plus proche.
    Ok(((samples + 24) / 48) as i64)
}

fn checked_output(
    job: &MediaJob,
    command: &mut std::process::Command,
    timeout: u64,
    limit: usize,
) -> Result<Vec<u8>> {
    let output = job
        .run(command, Duration::from_secs(timeout), limit)
        .map_err(anyhow::Error::msg)?;
    anyhow::ensure!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
            .chars()
            .take(2000)
            .collect::<String>()
    );
    Ok(output.stdout)
}

fn probe(job: &MediaJob, source: &Path) -> Result<Value> {
    job.ensure_active().map_err(anyhow::Error::msg)?;
    let decoder =
        crate::video_loader::available().context(t("gpui.ui.native_video_module_required"))?;
    let info = decoder
        .info(source)
        .context(t("gpui.ui.cannot_play_this_file"))?;
    job.ensure_active().map_err(anyhow::Error::msg)?;
    probe_metadata(source, info)
}

/// Converts the native metadata to the JSON shape the import UI and the
/// publish step already consume: seconds, nullable dimensions.
fn probe_metadata(source: &Path, info: crate::video_loader::abi::Info) -> Result<Value> {
    let seconds = info.duration_ms as f64 / 1000.;
    anyhow::ensure!(
        seconds.is_finite() && seconds > 0.,
        t("gpui.ui.the_duration_of_this_media_is_unavailable")
    );
    Ok(json!({
        "source": source,
        "duration": seconds,
        "width": (info.width > 0).then(|| info.width.min(16384)),
        "height": (info.height > 0).then(|| info.height.min(16384)),
    }))
}

/// Parses `ss`, `mm:ss` or `hh:mm:ss` (comma decimals accepted) and validates a
/// bounded window. Shared by the chat-video download range and the board
/// download range; the board's local cut has its own minimum and maximum.
pub fn range(start: &str, end: &str, max_seconds: f64) -> Result<(f64, f64)> {
    fn seconds(text: &str) -> Option<f64> {
        let parts: Vec<&str> = text.trim().split(':').collect();
        if parts.is_empty() || parts.len() > 3 {
            return None;
        }
        let mut total = 0.;
        for (index, part) in parts.iter().enumerate() {
            let value: f64 = part.replace(',', ".").parse().ok()?;
            if !value.is_finite() || value < 0. || (index > 0 && value >= 60.) {
                return None;
            }
            total = total * 60. + value;
        }
        Some(total)
    }
    let start = seconds(start).context(t("gpui.ui.invalid_start_enter_seconds_or_mm_ss"))?;
    let end = seconds(end).context(t("gpui.ui.invalid_end_enter_seconds_or_mm_ss"))?;
    anyhow::ensure!(
        end > start && end - start <= max_seconds,
        crate::i18n::args(
            "gpui.clipDurationLimit",
            &[("seconds", max_seconds.to_string())]
        )
    );
    Ok((start, end))
}

/// Où l'utilisateur a pris le média. Tauri choisit explicitement l'un **ou**
/// l'autre ; le port suit la même règle et ne devine jamais.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceMode {
    #[default]
    File,
    Url,
}

impl SourceMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::File => "file",
            Self::Url => "url",
        }
    }
}

/// Origine **affichée** d'une source, distincte du mode technique.
///
/// Tauri ne montre jamais « fichier » ou « lien » après coup : il montre le
/// nom de la source, et la modale lien se ferme sur la source téléchargée.
/// Le port garde donc cette information à part : après un téléchargement, le
/// mode technique redevient `File` (une seule source stagée part au backend,
/// jamais deux), mais l'interface sait encore que ce fichier vient d'un lien
/// et affiche son titre et son adresse.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImportOrigin {
    #[default]
    None,
    File,
    Link,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImportPhase {
    #[default]
    Idle,
    Choosing,
    Analyzing,
    Downloading,
    Cutting,
    Installing,
    Preparing,
    Ready,
    Publishing,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImportIntent {
    #[default]
    None,
    /// Le clic « Envoyer » : une préparation au plus, puis une publication.
    Send,
    /// « Tester chez moi » : préparation locale puis écoute, jamais Matrix.
    Test,
}

/// Intention en attente d'une préparation, corrélée au job qui la sert et à
/// l'empreinte exacte de la sélection demandée. Consommée une seule fois :
/// un résultat d'un autre job, ou pour une autre plage/source, ne la reprend
/// jamais.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ImportPending {
    pub intent: ImportIntent,
    pub job: u64,
    pub fingerprint: String,
}

/// Clic « Télécharger » sans analyse préalable : il ne vaut que pour la sonde
/// qu'il a lancée (`job`) et pour l'adresse demandée. Distinct d'`ImportPending`
/// (Envoyer/Tester) : cette intention ne prépare ni ne publie rien, elle
/// enchaîne un téléchargement quand l'analyse revient.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UrlDownloadIntent {
    pub job: u64,
    pub url: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TimeRange {
    pub start: f64,
    pub end: f64,
}

/// État d'un ajout de board, stocké dans `overlay.data["draft"]`.
///
/// Il porte la source stagée, la plage de téléchargement (grossière, propre aux
/// longues sources) et la plage de découpe locale, le clip préparé et le job en
/// cours. Le formulaire ne garde que les métadonnées (nom, catégorie, emoji,
/// gain) et les bornes texte que le découpeur remplacera au lot 3/4.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ImportDraft {
    pub mode: SourceMode,
    /// Origine visible : vide, fichier local ou lien téléchargé. Après un
    /// téléchargement, `mode` est `File` (technique) mais `origin` reste
    /// `Link` avec `origin_url`/`origin_title` pour l'affichage et l'infobulle.
    pub origin: ImportOrigin,
    pub origin_url: Option<String>,
    pub origin_title: Option<String>,
    pub account: String,
    pub board: String,
    pub job: Option<u64>,
    /// Copie privée de la source choisie (`cache/imports/source-<uuid>.<ext>`).
    pub source_staged: Option<String>,
    pub source_name: Option<String>,
    pub source_size: u64,
    pub source_mime: String,
    pub url: Option<String>,
    pub title: Option<String>,
    pub duration: Option<f64>,
    /// yt-dlp présent ? `None` tant que la détection n'a pas répondu.
    pub installed: Option<bool>,
    /// Analyse yt-dlp de l'URL : titre, durée, formats vidéo et poids audio.
    pub info: Option<crate::chat_video::Info>,
    /// Qualité choisie pour un mème (hauteur en pixels, 0 = originale).
    pub height: Option<u32>,
    /// Fenêtre de téléchargement pour une source longue ; jamais la découpe.
    pub download_range: Option<TimeRange>,
    /// Fenêtre publiée (<= 20 s son, <= 10 s mème).
    pub clip_range: Option<TimeRange>,
    pub prepared_key: Option<String>,
    /// Intention du dernier clic (Envoyer/Tester) en attente de la
    /// préparation qu'elle a lancée. Jamais reportée sur une autre sélection.
    pub pending: Option<ImportPending>,
    /// Clic « Télécharger » en attente de sa propre sonde : le téléchargement
    /// part quand l'analyse revient, si l'adresse n'a pas changé.
    pub download_intent: Option<UrlDownloadIntent>,
    pub phase: ImportPhase,
    pub progress: Option<u8>,
    /// Requête annulable du job en cours (`CancelOperation`).
    pub cancel: Option<u64>,
    /// Instagram a refusé la sonde anonyme : le choix du navigateur s'affiche.
    pub login_required: bool,
    /// Navigateur choisi (identifiant yt-dlp) et URL canonique pour laquelle
    /// il a été consenti ; `browser_verified` quand sa sonde a abouti. Un
    /// téléchargement ne réutilise le navigateur que pour cette même URL.
    pub browser: Option<String>,
    pub browser_url: Option<String>,
    pub browser_verified: bool,
    pub browser_probe: Option<u64>,
    /// « Avancé » déplié dans le panneau navigateur (profil).
    pub browser_advanced: bool,
    /// yt-dlp en retard (installé, dernière) après un échec ordinaire.
    pub ytdlp_update: Option<(String, String)>,
    pub freshness_job: Option<u64>,
    /// Sonde à relancer quand la mise à jour de yt-dlp aura abouti.
    pub retry_after_install: Option<String>,
}

impl ImportDraft {
    pub fn new(account: impl Into<String>, board: impl Into<String>) -> Self {
        Self {
            account: account.into(),
            board: board.into(),
            ..Default::default()
        }
    }

    pub fn from_value(value: &Value) -> Self {
        serde_json::from_value(value.clone()).unwrap_or_default()
    }

    /// Oublie le refus Instagram, le navigateur consenti et la mise à jour
    /// proposée : ils ne valaient que pour l'adresse précédente.
    pub fn clear_link_recovery(&mut self) {
        self.login_required = false;
        self.browser = None;
        self.browser_url = None;
        self.browser_verified = false;
        self.browser_probe = None;
        self.ytdlp_update = None;
        self.freshness_job = None;
        self.retry_after_install = None;
    }

    pub fn value(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }

    /// Change de mode en oubliant l'autre source : un import ne part jamais
    /// sur deux sources, et l'interface ne montre que le champ choisi.
    pub fn set_mode(&mut self, mode: SourceMode) {
        self.mode = mode;
        self.clear_source();
        self.clear_origin();
        self.url = None;
        self.title = None;
        self.duration = None;
        self.info = None;
        self.height = None;
        self.download_range = None;
    }

    pub fn clear_origin(&mut self) {
        self.origin = ImportOrigin::None;
        self.origin_url = None;
        self.origin_title = None;
    }

    pub fn clear_source(&mut self) {
        self.source_staged = None;
        self.source_name = None;
        self.source_size = 0;
        self.source_mime.clear();
        self.clear_prepared();
    }

    pub fn clear_prepared(&mut self) {
        self.prepared_key = None;
        self.clip_range = None;
        // Une intention sans clip n'a plus rien à reprendre : la sélection a
        // changé ou la préparation a été abandonnée. Un téléchargement direct
        // en attente de sonde tombe avec elle.
        self.pending = None;
        self.download_intent = None;
        self.phase = ImportPhase::Idle;
        self.progress = None;
        self.job = None;
        self.cancel = None;
    }

    /// Consomme l'intention si — et seulement si — elle appartient à cette
    /// sonde. L'appelant vérifie en plus l'empreinte rendue par la préparation.
    pub fn take_pending(&mut self, job: u64) -> Option<ImportPending> {
        if self
            .pending
            .as_ref()
            .is_some_and(|pending| pending.job == job)
        {
            self.pending.take()
        } else {
            None
        }
    }

    /// Consomme l'intention de téléchargement direct pour cette sonde. Un
    /// résultat, même refusé par les gardes 40 Mo/plage, la consomme : un clic
    /// ne produit jamais deux téléchargements. `url` est l'adresse courante du
    /// brouillon ; une adresse changée ne rend rien.
    pub fn take_download_intent(&mut self, job: u64, url: Option<&str>) -> Option<UrlDownloadIntent> {
        if self
            .download_intent
            .as_ref()
            .is_none_or(|intent| intent.job != job)
        {
            return None;
        }
        let intent = self.download_intent.take()?;
        (Some(intent.url.as_str()) == url).then_some(intent)
    }
}

/// Secondes arrondies au millième, comme la plage visible (`trim_seconds`).
fn fingerprint_seconds(seconds: f64) -> String {
    format!("{:.3}", (seconds * 1000.).round() / 1000.)
}

/// Empreinte de ce qui produit un clip : type, source stagée ou URL et plage
/// au millième. Deux sélections de même empreinte réutilisent le même clip ;
/// toute autre différence impose une préparation.
pub fn import_fingerprint(
    meme: bool,
    source_staged: Option<&str>,
    url: Option<&str>,
    range: TimeRange,
) -> String {
    format!(
        "{}|{}|{}|{}|{}",
        if meme { "meme" } else { "sound" },
        source_staged.unwrap_or(""),
        url.unwrap_or(""),
        fingerprint_seconds(range.start),
        fingerprint_seconds(range.end)
    )
}

/// Empreinte de l'écho `import_fields` du backend, relue avec la même règle.
/// Un écho dont la source ou la plage diffère n'est pas le clip demandé.
pub fn import_fields_fingerprint(meme: bool, fields: &Value) -> Option<String> {
    if fields["meme"].as_bool().unwrap_or(meme) != meme {
        return None;
    }
    let start = parse_seconds(fields["start"].as_str()?)?;
    let end = parse_seconds(fields["end"].as_str()?)?;
    let source = fields["source_staged"].as_str().filter(|path| !path.is_empty());
    let url = fields["url"].as_str().filter(|url| !url.is_empty());
    Some(import_fingerprint(
        meme,
        source,
        url,
        TimeRange { start, end },
    ))
}

pub const SOUND_MIN_SECONDS: f64 = 0.3;
pub const MEME_MIN_SECONDS: f64 = 0.5;
pub const SOUND_MAX_SECONDS: f64 = 20.;
pub const MEME_MAX_SECONDS: f64 = 10.;
pub const SOUND_NAME_LIMIT: usize = 60;
pub const MEME_NAME_LIMIT: usize = 40;
pub const SOUND_KEEP_ORIGINAL_BYTES: u64 = 1024 * 1024;
pub const SOUND_INPUT_MAX_BYTES: u64 = 30 * 1024 * 1024;
/// Tauri n'analyse/décode jamais une piste audio téléchargée de plus de
/// 40 Mo (blow-up RAM de la forme d'onde). Le port applique la même borne au
/// fichier réellement téléchargé et à l'estimation yt-dlp.
pub const SOUND_URL_MAX_BYTES: u64 = 40 * 1024 * 1024;
/// Au-delà de cinq minutes, Tauri exige une plage de téléchargement.
pub const URL_RANGE_THRESHOLD_SECONDS: f64 = 5. * 60.;
/// Garde de téléchargement vidéo d'un mème, avant découpe locale.
pub const MEME_URL_MAX_BYTES: u64 = 256 * 1024 * 1024;

pub fn clip_limits(meme: bool) -> (f64, f64) {
    if meme {
        (MEME_MIN_SECONDS, MEME_MAX_SECONDS)
    } else {
        (SOUND_MIN_SECONDS, SOUND_MAX_SECONDS)
    }
}

pub fn name_limit(meme: bool) -> usize {
    if meme {
        MEME_NAME_LIMIT
    } else {
        SOUND_NAME_LIMIT
    }
}

fn parse_seconds(text: &str) -> Option<f64> {
    let parts: Vec<&str> = text.trim().split(':').collect();
    if parts.is_empty() || parts.len() > 3 {
        return None;
    }
    let mut total = 0.;
    for (index, part) in parts.iter().enumerate() {
        let value: f64 = part.replace(',', ".").parse().ok()?;
        if !value.is_finite() || value < 0. || (index > 0 && value >= 60.) {
            return None;
        }
        total = total * 60. + value;
    }
    Some(total)
}

/// Valide la fenêtre **publiée** : minimum et maximum propres à la board,
/// `end > start`, valeurs finies. Ne connaît pas la durée de la source (voir
/// [`validate_clip_against_source`]).
pub fn clip_range(start: &str, end: &str, meme: bool) -> Result<(f64, f64)> {
    let start = parse_seconds(start).context(t("gpui.ui.invalid_start_enter_seconds_or_mm_ss"))?;
    let end = parse_seconds(end).context(t("gpui.ui.invalid_end_enter_seconds_or_mm_ss"))?;
    let (minimum, maximum) = clip_limits(meme);
    anyhow::ensure!(end > start, t("gpui.importInvalidRange"));
    anyhow::ensure!(
        end - start >= minimum - 1e-9,
        crate::i18n::args(
            "gpui.importClipTooShort",
            &[("seconds", minimum.to_string())]
        )
    );
    anyhow::ensure!(
        end - start <= maximum + 1e-9,
        crate::i18n::args(
            "gpui.clipDurationLimit",
            &[("seconds", maximum.to_string())]
        )
    );
    Ok((start, end))
}

/// La fenêtre publiée doit tenir dans la source analysée.
pub fn validate_clip_against_source(start: f64, end: f64, source_duration: f64) -> Result<()> {
    anyhow::ensure!(
        source_duration.is_finite() && source_duration > 0.,
        t("gpui.ui.the_duration_of_this_media_is_unavailable")
    );
    anyhow::ensure!(
        start < source_duration && end <= source_duration + 0.1,
        t("gpui.importOutsideSource")
    );
    Ok(())
}

/// Fenêtre de **téléchargement** (source longue) : pas de minimum de clip, pas
/// de plafond de 20 s/10 s, seulement l'ordre et la durée connue de la source.
pub fn source_range(start: &str, end: &str, source_duration: f64) -> Result<(f64, f64)> {
    let start = parse_seconds(start).context(t("gpui.ui.invalid_start_enter_seconds_or_mm_ss"))?;
    let end = parse_seconds(end).context(t("gpui.ui.invalid_end_enter_seconds_or_mm_ss"))?;
    anyhow::ensure!(end > start, t("gpui.importInvalidRange"));
    anyhow::ensure!(
        end <= source_duration + 0.1,
        t("gpui.importOutsideSource")
    );
    Ok((start, end))
}

/// La découpe locale doit rester dans la plage de téléchargement annoncée.
pub fn clip_inside_download(start: f64, end: f64, download: TimeRange) -> bool {
    start >= download.start - 1e-6 && end <= download.end + 1e-6
}

/// Tauri : une source de plus de cinq minutes exige une plage explicite, même
/// si le port télécharge ensuite tout le média (aucun `--download-sections`).
pub fn url_needs_range(duration: f64) -> bool {
    duration.is_finite() && duration > URL_RANGE_THRESHOLD_SECONDS
}

/// Plage de téléchargement saisie dans la carte lien. `None` quand la source
/// est courte et que les deux champs sont vides ; une seule borne ou une plage
/// invalide est refusée.
pub fn url_download_range(
    duration: f64,
    start: &str,
    end: &str,
    required: bool,
) -> Result<Option<TimeRange>> {
    if start.trim().is_empty() && end.trim().is_empty() && !required {
        return Ok(None);
    }
    anyhow::ensure!(
        !start.trim().is_empty() && !end.trim().is_empty(),
        t("gpui.importInvalidRange")
    );
    let (start, end) = source_range(start, end, duration)?;
    Ok(Some(TimeRange { start, end }))
}

/// La garde 40 Mo de Tauri s'applique à la piste audio téléchargée, pas au
/// fichier local choisi (borne 30 Mo distincte, `SOUND_INPUT_MAX_BYTES`).
pub fn url_sound_size_allowed(bytes: u64) -> bool {
    bytes <= SOUND_URL_MAX_BYTES
}

/// Taille estimée d'un format pour la fenêtre demandée (la source entière
/// reste téléchargée ; l'estimation sert à annoncer le coût réel).
pub fn url_format_size(size: u64, duration: f64, range: Option<TimeRange>) -> u64 {
    match range {
        Some(range) if duration.is_finite() && duration > 0. => {
            let share = ((range.end - range.start) / duration).clamp(0., 1.);
            (size as f64 * share).round() as u64
        }
        _ => size,
    }
}

/// Nom de fichier de la source stagée : titre nettoyé, extension conservée.
pub fn source_file_name(title: &str, extension: &str, meme: bool) -> String {
    let stem: String = title
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '/' | '\\'))
        .take(80)
        .collect();
    let stem = stem.trim();
    let stem = if stem.is_empty() {
        if meme { "video" } else { "audio" }
    } else {
        stem
    };
    format!("{stem}.{extension}")
}

pub fn is_full_window(start: f64, end: f64, source_duration: f64) -> bool {
    start <= 0.05 && (end - source_duration).abs() < 0.05
}

/// Règle Tauri : un clip déjà complet, court et léger garde ses octets et son
/// format d'origine ; seul le reste est réencodé en Opus.
pub fn keep_original(
    full_window: bool,
    clip_seconds: f64,
    source_bytes: u64,
    max_seconds: f64,
    max_bytes: u64,
) -> bool {
    full_window
        && clip_seconds.is_finite()
        && clip_seconds <= max_seconds + 0.05
        && source_bytes <= max_bytes
}

/// Nom par défaut depuis le fichier, tronqué à la limite de la board.
pub fn auto_name(file_name: &str, meme: bool) -> String {
    Path::new(file_name)
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .chars()
        .take(name_limit(meme))
        .collect()
}

/// Nom publié : un son exige un nom, un mème vide devient « meme » (Tauri) ;
/// la limite est refusée plutôt que tronquée en silence à l'envoi.
pub fn published_name(meme: bool, raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        anyhow::ensure!(meme, t("gpui.importNameRequired"));
        return Ok("meme".into());
    }
    let limit = name_limit(meme);
    anyhow::ensure!(
        trimmed.chars().count() <= limit,
        crate::i18n::args("gpui.importNameTooLong", &[("limit", limit.to_string())])
    );
    Ok(trimmed.to_owned())
}

pub fn mime_for_extension(extension: &str, meme: bool) -> &'static str {
    match extension.to_ascii_lowercase().as_str() {
        "mp3" => "audio/mpeg",
        "ogg" | "opus" => "audio/ogg",
        "wav" => "audio/wav",
        "m4a" | "aac" => "audio/mp4",
        "flac" => "audio/flac",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "mkv" => "video/x-matroska",
        "webm" if meme => "video/webm",
        "webm" => "audio/webm",
        _ => "application/octet-stream",
    }
}

fn create_private_folder(folder: &Path) -> Result<()> {
    std::fs::create_dir_all(folder)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Étape d'un import de board depuis une URL. `Detect`/`Install`/`Probe` sont
/// les mêmes que dans le chat ; `Download*` réutilise `ytdlp` et le module
/// vidéo natif, jamais un second téléchargeur.
#[derive(Clone, Debug)]
pub enum BoardUrlStep {
    Detect,
    Install,
    /// yt-dlp en retard sur la dernière version ? Ne bloque pas le dialogue.
    Freshness,
    Probe {
        url: String,
    },
    /// Sonde Instagram consentie d'un clic sur un navigateur, comme le chat.
    ProbeBrowser {
        url: String,
        browser: crate::video_browser::BrowserAccess,
    },
    DownloadAudio {
        url: String,
        title: String,
        range: Option<TimeRange>,
        browser: Option<crate::video_browser::BrowserAccess>,
    },
    DownloadVideo {
        url: String,
        height: u32,
        range: Option<TimeRange>,
        title: String,
        duration: f64,
        browser: Option<crate::video_browser::BrowserAccess>,
    },
}

/// Source téléchargée, encore possédée par le backend. Si l'interface ne
/// l'adopte pas (fenêtre fermée, autre URL, autre job), le fichier stagé est
/// supprimé : aucune réponse tardive ne remplace le brouillon courant.
pub struct BoardSource {
    pub staged: PathBuf,
    pub name: String,
    pub title: String,
    /// Adresse d'origine, conservée pour l'affichage et l'infobulle après
    /// adoption ; le payload de préparation/publication n'en porte aucune.
    pub url: String,
    pub size: u64,
    pub mime: String,
    pub duration: f64,
    keep: bool,
}

impl BoardSource {
    pub fn adopt(mut self) -> Self {
        self.keep = true;
        self
    }
}

impl Drop for BoardSource {
    fn drop(&mut self) {
        if !self.keep {
            let _ = std::fs::remove_file(&self.staged);
        }
    }
}

/// Garde de provenance d'un fichier de travail : il possède le chemin dès
/// avant l'écriture/copie/renommage et ne le rend qu'au propriétaire final
/// (`BoardSource` ou brouillon). Tout `?` ou panique entre les deux laisse
/// zéro fichier, y compris une copie partielle.
struct OwnedTemp {
    path: PathBuf,
    keep: bool,
}

impl OwnedTemp {
    fn new(path: PathBuf) -> Self {
        Self { path, keep: false }
    }

    fn path(&self) -> &Path {
        &self.path
    }

    /// Transfère la propriété au fichier retourné ; le garde ne supprime plus.
    fn keep(mut self) -> PathBuf {
        self.keep = true;
        std::mem::take(&mut self.path)
    }
}

impl Drop for OwnedTemp {
    fn drop(&mut self) {
        if !self.keep {
            remove_import_file(&self.path);
        }
    }
}

/// `remove_file` borné aux verrous transitoires de Windows (antivirus,
/// indexeur). Sous Linux, unlink d'un fichier ouvert réussit et la boucle
/// s'arrête au premier essai. Retourne `true` quand le chemin n'existe plus.
fn remove_import_file(path: &Path) -> bool {
    for attempt in 0..3 {
        match std::fs::remove_file(path) {
            Ok(()) => return true,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return true,
            Err(error)
                if error.kind() == std::io::ErrorKind::PermissionDenied && attempt < 2 =>
            {
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(error) => {
                log::debug!("import temporaire non supprimé ({path:?}) : {error}");
                return false;
            }
        }
    }
    false
}

/// Vrai seulement quand l'absence est **établie** : `NotFound`. Un refus de
/// permission (ou toute autre erreur) ne prouve rien et ne doit jamais faire
/// croire que le chemin a disparu.
fn certainly_absent(path: &Path) -> bool {
    std::fs::symlink_metadata(path)
        .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
}

/// Même règle pour un dossier de travail privé, avec le même confinement :
/// seul un dossier directement sous `cache/imports` peut être retiré, jamais
/// le cache lui-même ni un dossier d'une autre instance.
fn remove_import_directory(folder: &Path, path: &Path) -> bool {
    let Ok(folder) = folder.canonicalize() else {
        return false;
    };
    let Ok(path) = path.canonicalize() else {
        return certainly_absent(path);
    };
    if path.parent() != Some(folder.as_path()) {
        log::debug!("dossier de travail hors import refusé : {path:?}");
        return false;
    }
    for attempt in 0..3 {
        match std::fs::remove_dir_all(&path) {
            Ok(()) => return true,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return true,
            Err(error)
                if error.kind() == std::io::ErrorKind::PermissionDenied && attempt < 2 =>
            {
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(error) => {
                log::debug!("dossier de travail non supprimé ({path:?}) : {error}");
                return false;
            }
        }
    }
    false
}

/// Supprime un temporaire d'import **sans passer par la file d'actions** :
/// utilisable pendant `Drop`, quand le backend a déjà fermé ses événements.
/// Même confinement que `discard_import` : le chemin doit être un fichier de
/// `cache/imports` (vignette dérivée du même nom comprise) ou un dossier de
/// travail privé directement sous `cache/imports`. Retourne `true` quand tout
/// a disparu ; un échec laisse la propriété à l'appelant.
pub(crate) fn discard_import_file_sync(folder: &Path, path: &str) -> bool {
    let candidate = Path::new(path);
    if candidate.is_dir() {
        return remove_import_directory(folder, candidate);
    }
    let Ok(path) = local_import_file(folder, path) else {
        // Un chemin déjà absent est relâché ; un refus de permission ou un
        // chemin hors dossier garde la responsabilité.
        return certainly_absent(candidate);
    };
    let mut removed = true;
    if let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) {
        for extension in ["webp", "jpg"] {
            let thumbnail = path.with_file_name(format!("{stem}_apercu.{extension}"));
            if let Ok(checked) = local_import_file(folder, thumbnail.to_string_lossy().as_ref()) {
                removed &= remove_import_file(&checked);
            }
        }
    }
    removed & remove_import_file(&path)
}

/// Point d'observation des tests de préparation : permet de fermer le
/// registre entre l'écriture réelle des fichiers et leur enregistrement, sans
/// dépendre du temps. Compilé uniquement pour les tests.
#[cfg(test)]
pub(crate) mod prepare_probe {
    use crate::sync_ext::LockExt;
    use std::path::{Path, PathBuf};
    use std::sync::{mpsc, Mutex, OnceLock};
    use std::time::Duration;

    pub(crate) struct Probe {
        written: mpsc::Sender<PathBuf>,
        release: mpsc::Receiver<()>,
    }

    fn slot() -> &'static Mutex<Option<Probe>> {
        static SLOT: OnceLock<Mutex<Option<Probe>>> = OnceLock::new();
        SLOT.get_or_init(|| Mutex::new(None))
    }

    pub(crate) fn install(written: mpsc::Sender<PathBuf>, release: mpsc::Receiver<()>) {
        *slot().lock().unwrap_or_else(|error| error.into_inner()) = Some(Probe { written, release });
    }

    /// Signale le dossier de travail au test et attend sa libération.
    pub(crate) fn reach(work: &Path) {
        let probe = slot().lock_or_recover().take();
        let Some(probe) = probe else { return };
        let _ = probe.written.send(work.to_path_buf());
        let _ = probe.release.recv_timeout(Duration::from_secs(30));
    }
}

/// Chemins exacts créés par les imports de cette instance. `close` les
/// supprime synchroniquement à la sortie ; un résultat tardif enregistré
/// après la fermeture est supprimé au moment de son enregistrement. Aucun
/// balayage de dossier : seuls les chemins enregistrés sont concernés.
pub(crate) struct ImportTemps {
    closed: AtomicBool,
    paths: std::sync::Mutex<HashSet<PathBuf>>,
}

impl ImportTemps {
    pub(crate) fn new() -> Self {
        Self {
            closed: AtomicBool::new(false),
            paths: std::sync::Mutex::new(HashSet::new()),
        }
    }

    /// Enregistre un fichier **après** son écriture. Retourne `false` quand la
    /// fermeture a déjà commencé : le fichier a été supprimé, ou reste
    /// enregistré (pour une fermeture ultérieure) quand la suppression a
    /// échoué, et l'appelant ne doit rien envoyer à l'interface.
    pub(crate) fn register(&self, folder: &Path, path: &Path) -> bool {
        if self.closed.load(Ordering::Acquire) {
            // Supprimer d'abord : un échec garde le chemin enregistré pour la
            // prochaine fermeture au lieu de laisser un fichier orphelin.
            self.discard_owned(folder, path);
            return false;
        }
        self.paths.lock_or_recover().insert(path.to_path_buf());
        if self.closed.load(Ordering::Acquire) {
            // Croisement avec `close` : même règle, la suppression décide de
            // la responsabilité, jamais l'ordre d'insertion.
            self.discard_owned(folder, path);
            return false;
        }
        true
    }

    /// Le brouillon a supprimé le fichier lui-même : ne plus le posséder.
    pub(crate) fn forget(&self, path: &Path) {
        self.paths.lock_or_recover().remove(path);
    }

    /// Supprime un chemin possédé et ne relâche la responsabilité que si le
    /// fichier a disparu (suppression réussie ou `NotFound` certain). Un échec
    /// le laisse (ou le remet) enregistré pour la prochaine fermeture.
    fn discard_owned(&self, folder: &Path, path: &Path) {
        let gone = path
            .to_str()
            .map(|text| discard_import_file_sync(folder, text))
            .unwrap_or(false);
        if gone {
            self.forget(path);
        } else {
            self.paths.lock_or_recover().insert(path.to_path_buf());
        }
    }

    /// Rollback des cibles déjà promues : chacune suit la règle de propriété
    /// de `discard_owned` (une suppression refusée reste possédée).
    fn rollback_promoted(&self, folder: &Path, promoted: &[PathBuf]) {
        for target in promoted {
            self.discard_owned(folder, target);
        }
    }

    /// Vrai dès que la fermeture a commencé : une promotion ou un résultat
    /// tardif doit alors être abandonné sans erreur pour l'interface.
    pub(crate) fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }

    /// Ferme le registre puis supprime tous les chemins encore possédés.
    /// Un chemin dont la suppression échoue reste possédé (nouvel essai lors
    /// d'un prochain `close`) et n'est pas compté comme supprimé.
    pub(crate) fn close(&self, folder: &Path) -> usize {
        self.closed.store(true, Ordering::Release);
        let paths: Vec<PathBuf> = {
            let mut owned = self
                .paths
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            owned.drain().collect()
        };
        let mut removed = 0;
        for path in &paths {
            let gone = path
                .to_str()
                .map(|text| discard_import_file_sync(folder, text))
                .unwrap_or(false);
            if gone {
                removed += 1;
            } else {
                self.paths.lock_or_recover().insert(path.clone());
            }
        }
        removed
    }

    /// Déplace un fichier du dossier de travail privé vers `cache/imports`
    /// **sous le verrou du registre** : `close` ne peut pas vider les chemins
    /// entre le contrôle de `closed` et le renommage. Retourne le chemin
    /// final, désormais possédé, ou `None` si la fermeture a déjà commencé
    /// (la source reste alors dans le dossier de travail, possédé lui aussi).
    pub(crate) fn promote(&self, folder: &Path, path: &Path) -> Option<PathBuf> {
        let name = path.file_name()?;
        let target = folder.join(name);
        let mut owned = self
            .paths
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if self.closed.load(Ordering::Acquire) {
            return None;
        }
        if std::fs::rename(path, &target).is_err() {
            return None;
        }
        owned.insert(target.clone());
        Some(target)
    }
}

pub enum BoardUrlOutcome {
    Ready { installed: bool },
    Freshness(Option<crate::tools::YtdlpUpdate>),
    Info(crate::chat_video::Info),
    Source(BoardSource),
}

/// Copie la source choisie dans `cache/imports/source-<uuid>.<ext>` en 0600.
/// L'original de l'utilisateur n'est jamais déplacé ni supprimé.
pub fn stage_source(folder: &Path, original: &Path) -> Result<PathBuf> {
    create_private_folder(folder)?;
    let extension = original
        .extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| extension.to_ascii_lowercase())
        .filter(|extension| {
            !extension.is_empty()
                && extension.len() <= 12
                && extension
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric())
        })
        .unwrap_or_else(|| "bin".into());
    let staged = OwnedTemp::new(folder.join(format!(
        "source-{}.{}",
        uuid::Uuid::new_v4(),
        extension
    )));
    std::fs::copy(original, staged.path())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Err(error) =
            std::fs::set_permissions(staged.path(), std::fs::Permissions::from_mode(0o600))
        {
            return Err(error.into());
        }
    }
    Ok(staged.keep())
}

/// Un chemin de travail du profil : soit un clip préparé, soit une source
/// stagée. Refuse tout fichier hors de `cache/imports`.
pub fn local_import_file(folder: &Path, path: &str) -> Result<PathBuf> {
    let path = PathBuf::from(path).canonicalize()?;
    anyhow::ensure!(
        path.is_file() && path.parent() == Some(folder.canonicalize()?.as_path()),
        t("gpui.ui.the_clip_does_not_belong_to_this_profile")
    );
    Ok(path)
}

/// Télécharge la piste audio entière (yt-dlp sans option ffmpeg), applique la
/// garde 40 Mo sur le fichier réel, puis découpe la plage demandée avec le
/// module natif. Aucun `--download-sections` : le coût est le téléchargement
/// complet, jamais une section réseau.
#[allow(clippy::too_many_arguments)]
fn download_audio_source(
    job: &MediaJob,
    folder: &Path,
    executable: &str,
    url: &str,
    title: &str,
    range: Option<TimeRange>,
    browser: Option<&crate::video_browser::BrowserAccess>,
    progress: impl Fn(&'static str, u64) + Send + Sync + Clone + 'static,
) -> Result<BoardSource> {
    create_private_folder(folder)?;
    let work = tempfile::Builder::new()
        .prefix("board-url-")
        .tempdir_in(folder)?;
    let send = progress.clone();
    let callback: crate::ytdlp::PercentCallback =
        std::sync::Arc::new(move |percent| send("download", percent));
    progress("download", 0);
    let audio = crate::ytdlp::audio_with(
        job,
        executable,
        url,
        work.path(),
        "40M",
        Some(callback),
        browser,
    )
    .map_err(|error| {
        let text = error.to_string();
        if text.contains("max-filesize") || text.contains("larger than") {
            anyhow::anyhow!(t("gpui.urlSoundTooLarge"))
        } else {
            error
        }
    })?;
    let size = std::fs::metadata(&audio)?.len();
    anyhow::ensure!(url_sound_size_allowed(size), t("gpui.urlSoundTooLarge"));
    let full = probe(job, &audio)?;
    let source_duration = full["duration"].as_f64().unwrap_or_default();
    let cut = range.filter(|range| !is_full_window(range.start, range.end, source_duration));
    let (staged, duration) = match cut {
        Some(range) => {
            let module = crate::video_loader::available()
                .context(t("gpui.ui.native_video_module_required"))?;
            let output = OwnedTemp::new(folder.join(format!(
                "source-{}.ogg",
                uuid::Uuid::new_v4()
            )));
            progress("cut", 0);
            module
                .encode_audio(
                    &audio,
                    output.path(),
                    "opus",
                    64,
                    (range.start * 1000.).round() as u64,
                    ((range.end - range.start) * 1000.).round() as u64,
                    job.cancellation(),
                )
                .context(t("gpui.ui.cannot_decode_this_sound"))?;
            progress("cut", 100);
            let info = probe(job, output.path())?;
            (output.keep(), info["duration"].as_f64().unwrap_or_default())
        }
        None => {
            let staged = stage_source(folder, &audio)?;
            (staged, source_duration)
        }
    };
    let extension = staged
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or("ogg")
        .to_ascii_lowercase();
    let metadata = std::fs::metadata(&staged)?;
    Ok(BoardSource {
        name: source_file_name(title, &extension, false),
        title: if title.trim().is_empty() {
            t("extAudio.download").to_owned()
        } else {
            title.trim().to_owned()
        },
        url: url.to_owned(),
        staged,
        size: metadata.len(),
        mime: mime_for_extension(&extension, false).to_owned(),
        duration,
        keep: false,
    })
}

/// Télécharge une vidéo de mème en réutilisant l'orchestration du chat
/// (`chat_video::download` : formats yt-dlp, assemblage et découpe par le
/// module natif), puis déplace la source dans `cache/imports` pour la board.
fn download_video_source(
    job: &MediaJob,
    directory: &Path,
    folder: &Path,
    executable: &str,
    owner: String,
    url: &str,
    height: u32,
    range: Option<TimeRange>,
    title: &str,
    duration: f64,
    browser: Option<crate::video_browser::BrowserAccess>,
    progress: impl Fn(&'static str, u64) + Send + Sync + Clone + 'static,
) -> Result<BoardSource> {
    let step = match browser {
        Some(browser) => crate::chat_video::Step::DownloadBrowser {
            url: url.to_owned(),
            height,
            range: range.map(|range| (range.start, range.end)),
            title: title.to_owned(),
            duration,
            browser,
        },
        None => crate::chat_video::Step::Download {
            url: url.to_owned(),
            height,
            range: range.map(|range| (range.start, range.end)),
            title: title.to_owned(),
            duration,
        },
    };
    let owned = crate::chat_video::download(
        job,
        directory,
        owner,
        step,
        MEME_URL_MAX_BYTES,
        executable,
        progress,
    )?;
    let file = owned.adopt();
    create_private_folder(folder)?;
    adopt_video_source(job, folder, &file, title, url)
}

/// Déplace (ou copie) la source déjà téléchargée dans `cache/imports`, la
/// sonde puis la transfère à `BoardSource`. Les deux gardes de provenance sont
/// armés avant le renommage/copie : un échec de sonde, une copie partielle ou
/// une annulation ne laisse aucun `source-*` ni la source adoptée du chat.
fn adopt_video_source(
    job: &MediaJob,
    folder: &Path,
    file: &crate::composer::DraftFile,
    title: &str,
    url: &str,
) -> Result<BoardSource> {
    let extension = file
        .path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .context(t("gpui.videoNoFile"))?;
    let _source = OwnedTemp::new(file.path.clone());
    let staged = OwnedTemp::new(folder.join(format!(
        "source-{}.{}",
        uuid::Uuid::new_v4(),
        extension
    )));
    if std::fs::rename(&file.path, staged.path()).is_err() {
        std::fs::copy(&file.path, staged.path())?;
    }
    let metadata = std::fs::metadata(staged.path())?;
    let info = probe(job, staged.path())?;
    Ok(BoardSource {
        name: source_file_name(title, &extension, true),
        title: if title.trim().is_empty() {
            t("extVideo.original").to_owned()
        } else {
            title.trim().to_owned()
        },
        url: url.to_owned(),
        staged: staged.keep(),
        size: metadata.len(),
        mime: mime_for_extension(&extension, true).to_owned(),
        duration: info["duration"].as_f64().unwrap_or_default(),
        keep: false,
    })
}

impl Backend {
    /// Ferme le registre des temporaires d'import : chemins exacts supprimés
    /// synchroniquement, sans dispatch d'action. Appelé par `shutdown`.
    pub(crate) fn close_import_temps(&self) -> usize {
        self.import_temps
            .close(&self.directory.join("cache/imports"))
    }

    /// Sonde une copie déjà enregistrée. En cas d'échec (erreur de sonde ou
    /// tâche de sonde interrompue), le nettoyage suit la règle de propriété
    /// du registre, jamais l'ordre « oublier puis supprimer » : la copie est
    /// d'abord supprimée, hors du thread async, et la responsabilité n'est
    /// relâchée que si elle a réellement disparu. L'erreur rendue reste celle
    /// de la sonde.
    async fn probe_registered_staged(
        &self,
        job: MediaJob,
        folder: &Path,
        staged: &Path,
    ) -> Result<Value> {
        let source = staged.to_path_buf();
        let failure = match tokio::task::spawn_blocking(move || probe(&job, &source)).await {
            Ok(Ok(metadata)) => return Ok(metadata),
            Ok(Err(error)) => error,
            Err(error) => error.into(),
        };
        // Supprimer d'abord : le registre ne relâche la copie que si elle a
        // réellement disparu (un refus la laisse possédée pour la fermeture).
        let temps = self.import_temps.clone();
        let folder = folder.to_path_buf();
        let staged = staged.to_path_buf();
        let _ = tokio::task::spawn_blocking(move || temps.discard_owned(&folder, &staged)).await;
        Err(failure)
    }

    pub async fn media_import(
        &self,
        id: u64,
        stage: &str,
        fields: Value,
        board: Option<String>,
    ) -> Result<()> {
        let text = |key: &str| fields[key].as_str().unwrap_or_default().to_owned();
        let job = MediaJob::reserve(format!("gpui-native-{id}")).map_err(anyhow::Error::msg)?;
        let folder = self.directory.join("cache/imports");
        let meme = fields["meme"].as_bool().unwrap_or(false);
        if stage == "choose" {
            let extensions: &[&str] = if meme {
                &["mp4", "webm", "mov", "mkv", "gif", "webp"]
            } else {
                &["mp3", "wav", "ogg", "opus", "m4a", "aac", "flac", "webm"]
            };
            let Some(file) = rfd::AsyncFileDialog::new()
                .set_title(t("gpui.ui.choose_media_to_trim"))
                .add_filter(
                    if meme { "Vidéo" } else { "Audio" },
                    extensions,
                )
                .pick_file()
                .await
            else {
                self.events
                    .send(Event::Completed {
                        id,
                        data: json!({ "import_cancelled": true }),
                    })
                    .await?;
                return Ok(());
            };
            let path = file.path().to_path_buf();
            let name = file.file_name();
            let extension = path
                .extension()
                .and_then(|extension| extension.to_str())
                .map(str::to_ascii_lowercase)
                .unwrap_or_default();
            anyhow::ensure!(
                extensions.contains(&extension.as_str()),
                if meme {
                    t("gpui.importNotVideo")
                } else {
                    t("soundboard.errorNotAudio")
                }
            );
            let size = std::fs::metadata(&path)?.len();
            if !meme {
                anyhow::ensure!(size <= SOUND_INPUT_MAX_BYTES, t("gpui.importSourceTooLarge"));
            }
            let staged = stage_source(&folder, &path)?;
            // Registre de fermeture : si l'application s'arrête entre la copie
            // et l'envoi, le fichier est déjà possédé et sera supprimé.
            if !self.import_temps.register(&folder, &staged) {
                return Ok(());
            }
            let metadata = self.probe_registered_staged(job, &folder, &staged).await?;
            let mime = mime_for_extension(&extension, meme);
            let mut metadata = metadata;
            metadata["source_staged"] = json!(staged);
            metadata["source_name"] = json!(name);
            metadata["source_size"] = json!(size);
            metadata["source_mime"] = json!(mime);
            metadata["name"] = json!(auto_name(&name, meme));
            self.events
                .send(Event::Completed {
                    id,
                    data: json!({ "import": metadata }),
                })
                .await?;
            return Ok(());
        }
        if stage == "inspect-url" {
            let url = reqwest::Url::parse(&text("url"))?;
            anyhow::ensure!(
                matches!(url.scheme(), "https" | "http"),
                t("gpui.ui.choose_an_http_or_https_address")
            );
            let metadata = tokio::task::spawn_blocking(move || -> Result<Value> {
                let bytes = checked_output(&job, crate::hidden_command("yt-dlp").args(["--no-playlist", "--skip-download", "--dump-single-json", "--no-warnings", "--socket-timeout", "15", "--"]).arg(url.as_str()), 60, 2 * 1024 * 1024).context(t("gpui.ui.yt_dlp_must_be_installed_to_import_from_a_url"))?;
                let data: Value = serde_json::from_slice(&bytes)?;
                Ok(json!({
                    "url": url.as_str(),
                    "title": data["title"],
                    "duration": data["duration"],
                    "name": data["title"].as_str().map(|title| auto_name(title, meme)),
                }))
            }).await??;
            self.events
                .send(Event::Completed {
                    id,
                    data: json!({ "import": metadata }),
                })
                .await?;
            return Ok(());
        }
        // Préparation : une seule source, choisie par le mode. Un fichier en
        // mode lien (ou l'inverse) est une erreur explicite, jamais une
        // priorité silencieuse.
        let mode = text("mode");
        let staged = text("source_staged");
        let url = text("url");
        let (mode_file, mode_url) = match mode.as_str() {
            "file" => (!staged.is_empty() && url.is_empty(), false),
            "url" => (false, !url.is_empty() && staged.is_empty()),
            _ => (false, false),
        };
        anyhow::ensure!(mode_file || mode_url, t("gpui.importAmbiguousSource"));
        let (start, end) = clip_range(&text("start"), &text("end"), meme)?;
        let clip_seconds = end - start;
        create_private_folder(&folder)?;
        // Tout ce que `prepare` écrit (téléchargement préparatoire, `.part`
        // natifs, clip et vignette) vit dans un dossier de travail privé
        // possédé **avant la première écriture**. Une fermeture pendant la
        // conversion le retire sans connaître les noms des sorties.
        let work = tempfile::Builder::new()
            .prefix("prepare-")
            .tempdir_in(&folder)?;
        if !self.import_temps.register(&folder, work.path()) {
            return Ok(());
        }
        let work_path = work.keep();
        let work_worker = work_path.clone();
        let download_start = text("download_start");
        let download_end = text("download_end");
        let folder_worker = folder.clone();
        let fields_worker = fields.clone();
        let outcome = tokio::task::spawn_blocking(move || -> Result<Value> {
            let source = if mode_url {
                let url = reqwest::Url::parse(&url)?;
                anyhow::ensure!(
                    matches!(url.scheme(), "https" | "http"),
                    t("gpui.ui.an_http_or_https_address_is_required")
                );
                let directory = work_worker.join("download");
                std::fs::create_dir_all(&directory)?;
                let module = crate::video_loader::available()
                    .context(t("gpui.ui.native_video_module_required"))?;
                let source = if meme {
                    // yt-dlp only writes the streams; the native module joins
                    // them (no download-side cut, no external program).
                    let streams = crate::ytdlp::media(
                        &job,
                        "yt-dlp",
                        url.as_str(),
                        &directory,
                        "256M",
                        720,
                        None,
                    )?;
                    let source = directory.join("source.mkv");
                    let stopped = std::sync::atomic::AtomicBool::new(false);
                    module
                        .remux(
                            &streams.video,
                            streams.audio.as_deref(),
                            0,
                            0,
                            "mkv",
                            &source,
                            &stopped,
                            |_, _| {},
                        )
                        .context(t("gpui.ui.cannot_play_this_file"))?;
                    source
                } else {
                    // The whole audio track is downloaded; the native encoder
                    // cuts it with the user's clip range below. The coarse
                    // download range is a bound, not a `--download-sections`.
                    crate::ytdlp::audio(
                        &job,
                        "yt-dlp",
                        url.as_str(),
                        &directory,
                        "256M",
                        None,
                    )?
                };
                source
            } else {
                local_import_file(&folder_worker, &staged)?
            };
            let source_info = probe(&job, &source)?;
            let source_duration = source_info["duration"].as_f64().unwrap_or_default();
            validate_clip_against_source(start, end, source_duration)?;
            if !download_start.trim().is_empty() || !download_end.trim().is_empty() {
                anyhow::ensure!(
                    !download_start.trim().is_empty() && !download_end.trim().is_empty(),
                    t("gpui.importInvalidRange")
                );
                let (download_start, download_end) =
                    source_range(&download_start, &download_end, source_duration)?;
                anyhow::ensure!(
                    clip_inside_download(
                        start,
                        end,
                        TimeRange {
                            start: download_start,
                            end: download_end,
                        }
                    ),
                    t("gpui.importClipOutsideDownloadRange")
                );
            }
            let source_bytes = std::fs::metadata(&source)?.len();
            let full_window = is_full_window(start, end, source_duration);
            let kept_original = keep_original(
                full_window,
                clip_seconds,
                source_bytes,
                SOUND_MAX_SECONDS,
                SOUND_KEEP_ORIGINAL_BYTES,
            );
            let sound_extension = source
                .extension()
                .and_then(|extension| extension.to_str())
                .map(str::to_ascii_lowercase)
                .unwrap_or_else(|| "bin".into());
            let sound_output = work_worker.join(format!(
                "{}.{}",
                uuid::Uuid::new_v4(),
                if kept_original {
                    sound_extension.as_str()
                } else {
                    "ogg"
                }
            ));
            let convert = (|| -> Result<Value> {
                if meme {
                    // The module owns the whole meme policy: GIF with binary
                    // alpha, the H.264/MPEG-4 passes, the thumbnail and the
                    // 3 MiB / 480 px / 10 s bounds. No external program and no
                    // process-level preparation is involved any more.
                    let module = crate::video_loader::available()
                        .context(t("gpui.ui.native_video_module_required"))?;
                    let options = json!({
                        "start_ms": (start * 1000.).round() as u64,
                        "duration_ms": (clip_seconds * 1000.).round() as u64,
                        "max_side": crate::video_loader::abi::MEME_MAX_SIDE,
                        "max_bytes": crate::video_loader::abi::MEME_MAX_BYTES,
                        "max_duration_ms": crate::video_loader::abi::MEME_MAX_DURATION_MS,
                    });
                    let prepared = module.meme(
                        &source,
                        &work_worker,
                        &options,
                        job.cancellation(),
                        |_, _| {},
                    )?;
                    let field = |name: &str| prepared[name].clone();
                    let duration = field("duree_ms").as_f64().unwrap_or_default() / 1000.;
                    return Ok(json!({
                        "file": field("video"),
                        "mime": field("mime"),
                        "thumbnail": field("apercu"),
                        "thumbnail_mime": field("apercu_mime"),
                        "width": field("largeur"),
                        "height": field("hauteur"),
                        "duration": duration,
                        "size": field("taille"),
                        "kept_original": false,
                    }));
                }
                let kept_original = keep_original(
                    full_window,
                    clip_seconds,
                    source_bytes,
                    SOUND_MAX_SECONDS,
                    SOUND_KEEP_ORIGINAL_BYTES,
                );
                if kept_original {
                    // Tauri garde le fichier d'origine quand la fenêtre le
                    // couvre entièrement, qu'il dure <= 20 s et pèse <= 1 Mio.
                    let bytes = std::fs::read(&source)?;
                    crate::config::private_write(&sound_output, &bytes)?;
                    let mut info = probe(&job, &sound_output)?;
                    info["file"] = json!(sound_output);
                    info["mime"] = json!(fields_worker["source_mime"]
                        .as_str()
                        .filter(|mime| !mime.is_empty())
                        .map(str::to_owned)
                        .unwrap_or_else(|| {
                            mime_for_extension(&sound_extension, false).to_owned()
                        }));
                    info["size"] = json!(bytes.len());
                    info["kept_original"] = json!(true);
                    return Ok(info);
                }
                let module = crate::video_loader::available()
                    .context(t("gpui.ui.native_video_module_required"))?;
                module
                    .encode_audio(
                        &source,
                        &sound_output,
                        "opus",
                        64,
                        (start * 1000.).round() as u64,
                        (clip_seconds * 1000.).round() as u64,
                        job.cancellation(),
                    )
                    .context(t("gpui.ui.cannot_decode_this_sound"))?;
                let size = std::fs::metadata(&sound_output)?.len();
                anyhow::ensure!(size <= SOUND_KEEP_ORIGINAL_BYTES, t("gpui.ui.the_clip_is_too_large"));
                let mut info = probe(&job, &sound_output)?;
                info["file"] = json!(sound_output);
                info["mime"] = json!("audio/ogg");
                info["size"] = json!(size);
                info["kept_original"] = json!(false);
                Ok(info)
            })();
            if let Err(error) = &convert {
                // Une annulation ou un échec ne laisse pas de sortie partielle.
                if !meme {
                    let _ = std::fs::remove_file(&sound_output);
                }
                return Err(anyhow::anyhow!("{error}"));
            }
            #[cfg(test)]
            crate::imports::prepare_probe::reach(&work_worker);
            convert
        })
        .await;
        // Le dossier de travail est possédé depuis avant l'écriture : un
        // échec le retire, et s'il résiste il reste au registre pour la
        // fermeture (jamais compté comme supprimé).
        let discard_work = |this: &Self| {
            if let Some(text) = work_path.to_str() {
                if discard_import_file_sync(&folder, text) {
                    this.import_temps.forget(&work_path);
                }
            }
        };
        let mut prepared = match outcome {
            Ok(Ok(value)) => value,
            Ok(Err(error)) => {
                discard_work(self);
                return Err(error);
            }
            Err(error) => {
                discard_work(self);
                return Err(error.into());
            }
        };
        // Promotion sous le verrou du registre : la fermeture ne peut pas
        // passer entre le contrôle de `closed` et le renommage. Un refus
        // laisse les sorties dans le dossier de travail, déjà possédé.
        let mut promoted: Vec<PathBuf> = Vec::new();
        for key in ["file", "thumbnail"] {
            let Some(source) = prepared[key].as_str().map(PathBuf::from) else {
                continue;
            };
            if !source.exists() {
                continue;
            }
            match self.import_temps.promote(&folder, &source) {
                Some(target) => {
                    prepared[key] = json!(target);
                    promoted.push(target);
                }
                None => {
                    self.import_temps.rollback_promoted(&folder, &promoted);
                    discard_work(self);
                    if self.import_temps.is_closed() {
                        return Ok(());
                    }
                    anyhow::bail!("import output could not be promoted to cache/imports");
                }
            }
        }
        // Le dossier de travail ne porte plus que le téléchargement
        // préparatoire et les `.part` : il part maintenant, sinon la
        // fermeture le possède encore.
        discard_work(self);
        // Clip préparé et vignette sont possédés dès leur écriture : une
        // fermeture pendant l'envoi les retire au lieu de les laisser.
        let mut owned = true;
        for key in ["file", "thumbnail"] {
            if let Some(path) = prepared[key].as_str() {
                owned &= self.import_temps.register(&folder, Path::new(path));
            }
        }
        if !owned {
            return Ok(());
        }
        self.events.send(Event::Completed { id, data: json!({ "import_preview": prepared, "import_fields": fields, "board": board }) }).await?;
        Ok(())
    }

    /// Orchestration URL d'un board : mêmes étapes que le chat pour
    /// détecter/installer/analyser, puis téléchargement borné et source stagée
    /// possédée par le backend jusqu'à adoption par l'interface.
    pub(crate) async fn board_url(
        &self,
        id: u64,
        owner: String,
        step: BoardUrlStep,
    ) -> Result<()> {
        let tx = self.events.clone();
        let result: Result<BoardUrlOutcome> = async {
            match step {
                BoardUrlStep::Detect => {
                    let executable = crate::tools::resolve("yt-dlp");
                    let installed = crate::chat_video::detect(executable).await;
                    Ok(BoardUrlOutcome::Ready { installed })
                }
                BoardUrlStep::Install => {
                    let progress_events = tx.clone();
                    crate::tools::install_ytdlp(&self.directory, move |percent| {
                        let _ = progress_events.try_send(Event::BoardUrlProgress {
                            id,
                            phase: "install",
                            percent,
                        });
                    })
                    .await?;
                    Ok(BoardUrlOutcome::Ready { installed: true })
                }
                BoardUrlStep::Freshness => {
                    Ok(BoardUrlOutcome::Freshness(crate::tools::ytdlp_update().await))
                }
                BoardUrlStep::Probe { url } => {
                    let job = MediaJob::reserve(format!("gpui-native-{id}"))
                        .map_err(anyhow::Error::msg)?;
                    let executable = crate::tools::resolve("yt-dlp");
                    let info = tokio::task::spawn_blocking(move || {
                        crate::chat_video::probe(&job, &url, &executable)
                    })
                    .await??;
                    Ok(BoardUrlOutcome::Info(info))
                }
                BoardUrlStep::ProbeBrowser { url, browser } => {
                    let job = MediaJob::reserve(format!("gpui-native-{id}"))
                        .map_err(anyhow::Error::msg)?;
                    let executable = crate::tools::resolve("yt-dlp");
                    let info = tokio::task::spawn_blocking(move || {
                        crate::chat_video::probe_with(&job, &url, &executable, Some(&browser))
                    })
                    .await??;
                    Ok(BoardUrlOutcome::Info(info))
                }
                BoardUrlStep::DownloadAudio {
                    url,
                    title,
                    range,
                    browser,
                } => {
                    anyhow::ensure!(
                        reqwest::Url::parse(&url)
                            .is_ok_and(|parsed| matches!(parsed.scheme(), "http" | "https")),
                        t("gpui.ui.an_http_or_https_address_is_required")
                    );
                    let job = MediaJob::reserve(format!("gpui-native-{id}"))
                        .map_err(anyhow::Error::msg)?;
                    let folder = self.directory.join("cache/imports");
                    let executable = crate::tools::resolve("yt-dlp");
                    let progress_events = tx.clone();
                    let temps = self.import_temps.clone();
                    let source = tokio::task::spawn_blocking(move || {
                        let source = download_audio_source(
                            &job,
                            &folder,
                            &executable,
                            &url,
                            &title,
                            range,
                            browser.as_ref(),
                            move |phase, percent| {
                                let _ = progress_events.try_send(Event::BoardUrlProgress {
                                    id,
                                    phase,
                                    percent,
                                });
                            },
                        )?;
                        if !temps.register(&folder, &source.staged) {
                            anyhow::bail!("import interrupted by application shutdown");
                        }
                        Ok::<BoardSource, anyhow::Error>(source)
                    })
                    .await??;
                    Ok(BoardUrlOutcome::Source(source))
                }
                BoardUrlStep::DownloadVideo {
                    url,
                    height,
                    range,
                    title,
                    duration,
                    browser,
                } => {
                    anyhow::ensure!(
                        reqwest::Url::parse(&url)
                            .is_ok_and(|parsed| matches!(parsed.scheme(), "http" | "https")),
                        t("gpui.ui.an_http_or_https_address_is_required")
                    );
                    let job = MediaJob::reserve(format!("gpui-native-{id}"))
                        .map_err(anyhow::Error::msg)?;
                    let folder = self.directory.join("cache/imports");
                    let directory = self.directory.clone();
                    let executable = crate::tools::resolve("yt-dlp");
                    let progress_events = tx.clone();
                    let temps = self.import_temps.clone();
                    let source = tokio::task::spawn_blocking(move || {
                        let source = download_video_source(
                            &job,
                            &directory,
                            &folder,
                            &executable,
                            owner,
                            &url,
                            height,
                            range,
                            &title,
                            duration,
                            browser,
                            move |phase, percent| {
                                let _ = progress_events.try_send(Event::BoardUrlProgress {
                                    id,
                                    phase,
                                    percent,
                                });
                            },
                        )?;
                        if !temps.register(&folder, &source.staged) {
                            anyhow::bail!("import interrupted by application shutdown");
                        }
                        Ok::<BoardSource, anyhow::Error>(source)
                    })
                    .await??;
                    Ok(BoardUrlOutcome::Source(source))
                }
            }
        }
        .await;
        self.events
            .send(Event::BoardUrl {
                id,
                result: result.map_err(|error| error.to_string()),
            })
            .await?;
        Ok(())
    }

    pub(super) fn import_path(&self, path: &str) -> Result<PathBuf> {
        local_import_file(&self.directory.join("cache/imports"), path)
    }
    pub async fn discard_import(&self, path: &Path) {
        let Some(text) = path.to_str().map(str::to_owned) else {
            return;
        };
        let Ok(path) = self.import_path(&text) else {
            return;
        };
        // Supprimer d'abord, oublier seulement si le chemin n'existe plus :
        // un échec (verrou Windows, antivirus) garde la propriété pour la
        // fermeture au lieu de la perdre sur une suppression non aboutie.
        let folder = self.directory.join("cache/imports");
        let removed = {
            let folder = folder.clone();
            let text = text.clone();
            tokio::task::spawn_blocking(move || discard_import_file_sync(&folder, &text))
                .await
                .unwrap_or(false)
        };
        if removed {
            // Les deux formes du chemin : le registre stocke le chemin
            // construit et `import_path` le canonique.
            self.import_temps.forget(Path::new(&text));
            self.import_temps.forget(&path);
        }
    }

    pub async fn publish_import(&self, fields: Value) -> Result<Value> {
        let path = self.import_path(
            fields["file"]
                .as_str()
                .context(t("gpui.ui.no_clip_prepared"))?,
        )?;
        let meme = fields["meme"].as_bool().unwrap_or(false);
        let name = published_name(meme, fields["name"].as_str().unwrap_or_default())?;
        let category = fields["category"].as_str().unwrap_or("Autre");
        let board = fields["board"].as_str().filter(|value| !value.is_empty());
        anyhow::ensure!(
            tokio::fs::metadata(&path).await?.len()
                <= if meme {
                    crate::video_loader::abi::MEME_MAX_BYTES
                } else {
                    SOUND_KEEP_ORIGINAL_BYTES
                },
            t("gpui.ui.the_clip_is_too_large")
        );
        let bytes = tokio::fs::read(&path).await?;
        let job =
            MediaJob::reserve(uuid::Uuid::new_v4().to_string()).map_err(anyhow::Error::msg)?;
        let check = path.clone();
        let info = tokio::task::spawn_blocking(move || probe(&job, &check)).await??;
        let duration = if meme {
            let duration = (info["duration"].as_f64().unwrap_or_default() * 1000.) as i64;
            anyhow::ensure!(
                duration > 0 && duration <= 10_100,
                t("gpui.ui.the_clip_duration_exceeds_the_limit")
            );
            duration
        } else {
            // Le son se juge sur sa durée audible : l'enveloppe du conteneur
            // dépasse la coupe demandée de quelques millisecondes et faisait
            // refuser un extrait de exactement 20 s par le cœur (`> 20 000`).
            let check = path.clone();
            tokio::task::spawn_blocking(move || sound_publish_duration(&check)).await??
        };
        let gain = fields["gain"].as_str().unwrap_or("1").parse::<f32>()?;
        anyhow::ensure!(
            gain.is_finite() && (0. ..=3.).contains(&gain),
            t("gpui.importInvalidVolume")
        );
        let emoji = fields["emoji"].as_str().filter(|s| !s.trim().is_empty());
        let mime = fields["mime"]
            .as_str()
            .filter(|mime| !mime.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| {
                mime_for_extension(
                    path.extension()
                        .and_then(|extension| extension.to_str())
                        .unwrap_or_default(),
                    meme,
                )
                .to_owned()
            });
        if meme {
            let thumbnail = match (
                fields["thumbnail"].as_str(),
                fields["thumbnail_mime"].as_str(),
            ) {
                (Some(path), Some(mime)) => {
                    let thumbnail = self.import_path(path)?;
                    anyhow::ensure!(
                        tokio::fs::metadata(&thumbnail).await?.len() <= 3 * 1024 * 1024,
                        t("gpui.ui.the_clip_is_too_large")
                    );
                    Some((tokio::fs::read(thumbnail).await?, mime.to_owned()))
                }
                _ => None,
            };
            self.core
                .envoyer_meme_dans(
                    board,
                    bytes,
                    &mime,
                    info["width"].as_i64().unwrap_or_default(),
                    info["height"].as_i64().unwrap_or_default(),
                    duration,
                    thumbnail,
                    &name,
                    emoji,
                    Some(category),
                )
                .await?;
        } else {
            let extension = path
                .extension()
                .and_then(|extension| extension.to_str())
                .unwrap_or("ogg");
            let file_name = fields["source_name"]
                .as_str()
                .and_then(|name| Path::new(name).file_stem())
                .map(|stem| format!("{}.{extension}", stem.to_string_lossy()))
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| format!("extrait.{extension}"));
            self.core
                .ajouter_son_dans(
                    board,
                    bytes,
                    &file_name,
                    &mime,
                    Some(duration),
                    &name,
                    category,
                    emoji,
                    gain as f64,
                    None,
                    None,
                )
                .await?;
        }
        self.discard_import(&path).await;
        if let Some(staged) = fields["source_staged"].as_str() {
            self.discard_import(Path::new(staged)).await;
        }
        // La publication Matrix a réussi : un rafraîchissement raté ne doit
        // pas rouvrir l'erreur sur un fichier déjà supprimé.
        if let Err(error) = self.load_boards(board.map(str::to_owned)).await {
            log::warn!("[Sion][boards] rafraîchissement après publication : {error}");
        }
        Ok(json!({
            "import_published": true,
            "board": board,
            "meme": meme,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WAV mono 16 bits d'une seconde, suffisant pour une vraie conversion.
    fn sample_wav() -> Vec<u8> {
        let sample_bytes = 48000u32 * 2;
        let mut bytes = Vec::from(&b"RIFF"[..]);
        bytes.extend((36 + sample_bytes).to_le_bytes());
        bytes.extend(b"WAVEfmt ");
        bytes.extend(16u32.to_le_bytes());
        bytes.extend(1u16.to_le_bytes());
        bytes.extend(1u16.to_le_bytes());
        bytes.extend(48000u32.to_le_bytes());
        bytes.extend(96000u32.to_le_bytes());
        bytes.extend(2u16.to_le_bytes());
        bytes.extend(16u16.to_le_bytes());
        bytes.extend(b"data");
        bytes.extend(sample_bytes.to_le_bytes());
        bytes.resize(44 + sample_bytes as usize, 0);
        bytes
    }

    #[test]
    fn rejects_non_finite_times_and_oversized_clips() {
        assert_eq!(range("1:30", "1:45.5", 20.).unwrap(), (90., 105.5));
        assert_eq!(range("0,5", "2,75", 10.).unwrap(), (0.5, 2.75));
        for (start, end) in [
            ("NaN", "10"),
            ("0", "inf"),
            ("0", "-1"),
            ("0", "1:99"),
            ("0", "21"),
            ("5", "4"),
        ] {
            assert!(range(start, end, 20.).is_err());
        }
    }

    #[test]
    fn clip_ranges_respect_each_board_minimum_and_maximum() {
        assert_eq!(clip_range("0", "0.3", false).unwrap(), (0., 0.3));
        assert_eq!(clip_range("1", "21", false).unwrap(), (1., 21.));
        assert_eq!(clip_range("0", "0.5", true).unwrap(), (0., 0.5));
        assert_eq!(clip_range("0", "10", true).unwrap(), (0., 10.));
        for (start, end, meme) in [
            ("0", "0.29", false),
            ("0", "0.49", true),
            ("0", "20.01", false),
            ("0", "10.01", true),
            ("5", "5", false),
            ("5", "4.9", false),
            ("NaN", "1", false),
            ("0", "inf", true),
        ] {
            assert!(
                clip_range(start, end, meme).is_err(),
                "{start}..{end} (mème: {meme}) aurait dû être refusé"
            );
        }
        assert!(validate_clip_against_source(0., 2., 2.05).is_ok());
        assert!(validate_clip_against_source(2.1, 4., 2.).is_err());
        assert!(validate_clip_against_source(0., 2., 0.).is_err());
    }

    #[test]
    fn the_download_range_is_not_the_clip_range() {
        // Une plage de téléchargement peut couvrir une heure, la découpe non.
        assert_eq!(source_range("0", "1:00:00", 3600.).unwrap(), (0., 3600.));
        assert!(source_range("30:00", "20:00", 3600.).is_err());
        assert!(source_range("0", "1:00:01", 3600.).is_err());
        assert!(clip_range("0", "3600", false).is_err());
        let coarse = TimeRange {
            start: 600.,
            end: 900.,
        };
        assert!(clip_inside_download(610., 630., coarse));
        assert!(!clip_inside_download(590., 620., coarse));
    }

    #[test]
    fn the_url_range_is_required_past_five_minutes_and_bounded_by_the_source() {
        assert!(!url_needs_range(300.));
        assert!(url_needs_range(300.1));
        assert!(!url_needs_range(f64::NAN));
        assert_eq!(url_download_range(300., "", "", false).unwrap(), None);
        assert!(url_download_range(900., "", "", true).is_err());
        assert!(url_download_range(900., "0", "", true).is_err());
        assert_eq!(
            url_download_range(900., "10:00", "10:20", true)
                .unwrap()
                .unwrap(),
            TimeRange {
                start: 600.,
                end: 620.
            }
        );
        assert!(url_download_range(900., "0", "16:00", true).is_err());
        // Une source courte n'a pas de plage imposée mais une plage saisie
        // reste validée contre sa durée.
        assert_eq!(url_download_range(100., "", "", false).unwrap(), None);
        assert!(url_download_range(100., "0", "101", false).is_err());
    }

    #[test]
    fn the_sound_guard_is_forty_megabytes_on_the_downloaded_track() {
        assert!(url_sound_size_allowed(SOUND_URL_MAX_BYTES));
        assert!(!url_sound_size_allowed(SOUND_URL_MAX_BYTES + 1));
        // La borne locale reste celle du fichier choisi, 30 Mo.
        assert_ne!(SOUND_URL_MAX_BYTES, SOUND_INPUT_MAX_BYTES);
        assert_eq!(SOUND_INPUT_MAX_BYTES, 30 * 1024 * 1024);
    }

    #[test]
    fn the_format_estimate_follows_the_download_range_and_names_stay_safe() {
        assert_eq!(
            url_format_size(1000, 100., Some(TimeRange { start: 10., end: 20. })),
            100
        );
        assert_eq!(url_format_size(1000, 0., Some(TimeRange { start: 0., end: 1. })), 1000);
        assert_eq!(url_format_size(1000, 100., None), 1000);
        assert_eq!(source_file_name("Titre / vidéo", "mp4", true), "Titre  vidéo.mp4");
        assert_eq!(source_file_name("   ", "ogg", false), "audio.ogg");
    }

    /// WAV mono 16 bits 48 kHz de `seconds` secondes, ton audible : la
    /// conversion native travaille sur un vrai flux, pas des octets factices.
    fn tone_wav(seconds: f64) -> Vec<u8> {
        let rate = 48_000u32;
        let frames = (seconds.max(0.1) * f64::from(rate)).round() as u32;
        let data = frames * 2;
        let mut bytes = Vec::with_capacity(44 + data as usize);
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + data).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&rate.to_le_bytes());
        bytes.extend_from_slice(&(rate * 2).to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&data.to_le_bytes());
        for index in 0..frames {
            let time = f64::from(index) / f64::from(rate);
            let sample = (0.5 * (std::f64::consts::TAU * 330.0 * time).sin() * 30_000.0) as i16;
            bytes.extend_from_slice(&sample.to_le_bytes());
        }
        bytes
    }

    /// Vraie conversion, puis la valeur exacte que `publish_import` transmet au
    /// cœur (`ajouter_son_dans`) pour un son.
    #[test]
    fn a_twenty_second_sound_is_published_with_its_audible_duration() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("source.wav");
        std::fs::write(&source, tone_wav(30.)).unwrap();
        let module = crate::video_loader::available().expect("module natif");
        let stopped = AtomicBool::new(false);
        let cut = |name: &str, start_ms: u64, duration_ms: u64| {
            let clip = directory.path().join(name);
            module
                .encode_audio(&source, &clip, "opus", 64, start_ms, duration_ms, &stopped)
                .unwrap();
            clip
        };
        let exact = cut("exact.ogg", 0, 20_000);
        let container = module.info(&exact).unwrap().duration_ms as i64;
        // Reproduction du défaut : l'enveloppe du conteneur dépasse la coupe
        // demandée (pre-skip Opus) et c'est cette valeur que `publish`
        // transmettait au cœur, qui refuse tout > 20 000 ms.
        assert!(
            (20_000..20_100).contains(&container),
            "enveloppe du conteneur : {container} ms"
        );
        let published =
            sound_publish_duration(&exact).expect("un extrait de 20,000 s pile est publiable");
        assert!(published <= 20_000, "durée transmise : {published} ms");
        assert!(published >= 19_990, "durée audible perdue : {published} ms");
        // Source déplacée : même coupe de 20 s, même limite.
        let moved = cut("moved.ogg", 2_500, 20_000);
        let published = sound_publish_duration(&moved).expect("extrait déplacé de 20 s");
        assert!(
            (19_990..=20_000).contains(&published),
            "déplacé : {published} ms"
        );
        // Un son réellement plus long reste refusé.
        let longer = cut("longer.ogg", 0, 21_000);
        assert!(
            sound_publish_duration(&longer).is_err(),
            "21 s acceptées par la limite"
        );
        // Court : la mesure suit la coupe, pas une constante.
        let short = cut("short.ogg", 5_000, 3_000);
        let published = sound_publish_duration(&short).unwrap();
        assert!((2_990..=3_010).contains(&published), "court : {published} ms");
    }

    #[test]
    fn keep_original_only_for_a_complete_small_short_clip() {
        assert!(keep_original(
            true,
            20.,
            SOUND_KEEP_ORIGINAL_BYTES,
            SOUND_MAX_SECONDS,
            SOUND_KEEP_ORIGINAL_BYTES
        ));
        assert!(!keep_original(
            false,
            20.,
            SOUND_KEEP_ORIGINAL_BYTES,
            SOUND_MAX_SECONDS,
            SOUND_KEEP_ORIGINAL_BYTES
        ));
        assert!(!keep_original(
            true,
            20.06,
            SOUND_KEEP_ORIGINAL_BYTES,
            SOUND_MAX_SECONDS,
            SOUND_KEEP_ORIGINAL_BYTES
        ));
        assert!(!keep_original(
            true,
            20.,
            SOUND_KEEP_ORIGINAL_BYTES + 1,
            SOUND_MAX_SECONDS,
            SOUND_KEEP_ORIGINAL_BYTES
        ));
        assert!(is_full_window(0., 20., 20.));
        assert!(!is_full_window(0.1, 20., 20.));
        assert!(!is_full_window(0., 19.8, 20.));
    }

    #[test]
    fn names_are_bounded_per_board_and_memes_default() {
        assert_eq!(published_name(true, "").unwrap(), "meme");
        assert!(published_name(false, "   ").is_err());
        assert_eq!(published_name(false, "  Air horn  ").unwrap(), "Air horn");
        assert!(published_name(false, &"a".repeat(60)).is_ok());
        assert!(published_name(false, &"a".repeat(61)).is_err());
        assert!(published_name(true, &"a".repeat(40)).is_ok());
        assert!(published_name(true, &"a".repeat(41)).is_err());
        let long = format!("{}.mp3", "x".repeat(70));
        assert_eq!(auto_name(&long, false).chars().count(), 60);
        assert_eq!(auto_name(&long, true).chars().count(), 40);
        assert_eq!(published_name(false, &auto_name(&long, false)).unwrap().len(), 60);
    }

    #[test]
    fn native_metadata_is_reported_in_seconds_with_unknown_dimensions_left_null() {
        let info = crate::video_loader::abi::Info {
            duration_ms: 2500,
            width: 640,
            height: 0,
            audio: 1,
        };
        let value = probe_metadata(Path::new("clip.ogg"), info).unwrap();
        assert_eq!(value["duration"], 2.5);
        assert_eq!(value["width"], 640);
        assert!(value["height"].is_null());
        let still = crate::video_loader::abi::Info {
            duration_ms: 20_000,
            width: 20_000,
            height: 5000,
            audio: 0,
        };
        let value = probe_metadata(Path::new("clip.mp4"), still).unwrap();
        assert_eq!(
            (value["width"].as_u64(), value["height"].as_u64()),
            (Some(16384), Some(5000))
        );
        let unknown = crate::video_loader::abi::Info::default();
        assert!(probe_metadata(Path::new("clip.bin"), unknown).is_err());
    }

    #[test]
    fn staged_source_is_a_private_copy_and_the_original_is_kept() {
        let directory = tempfile::tempdir().unwrap();
        let original = directory.path().join("prise.wav");
        let bytes = b"RIFF-faux-audio".to_vec();
        std::fs::write(&original, &bytes).unwrap();
        let folder = directory.path().join("cache/imports");
        let staged = stage_source(&folder, &original).unwrap();
        assert_ne!(staged, original);
        assert_eq!(std::fs::read(&staged).unwrap(), bytes);
        assert_eq!(std::fs::read(&original).unwrap(), bytes);
        assert!(staged.file_name().unwrap().to_string_lossy().starts_with("source-"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&staged).unwrap().permissions().mode() & 0o777, 0o600);
            assert_eq!(std::fs::metadata(&folder).unwrap().permissions().mode() & 0o777, 0o700);
        }
        assert!(local_import_file(&folder, staged.to_str().unwrap()).is_ok());
        assert!(local_import_file(&folder, original.to_str().unwrap()).is_err());
        std::fs::remove_file(&staged).unwrap();
        assert!(original.exists(), "supprimer la copie ne touche jamais l'original");
    }

    #[cfg(unix)]
    #[test]
    fn url_sound_import_downloads_then_cuts_with_the_native_encoder() {
        use crate::config::Preferences;
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir().unwrap();
        let bin = directory.path().join("yt-dlp.py");
        std::fs::write(
            &bin,
            include_str!("../../build-scripts/fixtures/chat-video-ytdlp.py"),
        )
        .unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o700)).unwrap();
        let fixtures =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../crates/sion-video/tests/fixtures");
        let log = directory.path().join("calls.jsonl");
        std::fs::write(
            bin.with_extension("json"),
            json!({
                "video": fixtures.join("fixture-video-h264-short-gop.mp4"),
                "audio": fixtures.join("fixture-audio-aac.m4a"),
                "log": log,
            })
            .to_string(),
        )
        .unwrap();
        crate::tools::set("yt-dlp", bin.to_string_lossy().into_owned());
        let (backend, events) = Backend::with_vault(
            directory.path().into(),
            &Preferences::default(),
            std::sync::Arc::new(sion_matrix::CoffreMemoire::refusant()),
        )
        .unwrap();
        // `with_vault` configures the tool paths from the preferences.
        crate::tools::set("yt-dlp", bin.to_string_lossy().into_owned());
        backend.runtime.block_on(async {
            backend
                .media_import(
                    52,
                    "prepare",
                    json!({
                        "mode": "url",
                        "url": "https://sion.test/clip",
                        "source_staged": "",
                        "start": "0.5",
                        "end": "2.5",
                        "name": "Son URL",
                        "meme": false,
                    }),
                    None,
                )
                .await
                .unwrap();
            let data = loop {
                if let Event::Completed { id: 52, data } = events.recv().await.unwrap() {
                    break data;
                }
            };
            let path = PathBuf::from(data["import_preview"]["file"].as_str().unwrap());
            assert_eq!(path.extension().unwrap(), "ogg");
            assert_eq!(data["import_preview"]["mime"], "audio/ogg");
            let duration = data["import_preview"]["duration"].as_f64().unwrap();
            assert!(
                (2.0..2.2).contains(&duration),
                "durée importée : {duration}"
            );
        });
        let calls = std::fs::read_to_string(&log).unwrap();
        assert_eq!(calls.lines().count(), 1, "appels yt-dlp : {calls}");
        for forbidden in [
            "--download-sections",
            "--force-keyframes-at-cuts",
            "--ffmpeg-location",
            "--merge-output-format",
            "--postprocessor-args",
            "--downloader-args",
        ] {
            assert!(
                !calls.contains(forbidden),
                "{forbidden} encore passé : {calls}"
            );
        }
        assert!(calls.contains("ba/b") && calls.contains("--hls-prefer-native"));
    }

    #[cfg(unix)]
    #[test]
    fn board_url_audio_reuses_the_chat_probe_and_downloads_then_cuts() {
        use crate::config::Preferences;
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir().unwrap();
        let bin = directory.path().join("yt-dlp.py");
        std::fs::write(
            &bin,
            include_str!("../../build-scripts/fixtures/chat-video-ytdlp.py"),
        )
        .unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o700)).unwrap();
        let fixtures =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../crates/sion-video/tests/fixtures");
        let media = Path::new(env!("CARGO_MANIFEST_DIR")).join("../build-scripts/fixtures/media");
        let log = directory.path().join("calls.jsonl");
        std::fs::write(
            bin.with_extension("json"),
            json!({
                "video": fixtures.join("fixture-video-h264-short-gop.mp4"),
                "combined": fixtures.join("fixture-av.mp4"),
                "audio": media.join("tone-4s.m4a"),
                "long_audio": media.join("tone-40s.m4a"),
                "log": log,
            })
            .to_string(),
        )
        .unwrap();
        let (backend, events) = Backend::with_vault(
            directory.path().into(),
            &Preferences::default(),
            std::sync::Arc::new(sion_matrix::CoffreMemoire::refusant()),
        )
        .unwrap();
        crate::tools::set("yt-dlp", bin.to_string_lossy().into_owned());
        async fn next_url(
            events: &async_channel::Receiver<Event>,
        ) -> Result<BoardUrlOutcome, String> {
            loop {
                if let Event::BoardUrl { result, .. } = events.recv().await.unwrap() {
                    break result;
                }
            }
        }
        backend.runtime.block_on(async {
            backend
                .board_url(60, "@test:sion.test".into(), BoardUrlStep::Detect)
                .await
                .unwrap();
            let result = next_url(&events).await;
            assert!(matches!(result, Ok(BoardUrlOutcome::Ready { installed: true })));

            backend
                .board_url(
                    61,
                    "@test:sion.test".into(),
                    BoardUrlStep::Probe {
                        url: "https://sion.test/long".into(),
                    },
                )
                .await
                .unwrap();
            let info = match next_url(&events).await.unwrap() {
                BoardUrlOutcome::Info(info) => info,
                _ => panic!("analyse attendue"),
            };
            assert_eq!(info.duration, 400.);
            assert_eq!(info.audio_size, 1_500_000);
            assert!(url_needs_range(info.duration));

            backend
                .board_url(
                    62,
                    "@test:sion.test".into(),
                    BoardUrlStep::DownloadAudio {
                        url: "https://sion.test/long".into(),
                        title: info.title.clone(),
                        range: Some(TimeRange {
                            start: 10.,
                            end: 12.,
                        }),
                        browser: None,
                    },
                )
                .await
                .unwrap();
            let source = match next_url(&events).await.unwrap() {
                BoardUrlOutcome::Source(source) => source,
                _ => panic!("source attendue"),
            };
            let staged = source.staged.clone();
            assert_eq!(staged.extension().unwrap(), "ogg");
            assert!(staged.exists());
            assert!(source.size > 0);
            assert!((1.8..2.3).contains(&source.duration), "{}", source.duration);
            assert_eq!(source.mime, "audio/ogg");
            assert!(source.name.ends_with(".ogg"));
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(
                    std::fs::metadata(&staged).unwrap().permissions().mode() & 0o777,
                    0o600
                );
            }
            // Réponse non adoptée (fenêtre fermée, autre job) : le fichier
            // stagé disparaît, aucune source périmée ne traîne.
            drop(source);
            assert!(!staged.exists(), "une source non adoptée doit être supprimée");

            backend
                .board_url(
                    63,
                    "@test:sion.test".into(),
                    BoardUrlStep::DownloadAudio {
                        url: "https://sion.test/clip".into(),
                        title: "Extrait court".into(),
                        range: None,
                        browser: None,
                    },
                )
                .await
                .unwrap();
            let source = match next_url(&events).await.unwrap() {
                BoardUrlOutcome::Source(source) => source,
                _ => panic!("source attendue"),
            };
            let source = source.adopt();
            assert!(source.staged.exists());
            assert_eq!(source.staged.extension().unwrap(), "m4a");
            assert!((3.8..4.3).contains(&source.duration), "{}", source.duration);
            assert_eq!(source.name, "Extrait court.m4a");
            let kept = source.staged.clone();
            drop(source);
            assert!(kept.exists(), "une source adoptée survit au résultat");
        });
        let calls = std::fs::read_to_string(&log).unwrap();
        assert!(calls.contains("ba/b"));
        assert!(calls.contains("40M"), "garde 40 Mo absente : {calls}");
        for forbidden in [
            "--download-sections",
            "--force-keyframes-at-cuts",
            "--ffmpeg-location",
            "--postprocessor-args",
            "--downloader-args",
        ] {
            assert!(
                !calls.contains(forbidden),
                "{forbidden} encore passé : {calls}"
            );
        }
    }

    #[test]
    fn converts_an_excerpt_without_changing_the_original() {
        use crate::config::Preferences;
        let directory = tempfile::tempdir().unwrap();
        let original = directory.path().join("original.wav");
        let sample_bytes = 48000u32 * 2;
        let mut bytes = Vec::from(&b"RIFF"[..]);
        bytes.extend((36 + sample_bytes).to_le_bytes());
        bytes.extend(b"WAVEfmt ");
        bytes.extend(16u32.to_le_bytes());
        bytes.extend(1u16.to_le_bytes());
        bytes.extend(1u16.to_le_bytes());
        bytes.extend(48000u32.to_le_bytes());
        bytes.extend(96000u32.to_le_bytes());
        bytes.extend(2u16.to_le_bytes());
        bytes.extend(16u16.to_le_bytes());
        bytes.extend(b"data");
        bytes.extend(sample_bytes.to_le_bytes());
        bytes.resize(44 + sample_bytes as usize, 0);
        std::fs::write(&original, &bytes).unwrap();
        let (backend, events) = Backend::with_vault(
            directory.path().into(),
            &Preferences::default(),
            std::sync::Arc::new(sion_matrix::CoffreMemoire::refusant()),
        )
        .unwrap();
        backend.runtime.block_on(async {
            let staged = stage_source(&backend.directory.join("cache/imports"), &original).unwrap();
            backend.media_import(51, "prepare", json!({ "mode": "file", "source_staged": staged, "url": "", "start": "0.1", "end": "0.6", "name": "Extrait test", "meme": false }), None).await.unwrap();
            let data = loop { if let Event::Completed { id: 51, data } = events.recv().await.unwrap() { break data } };
            let path = PathBuf::from(data["import_preview"]["file"].as_str().unwrap());
            assert_eq!(path.extension().unwrap(), "ogg");
            assert_eq!(data["import_preview"]["kept_original"], false);
            let duration = data["import_preview"]["duration"].as_f64().unwrap();
            assert!((0.45..0.7).contains(&duration), "durée convertie : {duration}");
            assert_eq!(std::fs::read(&original).unwrap(), bytes);
            assert!(staged.exists(), "la source stagée reste disponible pour réessayer");
            #[cfg(unix)] { use std::os::unix::fs::PermissionsExt; assert_eq!(std::fs::metadata(path).unwrap().permissions().mode() & 0o777, 0o600); }
            backend.discard_import(&staged).await;
            assert!(!staged.exists(), "l'annulation supprime la copie stagée");
            assert_eq!(std::fs::read(&original).unwrap(), bytes, "l'original reste intact après nettoyage");
        });
    }

    /// Un garde de provenance « possède » le fichier tant que le propriétaire
    /// final ne l'a pas adopté : tout échec entre la création et le transfert
    /// doit laisser zéro fichier, une adoption doit le conserver.
    #[test]
    fn a_provenance_guard_removes_until_the_owner_adopts() {
        let directory = tempfile::tempdir().unwrap();
        let rejected = directory.path().join("source-rejetee.bin");
        std::fs::write(&rejected, b"x").unwrap();
        {
            let _guard = OwnedTemp::new(rejected.clone());
            assert!(rejected.exists());
        }
        assert!(!rejected.exists(), "un échec laisse le fichier au garde");

        let adopted = directory.path().join("source-adoptee.bin");
        std::fs::write(&adopted, b"y").unwrap();
        let guard = OwnedTemp::new(adopted.clone());
        let path = guard.keep();
        assert_eq!(path, adopted);
        assert!(path.exists(), "le propriétaire final garde le fichier");
    }

    /// Fenêtre P2 : la source adoptée depuis le chat est renommée/copiée puis
    /// sondée. Une sonde en erreur ne doit laisser ni `source-*` stagée ni
    /// fichier partiel ; avant le garde, le `source-*` restait orphelin.
    #[test]
    fn a_failed_video_probe_leaves_no_staged_source() {
        let directory = tempfile::tempdir().unwrap();
        let folder = directory.path().join("cache/imports");
        std::fs::create_dir_all(&folder).unwrap();
        let adopted = directory.path().join("adopte.mp4");
        std::fs::write(&adopted, b"pas une video").unwrap();
        let file =
            crate::composer::DraftFile::placeholder("@test:sion.test".into(), adopted.clone());
        let job = MediaJob::reserve("test-p2-probe".into()).unwrap();
        let result = adopt_video_source(&job, &folder, &file, "Essai", "https://sion.test/essai");
        assert!(result.is_err(), "la sonde doit refuser un faux MP4");
        let leftovers: Vec<_> = std::fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        assert!(leftovers.is_empty(), "fichiers laissés après échec : {leftovers:?}");
        assert!(!adopted.exists(), "la source adoptée est rendue au garde");
    }

    /// Le registre de fermeture ne supprime que les chemins exacts qu'il a
    /// enregistrés : sentinelle d'une autre instance et original hors dossier
    /// survivent. Un résultat tardif enregistré après la fermeture est refusé
    /// et immédiatement supprimé.
    #[test]
    fn closing_the_import_registry_removes_only_its_own_paths() {
        let directory = tempfile::tempdir().unwrap();
        let folder = directory.path().join("cache/imports");
        std::fs::create_dir_all(&folder).unwrap();
        let owned = folder.join("source-00000000-0000-0000-0000-000000000001.wav");
        let prepared = folder.join("preview-clip.ogg");
        let other = folder.join("source-autre-instance.wav");
        let original = directory.path().join("original.wav");
        for path in [&owned, &prepared, &other, &original] {
            std::fs::write(path, b"x").unwrap();
        }
        let temps = ImportTemps::new();
        assert!(temps.register(&folder, &owned));
        assert!(temps.register(&folder, &prepared));
        assert_eq!(temps.close(&folder), 2);
        assert!(!owned.exists() && !prepared.exists());
        assert!(other.exists(), "un fichier non enregistré n'est jamais balayé");
        assert!(original.exists(), "un original hors du dossier reste intact");
        let late = folder.join("source-00000000-0000-0000-0000-000000000002.wav");
        std::fs::write(&late, b"x").unwrap();
        assert!(!temps.register(&folder, &late), "un résultat tardif est refusé");
        assert!(!late.exists(), "un résultat tardif ne laisse rien");
    }

    /// Nettoyage synchrone de la fermeture : même confinement que
    /// `local_import_file`, vignette du même nom comprise, et rien d'autre.
    #[test]
    fn a_synchronous_discard_stays_inside_the_import_folder() {
        let directory = tempfile::tempdir().unwrap();
        let folder = directory.path().join("cache/imports");
        std::fs::create_dir_all(&folder).unwrap();
        let owned = folder.join("source-abc.wav");
        let thumbnail = folder.join("source-abc_apercu.webp");
        let other = folder.join("source-autre.wav");
        let original = directory.path().join("prise.wav");
        for path in [&owned, &thumbnail, &other, &original] {
            std::fs::write(path, b"x").unwrap();
        }
        discard_import_file_sync(&folder, owned.to_str().unwrap());
        discard_import_file_sync(&folder, original.to_str().unwrap());
        assert!(!owned.exists());
        assert!(!thumbnail.exists(), "la vignette du même nom part avec la source");
        assert!(other.exists(), "un autre job n'est pas touché");
        assert!(original.exists(), "un original hors dossier est refusé");
    }

    /// Ctrl+Q pendant `prepare` : la conversion a écrit ses fichiers mais le
    /// registre ne les connaît pas encore. La fermeture doit les retirer (y
    /// compris les `.part` natifs) et le worker libéré ne doit ni promouvoir
    /// ni envoyer de résultat au receveur arrêté.
    #[test]
    fn quitting_during_prepare_leaves_neither_output_nor_working_folder() {
        use crate::config::Preferences;
        let directory = tempfile::tempdir().unwrap();
        let original = directory.path().join("original.wav");
        let bytes = sample_wav();
        std::fs::write(&original, &bytes).unwrap();
        let (backend, events) = Backend::with_vault(
            directory.path().into(),
            &Preferences::default(),
            std::sync::Arc::new(sion_matrix::CoffreMemoire::refusant()),
        )
        .unwrap();
        let folder = backend.directory.join("cache/imports");
        std::fs::create_dir_all(&folder).unwrap();
        let staged = stage_source(&folder, &original).unwrap();
        assert!(backend.import_temps.register(&folder, &staged));

        let (written_tx, written_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        prepare_probe::install(written_tx, release_rx);
        let task = backend.runtime.spawn({
            let backend = backend.clone();
            let staged = staged.clone();
            async move {
                backend
                    .media_import(
                        91,
                        "prepare",
                        json!({
                            "mode": "file",
                            "source_staged": staged,
                            "url": "",
                            "start": "0.1",
                            "end": "0.6",
                            "name": "Fermeture",
                            "meme": false
                        }),
                        None,
                    )
                    .await
            }
        });

        let work = written_rx
            .recv_timeout(Duration::from_secs(30))
            .expect("la préparation doit atteindre la barrière après écriture");
        assert_eq!(
            work.parent(),
            Some(folder.as_path()),
            "le dossier de travail doit être privé et directement sous cache/imports"
        );
        assert_ne!(work, folder, "aucune sortie ne doit être écrite à la racine du cache");
        let entries: Vec<_> = std::fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        assert_eq!(
            entries.len(),
            2,
            "seule la source stagée et le dossier de travail vivent dans le cache : {entries:?}"
        );
        assert!(entries.contains(&staged) && entries.contains(&work));
        // Fichier partiel de l'encodeur natif : il vit dans le dossier de
        // travail, jamais à la racine du cache.
        let part = work.join(".encode-91.part");
        std::fs::write(&part, b"partiel").unwrap();

        // Ctrl+Q : fermeture synchrone du registre, puis arrêt du receveur.
        // Le worker est encore bloqué à la barrière pendant cette étape.
        let removed = backend.close_import_temps();
        assert!(removed >= 2, "la fermeture doit posséder la source et le dossier de travail : {removed}");
        events.close();
        release_tx.send(()).unwrap();
        backend
            .runtime
            .block_on(async { task.await.unwrap().unwrap() });

        assert!(!work.exists(), "le worker ne recrée rien après la fermeture");
        assert!(!staged.exists(), "la source stagée enregistrée part à la fermeture");
        let leftovers: Vec<_> = std::fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        assert!(leftovers.is_empty(), "fichiers restés après fermeture : {leftovers:?}");
        while let Ok(event) = events.try_recv() {
            assert!(
                !matches!(event, Event::Completed { id: 91, .. }),
                "aucun résultat tardif ne doit atteindre le receveur arrêté"
            );
        }
        assert_eq!(std::fs::read(&original).unwrap(), bytes, "l'original reste intact");
    }

    /// Promotion sous verrou : une sortie du dossier de travail devient un
    /// fichier possédé de `cache/imports`, et une fermeture déjà commencée la
    /// refuse au lieu de la laisser apparaître après le drain.
    #[test]
    fn promotion_under_the_registry_is_owned_and_refused_after_close() {
        let directory = tempfile::tempdir().unwrap();
        let folder = directory.path().join("cache/imports");
        std::fs::create_dir_all(&folder).unwrap();
        let work = folder.join("prepare-00000000-0000-0000-0000-000000000001");
        std::fs::create_dir(&work).unwrap();
        let source = work.join("sound.ogg");
        std::fs::write(&source, b"clip").unwrap();
        let temps = ImportTemps::new();
        assert!(temps.register(&folder, &work));
        let target = temps.promote(&folder, &source).expect("promotion ouverte");
        assert_eq!(target, folder.join("sound.ogg"));
        assert!(target.exists() && !source.exists());
        assert_eq!(temps.close(&folder), 2, "le dossier de travail et le clip promu");

        let refused_work = folder.join("prepare-00000000-0000-0000-0000-000000000002");
        std::fs::create_dir(&refused_work).unwrap();
        let refused = refused_work.join("sound.ogg");
        std::fs::write(&refused, b"tardif").unwrap();
        assert!(temps.promote(&folder, &refused).is_none(), "fermeture déjà commencée");
        assert!(refused.exists(), "la source reste possédée par son dossier de travail");
        assert!(!target.exists(), "le drain de fermeture a bien retiré le clip promu");
        assert_eq!(temps.close(&folder), 0, "aucun nouveau chemin n'est né après la fermeture");
        std::fs::remove_dir_all(&refused_work).unwrap();
    }

    /// Un rollback dont la suppression est refusée ne relâche aucune cible :
    /// la fermeture suivante les possède encore et les retire.
    #[cfg(unix)]
    #[test]
    fn a_failed_rollback_keeps_promoted_files_owned() {
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir().unwrap();
        let folder = directory.path().join("cache/imports");
        std::fs::create_dir_all(&folder).unwrap();
        let work = folder.join("prepare-00000000-0000-0000-0000-000000000003");
        std::fs::create_dir(&work).unwrap();
        let clip_source = work.join("clip.ogg");
        let thumb_source = work.join("clip_apercu.webp");
        std::fs::write(&clip_source, b"clip").unwrap();
        std::fs::write(&thumb_source, b"vignette").unwrap();
        let temps = ImportTemps::new();
        assert!(temps.register(&folder, &work));
        let clip = temps.promote(&folder, &clip_source).expect("clip promu");
        let thumb = temps.promote(&folder, &thumb_source).expect("vignette promue");
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o555)).unwrap();
        temps.rollback_promoted(&folder, &[clip.clone(), thumb.clone()]);
        assert!(
            clip.exists() && thumb.exists(),
            "une suppression refusée ne retire aucun fichier"
        );
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            temps.close(&folder),
            3,
            "les deux cibles et le dossier de travail restent possédés"
        );
        assert!(!clip.exists() && !thumb.exists() && !work.exists());
    }

    /// Un rollback réussi rend les cibles au néant et ne les possède plus.
    #[test]
    fn a_successful_rollback_releases_promoted_files() {
        let directory = tempfile::tempdir().unwrap();
        let folder = directory.path().join("cache/imports");
        std::fs::create_dir_all(&folder).unwrap();
        let work = folder.join("prepare-00000000-0000-0000-0000-000000000004");
        std::fs::create_dir(&work).unwrap();
        let clip_source = work.join("clip.ogg");
        let thumb_source = work.join("clip_apercu.webp");
        std::fs::write(&clip_source, b"clip").unwrap();
        std::fs::write(&thumb_source, b"vignette").unwrap();
        let temps = ImportTemps::new();
        assert!(temps.register(&folder, &work));
        let clip = temps.promote(&folder, &clip_source).expect("clip promu");
        let thumb = temps.promote(&folder, &thumb_source).expect("vignette promue");
        temps.rollback_promoted(&folder, &[clip.clone(), thumb.clone()]);
        assert!(!clip.exists() && !thumb.exists(), "le rollback a tout retiré");
        assert_eq!(
            temps.close(&folder),
            1,
            "seul le dossier de travail reste possédé"
        );
        assert!(!work.exists());
    }

    /// Un fichier déjà absent avec certitude est relâché : une absence
    /// constatée par `NotFound` ne laisse pas une entrée morte au registre.
    #[test]
    fn a_rollback_releases_a_file_already_absent() {
        let directory = tempfile::tempdir().unwrap();
        let folder = directory.path().join("cache/imports");
        std::fs::create_dir_all(&folder).unwrap();
        let work = folder.join("prepare-00000000-0000-0000-0000-000000000005");
        std::fs::create_dir(&work).unwrap();
        let source = work.join("clip.ogg");
        std::fs::write(&source, b"clip").unwrap();
        let temps = ImportTemps::new();
        assert!(temps.register(&folder, &work));
        let clip = temps.promote(&folder, &source).expect("clip promu");
        std::fs::remove_file(&clip).unwrap();
        temps.rollback_promoted(&folder, &[clip.clone()]);
        assert_eq!(
            temps.close(&folder),
            1,
            "un fichier déjà absent n'est plus possédé"
        );
        assert!(!work.exists());
    }

    /// Même règle pour un résultat tardif : un `register` refusé après
    /// fermeture ne relâche la responsabilité que si la suppression a abouti.
    /// Une suppression refusée laisse le chemin enregistré, et la fermeture
    /// suivante retente au lieu de laisser le fichier orphelin.
    #[cfg(unix)]
    #[test]
    fn a_refused_late_register_keeps_ownership_when_discard_fails() {
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir().unwrap();
        let folder = directory.path().join("cache/imports");
        std::fs::create_dir_all(&folder).unwrap();
        let late = folder.join("late-result.ogg");
        std::fs::write(&late, b"tardif").unwrap();
        let temps = ImportTemps::new();
        assert_eq!(temps.close(&folder), 0, "registre vide à la fermeture");
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o555)).unwrap();
        assert!(
            !temps.register(&folder, &late),
            "un résultat tardif reste refusé"
        );
        assert!(late.exists(), "une suppression refusée ne doit rien effacer");
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            temps.close(&folder),
            1,
            "la responsabilité survit à l'échec et la fermeture retente"
        );
        assert!(!late.exists(), "le fichier tardif part à la reprise");
    }

    /// Windows simulé par des permissions POSIX : une suppression refusée
    /// n'est ni comptée ni oubliée ; la fermeture retente avec la propriété
    /// conservée.
    #[cfg(unix)]
    #[test]
    fn a_failed_discard_keeps_registry_ownership() {
        use crate::config::Preferences;
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir().unwrap();
        let original = directory.path().join("prise.wav");
        std::fs::write(&original, b"RIFF-faux-audio").unwrap();
        let (backend, _events) = Backend::with_vault(
            directory.path().into(),
            &Preferences::default(),
            std::sync::Arc::new(sion_matrix::CoffreMemoire::refusant()),
        )
        .unwrap();
        let folder = backend.directory.join("cache/imports");
        let staged = stage_source(&folder, &original).unwrap();
        assert!(backend.import_temps.register(&folder, &staged));
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o555)).unwrap();
        backend
            .runtime
            .block_on(async { backend.discard_import(&staged).await });
        assert!(staged.exists(), "un échec de suppression ne doit pas compter comme supprimé");
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            backend.close_import_temps(),
            1,
            "la propriété survit à l'échec et la fermeture retente"
        );
        assert!(!staged.exists());
        assert!(original.exists(), "l'original reste intact");
    }

    /// Branche `choose` de `media_import` : une sonde en erreur ne doit pas
    /// relâcher la copie stagée avant que sa suppression ait réussi. Sous
    /// refus de suppression (permissions POSIX), la copie reste possédée et
    /// part à la fermeture ; l'original et une sentinelle d'une autre
    /// instance survivent aux deux tentatives.
    #[cfg(unix)]
    #[test]
    fn a_failed_probe_keeps_the_staged_copy_owned_until_removal_succeeds() {
        use crate::config::Preferences;
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir().unwrap();
        let original = directory.path().join("original.mp4");
        let original_bytes = b"pas une video".to_vec();
        std::fs::write(&original, &original_bytes).unwrap();
        let (backend, _events) = Backend::with_vault(
            directory.path().into(),
            &Preferences::default(),
            std::sync::Arc::new(sion_matrix::CoffreMemoire::refusant()),
        )
        .unwrap();
        let folder = backend.directory.join("cache/imports");
        let staged = stage_source(&folder, &original).unwrap();
        assert!(backend.import_temps.register(&folder, &staged));
        let sentinel = folder.join("source-autre-instance.wav");
        std::fs::write(&sentinel, b"sentinelle").unwrap();
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o555)).unwrap();
        let job = MediaJob::reserve("test-probe-rollback".into()).unwrap();
        let error = backend
            .runtime
            .block_on(async { backend.probe_registered_staged(job, &folder, &staged).await })
            .expect_err("la sonde doit refuser un faux MP4");
        assert!(
            error
                .to_string()
                .contains(t("gpui.ui.cannot_play_this_file")),
            "l'erreur de la sonde doit être rendue telle quelle : {error}"
        );
        assert!(
            staged.exists(),
            "une suppression refusée laisse la copie sur disque"
        );
        assert!(
            backend
                .import_temps
                .paths
                .lock_or_recover()
                .contains(&staged),
            "une suppression refusée garde la copie dans le registre"
        );
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            backend.close_import_temps(),
            1,
            "la fermeture retente la suppression et compte la copie"
        );
        assert!(!staged.exists(), "la copie part une fois le dossier libéré");
        assert!(
            sentinel.exists(),
            "une sentinelle non enregistrée survit au nettoyage"
        );
        assert_eq!(
            std::fs::read(&original).unwrap(),
            original_bytes,
            "l'original reste intact"
        );
    }

    /// La branche de fermeture vide le registre attaché au backend sans
    /// attendre un dispatch d'action ni arrêter les services globaux.
    #[test]
    fn backend_shutdown_discards_the_imports_it_still_owns() {
        use crate::config::Preferences;
        let directory = tempfile::tempdir().unwrap();
        let original = directory.path().join("prise.wav");
        std::fs::write(&original, b"RIFF-faux-audio").unwrap();
        let (backend, _events) = Backend::with_vault(
            directory.path().into(),
            &Preferences::default(),
            std::sync::Arc::new(sion_matrix::CoffreMemoire::refusant()),
        )
        .unwrap();
        let folder = backend.directory.join("cache/imports");
        let staged = stage_source(&folder, &original).unwrap();
        assert!(backend.import_temps.register(&folder, &staged));
        assert_eq!(backend.close_import_temps(), 1);
        assert!(!staged.exists(), "la sortie supprime la source enregistrée");
        assert!(original.exists(), "l'original reste intact");
    }

    /// L'empreinte d'un envoi couvre le type, la source et la plage arrondie
    /// au millième : un clip préparé ne vaut que pour cette sélection exacte,
    /// et l'écho du backend doit produire la même chaîne.
    #[test]
    fn an_import_fingerprint_covers_kind_source_and_millisecond_range() {
        let range = TimeRange {
            start: 1.5,
            end: 8.25,
        };
        let sound = import_fingerprint(false, Some("cache/imports/source-a.ogg"), None, range);
        assert_eq!(
            sound,
            import_fingerprint(false, Some("cache/imports/source-a.ogg"), None, range),
            "la même sélection rend la même empreinte"
        );
        assert_ne!(
            sound,
            import_fingerprint(true, Some("cache/imports/source-a.ogg"), None, range),
            "un mème et un son ne partagent pas un clip préparé"
        );
        assert_ne!(
            sound,
            import_fingerprint(false, Some("cache/imports/source-b.ogg"), None, range),
            "changer de source invalide le clip préparé"
        );
        assert_ne!(
            sound,
            import_fingerprint(false, Some("cache/imports/source-a.ogg"), None, TimeRange { start: 1.5, end: 8.251 }),
            "un millième de plus est une autre plage"
        );
        // L'écho `import_fields` du backend doit reproduire l'empreinte de la
        // demande, sinon la reprise d'envoi jetterait un clip valide.
        let echoed = json!({
            "meme": false,
            "source_staged": "cache/imports/source-a.ogg",
            "url": "",
            "start": "1.500",
            "end": "8.250",
        });
        assert_eq!(import_fields_fingerprint(false, &echoed), Some(sound));
        // Sans plage lisible, aucune reprise : jamais un clip à l'aveugle.
        assert_eq!(import_fields_fingerprint(false, &json!({"meme": false})), None);
    }

    /// Une intention d'envoi/test n'est consommée qu'une fois et seulement
    /// pour la préparation qu'elle a demandée.
    #[test]
    fn an_import_intent_is_single_use_and_correlated_with_its_job() {
        let mut draft = ImportDraft::new("@moi:sion.test", "!board:sion.test");
        draft.pending = Some(ImportPending {
            intent: ImportIntent::Send,
            job: 7,
            fingerprint: "sound|||0.000|20.000".into(),
        });
        assert_eq!(draft.take_pending(8), None, "un autre job ne consomme pas l'intention");
        assert_eq!(draft.pending.as_ref().map(|p| p.intent), Some(ImportIntent::Send));
        assert_eq!(draft.take_pending(7).map(|p| p.intent), Some(ImportIntent::Send));
        assert_eq!(draft.take_pending(7), None, "l'intention ne sert qu'une fois");
        draft.pending = Some(ImportPending {
            intent: ImportIntent::Test,
            job: 9,
            fingerprint: "meme|source-mp4||0.000|2.500".into(),
        });
        draft.clear_prepared();
        assert!(draft.pending.is_none(), "changer de sélection annule la continuation");
    }

    /// Le clic « Télécharger » sans analyse n'enchaîne que sur la sonde qu'il a
    /// lancée, à l'adresse qu'il a demandée, et une seule fois : une autre
    /// sonde, une adresse changée ou un second résultat ne prolongent rien.
    #[test]
    fn a_one_click_download_continues_only_its_own_probe_once() {
        let mut draft = ImportDraft::new("@moi:sion.test", "!board:sion.test");
        draft.url = Some("http://a/court".into());
        draft.download_intent = Some(UrlDownloadIntent {
            job: 12,
            url: "http://a/court".into(),
        });
        assert_eq!(
            draft.take_download_intent(13, Some("http://a/court")),
            None,
            "une autre sonde ne prolonge pas le clic"
        );
        assert!(
            draft.download_intent.is_some(),
            "l'intention attend encore sa propre sonde"
        );
        assert_eq!(
            draft.take_download_intent(12, Some("http://a/autre")),
            None,
            "une adresse changée ne télécharge rien"
        );
        assert!(
            draft.download_intent.is_none(),
            "un résultat, même refusé, consomme l'intention"
        );
        draft.download_intent = Some(UrlDownloadIntent {
            job: 14,
            url: "http://a/court".into(),
        });
        assert_eq!(
            draft
                .take_download_intent(14, Some("http://a/court"))
                .map(|intent| intent.url),
            Some("http://a/court".into())
        );
        assert_eq!(
            draft.take_download_intent(14, Some("http://a/court")),
            None,
            "une seule continuation par clic"
        );
        draft.download_intent = Some(UrlDownloadIntent {
            job: 15,
            url: "http://a/court".into(),
        });
        draft.clear_prepared();
        assert!(
            draft.download_intent.is_none(),
            "une réinitialisation efface l'intention"
        );
    }
}
