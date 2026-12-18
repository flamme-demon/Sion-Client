//! Cœur pur du découpeur audio de la soundboard — référence `AudioTrimmer.tsx`.
//!
//! Ce module ne dépend ni de GPUI ni d'aucune E/S : il porte les règles du
//! découpeur Tauri (pics, fenêtre vue d'ensemble/zoom, sélection, curseur,
//! gestes, bornes de la board, lecture, gain) sous forme de fonctions et d'un
//! état testables seuls :
//!
//! ```sh
//! rustc --edition=2024 --test sion-gpui/src/ui/audio_trim.rs -o /tmp/audio_trim
//! /tmp/audio_trim
//! ```
//!
//! Déclaré par `ui/mod.rs` depuis le lot 3B : le composant
//! `SionApp::render_sound_trimmer` (`ui/board_import.rs`) porte les pistes, les
//! gestes et la préécoute, et les bornes texte du formulaire sont son miroir
//! resynchronisé avant chaque payload.
//!
//! ## Contrat de branchement
//!
//! **Unités.** Secondes en `f64` partout dans ce module ; millisecondes
//! seulement aux frontières du décodeur (`decode_bounds`). Gain en `f32` entre
//! 0 et 3, pas de 0,05 (`quantize_gain`). Les bornes de sélection viennent de
//! `crate::imports::{SOUND_MIN_SECONDS, SOUND_MAX_SECONDS}` (0,3 / 20 s), pas
//! de constantes locales : `Trimmer::new(duration, min, max)` les reçoit.
//!
//! **Pics (une passe, hors thread UI).** `video_loader::available()` →
//! `Decoder::info(path)` pour `duration_ms` (un fichier sans durée est refusé,
//! comme `imports::probe`) → `PeakEnvelope::new(8_000)` (8 kHz suffit :
//! chaque cellule fait 10 ms, toujours plus fine que le pixel d'une piste de
//! 600 px sur une fenêtre ≥ 20 s) → `Decoder::decode_audio(path, 0, max_ms, 2,
//! 8_000, &stopped, |pcm, _| { envelope.push(pcm, 2); true })` dans
//! `tokio::task::spawn_blocking`. L'appel est bloquant : jamais dans un
//! `cx.spawn` GPUI. `max_ms = (duration * 1000.).ceil() as u32` (l'ABI accepte
//! jusqu'à 24 h) ; `stopped` est l'`AtomicBool` de la modale, armé à la
//! fermeture ; après l'appel, jeter l'enveloppe si `stopped` est armé.
//! Mémoire : 8 octets par cellule, ~2,9 Mo par heure, indépendante du fichier.
//! Les pics de la vue d'ensemble sont `PeakEnvelope::peaks(600)` ; ceux du zoom
//! `PeakEnvelope::peaks_range(zoom.start, zoom.end, 600)`. Les fonctions
//! `peaks`/`peaks_range` sur échantillons restent la référence exacte (tests et
//! fichiers courts déjà en mémoire).
//!
//! **Lecture.** « ▶ Lire » (`Trimmer::play`) part du curseur s'il est dans
//! la sélection, sinon de son début, et s'arrête à la fin de la sélection ;
//! « Tester » (`Trimmer::play_selection`) rejoue la sélection entière. Les
//! deux passent par `decode_bounds(span)` → `decode_audio(path, offset_ms,
//! duration_ms, 2, 48_000, &stopped, …)` → mixage mono `(l + r) / 2` →
//! `media::play_short_audio(samples, gain, alive)`. `alive` et `stopped` sont
//! armés à Pause et à la fermeture ; la boucle de sortie teste `alive` toutes
//! les 10 ms, donc l'arrêt est immédiat. Ne pas passer par `media::play_clip` :
//! il décode 20 s fixes et supprime son fichier d'entrée, sans plage ni
//! curseur. Le curseur avance avec une horloge UI de 50 ms
//! (`PlaySpan::cursor_after`) et la vue le suit (`Trimmer::show`) ; à Pause il
//! reste où la lecture s'est arrêtée (c'est lui que « Début ici » / « Fin
//! ici » utiliseront), à la fin naturelle il revient au départ de la lecture.
//!
//! **Piste et gestes.** Une seule piste montre `Trimmer::view()` (toute la
//! source, ou un zoom libre : molette, touches + et −, mini-carte) ; ses pics
//! viennent de `PeakEnvelope::peaks_range(view.start, view.end, 600)`. Le
//! dernier zoom (hors loupe) est mémorisé : « Tout voir » décoché
//! (`Trimmer::toggle_all`), le premier + depuis la vue entière
//! (`Trimmer::zoom_in`) et la mini-carte y reviennent ; sans zoom mémorisé,
//! ils cadrent la sélection avec `FIT_MARGIN` de chaque côté.
//! `Trimmer::hit` choisit le geste à l'appui (poignée, sélection, nouvelle
//! sélection) ; un appui sans déplacement pose le curseur ; le curseur suit
//! le bord saisi ; maintenir une poignée ouvre une loupe de 3 s
//! (`Trimmer::open_loupe`), refermée au relâché. Les bords s'aimantent aux
//! silences de l'enveloppe (`PeakEnvelope::silences`) quand l'aimant est actif.
//!
//! **Tâches et nettoyage.** Une seule tâche de décodage de pics et une seule
//! préécoute à la fois (l'entité garde `Option<…>` et arme l'ancien
//! `AtomicBool`) ; rien à supprimer sur disque. Une source = un `Trimmer` neuf
//! (Tauri remonte le composant par `key`), jamais une `duration` changée en
//! place. À la fermeture : armer les `AtomicBool`, abandonner l'enveloppe et les
//! échantillons de préécoute.
//! La conservation de l'original (fenêtre complète, ≤ 20 s, ≤ 1 Mio) reste chez
//! `crate::imports::{is_full_window, keep_original}` : ce module ne la duplique
//! pas, il fournit seulement `Region::{start, end}`.

/// Largeur de référence des pistes Tauri (`CANVAS_W`).
pub const CANVAS_WIDTH: f32 = 600.0;
/// Cadrage sur la sélection, quand la mini-carte ou « Tout voir » zoome sans
/// zoom mémorisé : la sélection occupe environ 77 % de la piste (marge de 15 %
/// de sa longueur de chaque côté).
pub const FIT_MARGIN: f64 = 0.15;
/// Plus petite fenêtre de vue (zoom maximal), en secondes.
pub const MIN_VIEW_SECONDS: f64 = 1.0;
/// Fenêtre de la loupe, ouverte en maintenant une poignée sans bouger.
pub const LOUPE_SECONDS: f64 = 3.0;
/// Facteur d'un cran de zoom (touches + et −, boutons).
pub const ZOOM_STEP: f64 = 0.6;
/// En dessous de ce déplacement (px), un appui reste un clic.
pub const CLICK_SLOP_PX: f32 = 4.0;
/// Rayon de prise d'une poignée, de part et d'autre de son bord (px).
pub const HANDLE_GRAB_PX: f32 = 10.0;
/// Rayon d'aimantation d'un bord vers un silence (px de la piste).
pub const SNAP_PX: f32 = 12.0;
/// Silence : sous cette fraction du pic du fichier…
pub const SILENCE_LEVEL: f32 = 0.05;
/// … jamais sous ce plancher absolu (≈ −50 dBFS)…
pub const SILENCE_FLOOR: f32 = 0.003;
/// … pendant au moins cette durée.
pub const SILENCE_MIN_SECONDS: f64 = 0.25;
/// Un début aimanté se cale un peu avant l'attaque, une fin un peu après la
/// chute : l'aimant ne rogne jamais le son.
pub const SNAP_LEAD_SECONDS: f64 = 0.04;
pub const SNAP_TAIL_SECONDS: f64 = 0.06;
/// Pas du curseur aux flèches, et avec Maj.
pub const NUDGE_SECONDS: f64 = 0.1;
pub const NUDGE_FAST_SECONDS: f64 = 1.0;
/// Durée minimale d'une lecture, comme `playSlice` (Tauri).
pub const MIN_PLAY_SECONDS: f64 = 0.05;
/// Pas du curseur de gain (`SOUND_GAIN_*` de `soundboardService.ts`).
pub const GAIN_STEP: f32 = 0.05;
/// Gain par défaut de la soundboard.
pub const GAIN_DEFAULT: f32 = 1.0;
/// Gain maximal de la soundboard.
pub const GAIN_MAX: f32 = 3.0;
/// Gain minimal de la soundboard.
pub const GAIN_MIN: f32 = 0.0;
/// Résolution de l'enveloppe de pics : 10 ms par cellule.
pub const ENVELOPE_CELL_SECONDS: f64 = 0.01;
/// Nombre de colonnes d'une piste (`CANVAS_W`).
pub const PEAK_BUCKETS: usize = 600;

/// Un pic min/max normalisé dans `[-1, 1]`, comme `{ min, max }` du canvas.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Peak {
    pub min: f32,
    pub max: f32,
}

impl Peak {
    /// Cellule sans échantillon : Tauri peint alors une barre nulle.
    pub const SILENT: Self = Self { min: 0.0, max: 0.0 };
}

/// Accumulateur min/max ; `None` distingue une cellule vide d'un vrai zéro.
#[derive(Clone, Copy, Debug, Default)]
struct Extent {
    min: Option<f32>,
    max: Option<f32>,
}

impl Extent {
    fn add(&mut self, value: f32) {
        self.min = Some(self.min.map_or(value, |current| current.min(value)));
        self.max = Some(self.max.map_or(value, |current| current.max(value)));
    }

    fn merge(&mut self, peak: Peak) {
        self.add(peak.min);
        self.add(peak.max);
    }

    fn peak(self) -> Peak {
        match (self.min, self.max) {
            (Some(min), Some(max)) => Peak { min, max },
            _ => Peak::SILENT,
        }
    }
}

fn sanitize(seconds: f64) -> f64 {
    if seconds.is_finite() {
        seconds.max(0.0)
    } else {
        0.0
    }
}

#[cfg(test)]
fn scan(samples: &[i16], channels: usize, start: usize, end: usize) -> Peak {
    let mut extent = Extent::default();
    for frame in start..end {
        let base = frame * channels;
        for channel in 0..channels {
            extent.add(f32::from(samples[base + channel]) / 32768.0);
        }
    }
    extent.peak()
}

/// Pics de toute la piste, `buckets` colonnes, règle exacte de
/// `computePeaks` : `per = max(1, floor(frames / buckets))`, le reliquat de
/// fin est ignoré, chaque colonne est normalisée dans `[-1, 1]`.
///
/// À la différence de la référence, qui ne lit que `getChannelData(0)`, tous
/// les canaux sont scannés : un fichier stéréo dont le canal gauche est muet
/// affiche quand même sa forme d'onde.
///
/// La production passe par [`PeakEnvelope`] (une passe pendant le décodage) ;
/// cette variante sur échantillons reste la référence exacte des tests et des
/// fichiers courts déjà en mémoire.
#[cfg(test)]
pub fn peaks(samples: &[i16], channels: usize, buckets: usize) -> Vec<Peak> {
    if buckets == 0 {
        return Vec::new();
    }
    let channels = channels.max(1);
    let frames = samples.len() / channels;
    let per = (frames / buckets).max(1);
    (0..buckets)
        .map(|bucket| {
            let start = (bucket * per).min(frames);
            let end = (start + per).min(frames);
            scan(samples, channels, start, end)
        })
        .collect()
}

/// Pics de la sous-plage `[start_sec, end_sec]`, règle exacte de
/// `computePeaksRange` : bornes en échantillons `floor(start * sr)` /
/// `ceil(end * sr)`, puis même découpage que [`peaks`].
#[cfg(test)]
pub fn peaks_range(
    samples: &[i16],
    channels: usize,
    sample_rate: u32,
    start_sec: f64,
    end_sec: f64,
    buckets: usize,
) -> Vec<Peak> {
    if buckets == 0 {
        return Vec::new();
    }
    let channels = channels.max(1);
    let frames = samples.len() / channels;
    let rate = f64::from(sample_rate.max(1));
    let first = ((sanitize(start_sec) * rate).floor() as usize).min(frames);
    let last = ((sanitize(end_sec) * rate).ceil() as usize).min(frames);
    let span = last.saturating_sub(first).max(1);
    let per = (span / buckets).max(1);
    (0..buckets)
        .map(|bucket| {
            let start = first + bucket * per;
            let end = (start + per).min(last);
            if start >= end {
                Peak::SILENT
            } else {
                scan(samples, channels, start, end)
            }
        })
        .collect()
}

/// Enveloppe de pics construite pendant le décodage, sans conserver les
/// échantillons : 8 octets par cellule de 10 ms, soit ~2,9 Mo par heure.
///
/// `push` consomme du PCM entrelacé dans l'ordre du flux ; les tranches
/// peuvent couper n'importe où, la cellule en cours est accumulée entre les
/// appels. Une tranche dont la longueur n'est pas un multiple de `channels`
/// ignore sa dernière trame incomplète (le décodeur n'en produit jamais).
#[derive(Clone, Debug)]
pub struct PeakEnvelope {
    rate: u32,
    cell_frames: usize,
    cells: Vec<Peak>,
    pending: Extent,
    pending_frames: usize,
    frames: u64,
}

impl PeakEnvelope {
    pub fn new(sample_rate: u32) -> Self {
        let rate = sample_rate.max(1);
        let cell_frames = ((f64::from(rate) * ENVELOPE_CELL_SECONDS).round() as usize).max(1);
        Self {
            rate,
            cell_frames,
            cells: Vec::new(),
            pending: Extent::default(),
            pending_frames: 0,
            frames: 0,
        }
    }

    pub fn push(&mut self, samples: &[i16], channels: usize) {
        let channels = channels.max(1);
        let frames = samples.len() / channels;
        for frame in 0..frames {
            let base = frame * channels;
            for channel in 0..channels {
                self.pending
                    .add(f32::from(samples[base + channel]) / 32768.0);
            }
            self.pending_frames += 1;
            self.frames += 1;
            if self.pending_frames == self.cell_frames {
                self.cells.push(self.pending.peak());
                self.pending = Extent::default();
                self.pending_frames = 0;
            }
        }
    }

    /// Durée réellement décodée, en secondes.
    pub fn duration(&self) -> f64 {
        self.frames as f64 / f64::from(self.rate)
    }

    /// Taux de décodage demandé (taille de cellule et durée en dépendent).
    #[cfg(test)]
    pub fn sample_rate(&self) -> u32 {
        self.rate
    }

    fn cell_seconds(&self) -> f64 {
        self.cell_frames as f64 / f64::from(self.rate)
    }

    fn cell_count(&self) -> usize {
        self.cells.len() + usize::from(self.pending_frames > 0)
    }

    fn cell(&self, index: usize) -> Peak {
        if index < self.cells.len() {
            self.cells[index]
        } else if index == self.cells.len() && self.pending_frames > 0 {
            self.pending.peak()
        } else {
            Peak::SILENT
        }
    }

    fn range_peak(&self, first: usize, last: usize) -> Peak {
        let mut extent = Extent::default();
        for index in first..last {
            extent.merge(self.cell(index));
        }
        extent.peak()
    }

    /// Pics de toute la piste décodée, même règle de colonnes que [`peaks`].
    pub fn peaks(&self, buckets: usize) -> Vec<Peak> {
        if buckets == 0 {
            return Vec::new();
        }
        let cells = self.cell_count();
        let per = (cells / buckets).max(1);
        (0..buckets)
            .map(|bucket| {
                let start = (bucket * per).min(cells);
                let end = (start + per).min(cells);
                self.range_peak(start, end)
            })
            .collect()
    }

    /// Pics de `[start_sec, end_sec]`, mêmes colonnes que [`peaks_range`].
    /// Les bornes sont converties en cellules avec une tolérance de 1e-9 pour
    /// qu'une borne exactement sur une frontière de cellule ne déborde pas.
    pub fn peaks_range(&self, start_sec: f64, end_sec: f64, buckets: usize) -> Vec<Peak> {
        if buckets == 0 {
            return Vec::new();
        }
        let cells = self.cell_count();
        if cells == 0 {
            return vec![Peak::SILENT; buckets];
        }
        let cell_seconds = self.cell_seconds().max(f64::MIN_POSITIVE);
        let first = (((sanitize(start_sec) / cell_seconds) + 1e-9).floor() as usize).min(cells);
        let last = (((sanitize(end_sec) / cell_seconds) - 1e-9).ceil() as usize).min(cells);
        let span = last.saturating_sub(first).max(1);
        let per = (span / buckets).max(1);
        (0..buckets)
            .map(|bucket| {
                let start = first + bucket * per;
                let end = (start + per).min(last);
                self.range_peak(start, end)
            })
            .collect()
    }

    /// Silences de la piste, en secondes : cellules sous `SILENCE_LEVEL` du
    /// pic du fichier (jamais sous `SILENCE_FLOOR`) pendant au moins
    /// `SILENCE_MIN_SECONDS`. Une piste muette n'en a aucun : rien à quoi
    /// s'aimanter.
    pub fn silences(&self) -> Vec<(f64, f64)> {
        let level = |peak: Peak| peak.max.abs().max(peak.min.abs());
        let cells = self.cell_count();
        let loudest = (0..cells)
            .map(|index| level(self.cell(index)))
            .fold(0.0f32, f32::max);
        if loudest <= SILENCE_FLOOR {
            return Vec::new();
        }
        let threshold = (loudest * SILENCE_LEVEL).max(SILENCE_FLOOR);
        let cell_seconds = self.cell_seconds();
        let duration = self.duration();
        let mut silences = Vec::new();
        let mut run = None;
        for index in 0..=cells {
            let quiet = index < cells && level(self.cell(index)) < threshold;
            match (quiet, run) {
                (true, None) => run = Some(index),
                (false, Some(first)) => {
                    let start = first as f64 * cell_seconds;
                    let end = (index as f64 * cell_seconds).min(duration);
                    if end - start >= SILENCE_MIN_SECONDS - 1e-9 {
                        silences.push((start, end));
                    }
                    run = None;
                }
                _ => {}
            }
        }
        silences
    }
}

/// Sélection `[start, end]` en secondes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Region {
    pub start: f64,
    pub end: f64,
}

impl Region {
    pub fn length(self) -> f64 {
        (self.end - self.start).max(0.0)
    }

    /// Ramène une région dans les bornes de la board et du fichier. Une source
    /// plus courte que le minimum garde sa durée entière (Tauri peut alors
    /// produire une fin hors fichier ; ici la région reste valide).
    pub fn normalised(
        start: f64,
        end: f64,
        duration: f64,
        min_seconds: f64,
        max_seconds: f64,
    ) -> Self {
        let duration = sanitize(duration);
        let min = sanitize(min_seconds).min(duration);
        let max = sanitize(max_seconds).max(min);
        let start = sanitize(start).min((duration - min).max(0.0));
        let ceiling = (start + max).min(duration);
        let end = sanitize(end).max(start + min).min(ceiling);
        Self { start, end }
    }
}

/// Fenêtre de temps que montre la piste : toute la source, ou un zoom.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub start: f64,
    pub end: f64,
}

impl View {
    pub fn span(self) -> f64 {
        (self.end - self.start).max(0.0)
    }

    pub fn lane(self, width: f32) -> Lane {
        Lane::new(self.start, self.end, width)
    }

    #[cfg(test)]
    pub fn contains_time(self, seconds: f64) -> bool {
        seconds >= self.start && seconds <= self.end
    }
}

/// Piste peinte : un intervalle de temps projeté sur `width` pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lane {
    pub start: f64,
    pub end: f64,
    pub width: f32,
}

impl Lane {
    pub fn new(start: f64, end: f64, width: f32) -> Self {
        Self {
            start,
            end: end.max(start),
            width: width.max(1.0),
        }
    }

    #[cfg(test)]
    pub fn overview(duration: f64) -> Self {
        Self::new(0.0, duration, CANVAS_WIDTH)
    }

    pub fn span(&self) -> f64 {
        (self.end - self.start).max(0.001)
    }

    pub fn seconds_per_pixel(&self) -> f64 {
        self.span() / f64::from(self.width)
    }

    pub fn time_at(&self, x: f32) -> f64 {
        self.start + f64::from(x.clamp(0.0, self.width)) * self.seconds_per_pixel()
    }

    #[cfg(test)]
    pub fn x_at(&self, seconds: f64) -> f32 {
        (((seconds - self.start) / self.seconds_per_pixel()) as f32).clamp(0.0, self.width)
    }

    /// Abscisse d'un temps, non bornée : un bord hors de la vue tombe hors
    /// de la piste.
    pub fn x_of(&self, seconds: f64) -> f32 {
        ((seconds - self.start) / self.seconds_per_pixel()) as f32
    }

    #[cfg(test)]
    pub fn percent(&self, seconds: f64) -> f32 {
        (((seconds - self.start) / self.span()) * 100.0).clamp(0.0, 100.0) as f32
    }

    #[cfg(test)]
    pub fn contains(&self, seconds: f64) -> bool {
        seconds >= self.start && seconds <= self.end
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DragMode {
    /// Déplace la sélection entière.
    Body,
    /// Bord gauche (début).
    Left,
    /// Bord droit (fin).
    Right,
    /// Nouvelle sélection tirée depuis le point d'appui.
    New,
}

/// Geste en cours. Les bords suivent le temps sous le pointeur (la vue peut
/// changer en route : loupe) ; le corps garde l'écart pris à l'appui.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drag {
    pub mode: DragMode,
    origin_x: f32,
    origin_time: f64,
    start0: f64,
    end0: f64,
    moved: bool,
    limited: bool,
    loupe: Option<View>,
}

/// Fin d'un geste.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DragEnd {
    /// Aucun geste en cours.
    None,
    /// Appui sans déplacement : le curseur est posé à ce temps.
    Click(f64),
    /// La sélection a bougé.
    Moved,
    /// Loupe refermée sans déplacement : rien n'a changé.
    Loupe,
}

/// Intervalle de lecture calculé pour l'audio.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlaySpan {
    pub start: f64,
    pub end: f64,
}

impl PlaySpan {
    pub fn duration(&self) -> f64 {
        (self.end - self.start).max(0.0)
    }

    pub fn is_playable(&self) -> bool {
        self.end > self.start
    }

    /// Position du curseur après `elapsed` secondes de lecture.
    pub fn cursor_after(&self, elapsed: f64) -> f64 {
        (self.start + sanitize(elapsed)).min(self.end)
    }

    pub fn exhausted(&self, elapsed: f64) -> bool {
        sanitize(elapsed) >= self.duration()
    }
}

/// Bornes à passer à `Decoder::decode_audio` pour la préécoute.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecodeBounds {
    pub offset_ms: u64,
    pub duration_ms: u32,
}

pub fn decode_bounds(span: PlaySpan) -> DecodeBounds {
    let offset_ms = (sanitize(span.start) * 1000.0).round() as u64;
    let duration_ms = ((span.duration() * 1000.0).round().max(1.0)) as u32;
    DecodeBounds {
        offset_ms,
        duration_ms,
    }
}

/// Borne sans paniquer (`f64::clamp` panique si `low > high`).
fn bound(value: f64, low: f64, high: f64) -> f64 {
    value.max(low).min(high)
}

/// Candidat le plus proche de `time` à moins de `tolerance`, sinon `time`.
fn nearest(candidates: impl Iterator<Item = f64>, time: f64, tolerance: f64) -> f64 {
    let mut best = time;
    let mut distance = tolerance;
    for candidate in candidates {
        let gap = (candidate - time).abs();
        if gap <= distance {
            distance = gap;
            best = candidate;
        }
    }
    best
}

/// État du découpeur : région, curseur, vue, geste en cours et aimant. Il ne
/// suit pas la lecture audio (l'entité GPUI garde le `PlaySpan` et le drapeau
/// d'arrêt).
///
/// Une seule piste, zoomable : le clic pose toujours le curseur, glisser un
/// bord le déplace (le curseur le suit), glisser la sélection la déplace,
/// glisser ailleurs en tire une nouvelle. Le curseur existe toujours : « Début
/// ici » et « Fin ici » ne sont jamais grisés.
#[derive(Clone, Debug)]
pub struct Trimmer {
    duration: f64,
    min_seconds: f64,
    max_seconds: f64,
    region: Region,
    cursor: f64,
    view: View,
    /// Dernière vue zoomée hors loupe : « Tout voir » décoché et la mini-carte
    /// y reviennent, réglages du + compris.
    last_zoom: Option<View>,
    drag: Option<Drag>,
    navigating: bool,
    silences: Vec<(f64, f64)>,
    snap: bool,
    lock: bool,
}

impl Trimmer {
    /// `duration` en secondes, bornes de sélection en secondes. Le lot 3B passe
    /// `crate::imports::SOUND_MIN_SECONDS` / `SOUND_MAX_SECONDS`.
    pub fn new(duration: f64, min_seconds: f64, max_seconds: f64) -> Self {
        let duration = sanitize(duration);
        let min_seconds = sanitize(min_seconds);
        let max_seconds = sanitize(max_seconds).max(min_seconds);
        let region = Region::normalised(0.0, max_seconds, duration, min_seconds, max_seconds);
        Self {
            duration,
            min_seconds,
            max_seconds,
            region,
            cursor: region.start,
            view: View {
                start: 0.0,
                end: duration,
            },
            last_zoom: None,
            drag: None,
            navigating: false,
            silences: Vec::new(),
            snap: true,
            lock: false,
        }
    }

    /// Raccourci des bornes de la soundboard (0,3–20 s), pour les tests et un
    /// appelant autonome ; le branchement doit préférer [`Trimmer::new`] avec
    /// les constantes d'`imports`.
    #[cfg(test)]
    pub fn sound(duration: f64) -> Self {
        Self::new(duration, 0.3, 20.0)
    }

    pub fn duration(&self) -> f64 {
        self.duration
    }

    #[cfg(debug_assertions)]
    pub fn min_seconds(&self) -> f64 {
        self.min_seconds
    }

    pub fn max_seconds(&self) -> f64 {
        self.max_seconds
    }

    /// Minimum effectif : une source plus courte que le minimum garde sa
    /// longueur, sinon la fenêtre minimale est celle de la board.
    fn min_window(&self) -> f64 {
        self.min_seconds.min(self.duration)
    }

    fn normalise(&mut self, start: f64, end: f64) -> Region {
        self.region = Region::normalised(
            start,
            end,
            self.duration,
            self.min_seconds,
            self.max_seconds,
        );
        self.region
    }

    pub fn region(&self) -> Region {
        self.region
    }

    pub fn cursor(&self) -> f64 {
        self.cursor
    }

    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    #[cfg(test)]
    pub fn set_region(&mut self, start: f64, end: f64) -> Region {
        self.normalise(start, end)
    }

    /// Place le curseur ; il persiste à l'arrêt de la lecture pour que « Début
    /// ici » et « Fin ici » puissent s'y caler.
    pub fn set_cursor(&mut self, seconds: f64) {
        self.cursor = sanitize(seconds).min(self.duration);
    }

    /// Flèches : déplace le curseur et garde la vue dessus.
    pub fn nudge_cursor(&mut self, delta: f64) {
        if delta.is_finite() {
            self.set_cursor(self.cursor + delta);
            self.show(self.cursor);
        }
    }

    // --- Vue ---------------------------------------------------------------

    pub fn view(&self) -> View {
        self.view
    }

    /// La piste montre-t-elle moins que toute la source ?
    pub fn zoomed(&self) -> bool {
        self.view.span() < self.duration - 1e-6
    }

    fn min_view(&self) -> f64 {
        MIN_VIEW_SECONDS.min(self.duration)
    }

    /// Fenêtre de vue bornée : au moins `MIN_VIEW_SECONDS`, au plus la source,
    /// jamais hors du fichier.
    pub fn set_view(&mut self, start: f64, end: f64) -> View {
        if self.duration <= 0.0 {
            self.view = View {
                start: 0.0,
                end: 0.0,
            };
            return self.view;
        }
        let span = if (end - start).is_finite() {
            bound(end - start, self.min_view(), self.duration)
        } else {
            self.duration
        };
        let start = if start.is_finite() {
            bound(start, 0.0, self.duration - span)
        } else {
            0.0
        };
        self.view = View {
            start,
            end: start + span,
        };
        // La loupe est un aperçu passager : elle ne remplace pas le zoom choisi.
        if self.zoomed() && !self.loupe_open() {
            self.last_zoom = Some(self.view);
        }
        self.view
    }

    /// Zoom autour de `center` : `factor` < 1 rapproche, > 1 éloigne. Le temps
    /// sous le pointeur reste sous le pointeur.
    pub fn zoom_at(&mut self, center: f64, factor: f64) -> View {
        let factor = if factor.is_finite() && factor > 0.0 {
            factor
        } else {
            1.0
        };
        let center = sanitize(center).min(self.duration);
        let old = self.view.span();
        let span = bound(old * factor, self.min_view(), self.duration);
        // Proportion gardée même quand le zoom bute sur ses bornes.
        let ratio = if old > 0.0 {
            bound((center - self.view.start) / old, 0.0, 1.0)
        } else {
            0.5
        };
        let start = center - span * ratio;
        self.set_view(start, start + span)
    }

    pub fn zoom_all(&mut self) -> View {
        self.set_view(0.0, self.duration)
    }

    /// « Tout voir » (touche 0) bascule : coché, toute la source ; décoché, le
    /// dernier zoom revient tel quel s'il montre encore le curseur, sinon à la
    /// même échelle autour de la sélection (ou du curseur si elle déborde).
    pub fn toggle_all(&mut self) -> View {
        if self.zoomed() {
            return self.zoom_all();
        }
        if let Some(view) = self.last_zoom
            && view.start <= self.cursor + 1e-9
            && self.cursor <= view.end + 1e-9
        {
            return self.set_view(view.start, view.end);
        }
        let span = self.zoom_span();
        let center = if self.region.length() <= span {
            (self.region.start + self.region.end) / 2.0
        } else {
            self.cursor
        };
        self.set_view(center - span / 2.0, center + span / 2.0)
    }

    /// Bouton + (touche +) : depuis la vue entière, droit au dernier zoom ou
    /// sur la sélection ; ensuite, un cran autour du curseur.
    pub fn zoom_in(&mut self) -> View {
        if self.zoomed() {
            self.zoom_at(self.cursor, ZOOM_STEP)
        } else {
            self.toggle_all()
        }
    }

    /// Échelle d'un zoom depuis la vue entière : celle du dernier zoom, sinon
    /// la sélection et sa marge (au plus la moitié de la source, pour que la
    /// mini-carte zoome toujours un peu).
    fn zoom_span(&self) -> f64 {
        self.last_zoom.map_or_else(
            || {
                (self.region.length() * (1.0 + 2.0 * FIT_MARGIN))
                    .min(self.duration * 0.5)
                    .max(self.min_view())
            },
            |view| view.span(),
        )
    }

    /// Défilement horizontal de la vue, sans changer son échelle.
    pub fn pan(&mut self, seconds: f64) -> View {
        if !seconds.is_finite() {
            return self.view;
        }
        let View { start, end } = self.view;
        self.set_view(start + seconds, end + seconds)
    }

    /// Ramène `seconds` dans la vue sans changer son échelle (lecture,
    /// flèches, temps tapé).
    pub fn show(&mut self, seconds: f64) {
        let span = self.view.span();
        if seconds < self.view.start {
            self.set_view(seconds - span * 0.1, seconds + span * 0.9);
        } else if seconds > self.view.end {
            self.set_view(seconds - span * 0.9, seconds + span * 0.1);
        }
    }

    /// Mini-carte : centre la vue sur `seconds`. Depuis la vue entière, zoome
    /// d'abord à l'échelle du dernier zoom, ou sur la sélection et sa marge.
    pub fn navigate(&mut self, seconds: f64) -> View {
        let span = if self.zoomed() {
            self.view.span()
        } else {
            self.zoom_span()
        };
        let center = sanitize(seconds).min(self.duration);
        self.set_view(center - span / 2.0, center + span / 2.0)
    }

    /// Appui dans la mini-carte : la vue suit le pointeur jusqu'au relâché.
    pub fn begin_navigate(&mut self, seconds: f64) -> View {
        self.navigating = true;
        self.navigate(seconds)
    }

    pub fn navigate_to(&mut self, seconds: f64) -> Option<View> {
        self.navigating.then(|| self.navigate(seconds))
    }

    pub fn end_navigate(&mut self) {
        self.navigating = false;
    }

    pub fn navigating(&self) -> bool {
        self.navigating
    }

    // --- Aimant et longueur fixe -------------------------------------------

    /// Silences de la source (enveloppe décodée), auxquels les bords
    /// s'aimantent.
    pub fn set_silences(&mut self, silences: Vec<(f64, f64)>) {
        self.silences = silences;
    }

    pub fn silences(&self) -> &[(f64, f64)] {
        &self.silences
    }

    pub fn snap(&self) -> bool {
        self.snap
    }

    pub fn toggle_snap(&mut self) -> bool {
        self.snap = !self.snap;
        self.snap
    }

    /// « Longueur fixe » : glisser hors de la sélection la déplace au lieu
    /// d'en tirer une nouvelle (choix d'un passage à durée imposée).
    pub fn lock(&self) -> bool {
        self.lock
    }

    pub fn toggle_lock(&mut self) -> bool {
        self.lock = !self.lock;
        self.lock
    }

    /// Début aimanté : juste avant l'attaque qui suit un silence.
    fn snap_start(&self, time: f64, tolerance: f64) -> f64 {
        if !self.snap {
            return time;
        }
        let duration = self.duration;
        nearest(
            self.silences
                .iter()
                .filter(|&&(_, end)| end < duration)
                .map(|&(_, end)| (end - SNAP_LEAD_SECONDS).max(0.0)),
            time,
            tolerance,
        )
    }

    /// Fin aimantée : juste après la chute qui précède un silence.
    fn snap_end(&self, time: f64, tolerance: f64) -> f64 {
        if !self.snap {
            return time;
        }
        let duration = self.duration;
        nearest(
            self.silences
                .iter()
                .filter(|&&(start, _)| start > 0.0)
                .map(|&(start, _)| (start + SNAP_TAIL_SECONDS).min(duration)),
            time,
            tolerance,
        )
    }

    // --- Gestes ------------------------------------------------------------

    /// Ce qu'un appui à `x` saisit : une poignée (la plus proche, à moins de
    /// `HANDLE_GRAB_PX`), le corps de la sélection, ou une nouvelle sélection
    /// (le corps en « longueur fixe »).
    pub fn hit(&self, x: f32, lane: Lane) -> DragMode {
        let start_x = lane.x_of(self.region.start);
        let end_x = lane.x_of(self.region.end);
        let to_start = (x - start_x).abs();
        let to_end = (x - end_x).abs();
        if to_start.min(to_end) <= HANDLE_GRAB_PX {
            return if to_start < to_end || (to_start == to_end && x < start_x) {
                DragMode::Left
            } else {
                DragMode::Right
            };
        }
        let time = lane.time_at(x);
        if self.lock || (time > self.region.start && time < self.region.end) {
            DragMode::Body
        } else {
            DragMode::New
        }
    }

    pub fn begin_drag(&mut self, mode: DragMode, x: f32, lane: Lane) {
        let mode = if self.lock && mode == DragMode::New {
            DragMode::Body
        } else {
            mode
        };
        self.drag = Some(Drag {
            mode,
            origin_x: x,
            origin_time: lane.time_at(x),
            start0: self.region.start,
            end0: self.region.end,
            moved: false,
            limited: false,
            loupe: None,
        });
    }

    /// Applique le geste à la position `x` de `lane` (la vue courante). Rien
    /// tant que le pointeur reste dans le rayon du clic.
    pub fn drag_to(&mut self, x: f32, lane: Lane) -> Option<Region> {
        let mut drag = self.drag?;
        if !drag.moved && (x - drag.origin_x).abs() < CLICK_SLOP_PX {
            return None;
        }
        drag.moved = true;
        let time = lane.time_at(x);
        let min = self.min_window();
        let max = self.max_seconds.max(min);
        let tolerance = (f64::from(SNAP_PX) * lane.seconds_per_pixel()).max(0.05);
        let (mut start, mut end) = (self.region.start, self.region.end);
        let mut limited = false;
        match drag.mode {
            DragMode::Body => {
                let length = drag.end0 - drag.start0;
                start = bound(
                    drag.start0 + time - drag.origin_time,
                    0.0,
                    (self.duration - length).max(0.0),
                );
                end = start + length;
            }
            DragMode::Left => {
                let wanted = self.snap_start(time, tolerance);
                let floor = (end - max).max(0.0);
                limited = wanted < floor - 1e-9;
                start = bound(wanted, floor, (end - min).max(0.0));
            }
            DragMode::Right => {
                let wanted = self.snap_end(time, tolerance);
                let ceiling = (start + max).min(self.duration);
                limited = wanted > ceiling + 1e-9;
                end = bound(wanted, (start + min).min(self.duration), ceiling);
            }
            DragMode::New => {
                let anchor = drag.origin_time;
                if time >= anchor {
                    start = self
                        .snap_start(anchor, tolerance)
                        .min((self.duration - min).max(0.0));
                    let wanted = self.snap_end(time, tolerance);
                    let ceiling = (start + max).min(self.duration);
                    limited = wanted > ceiling + 1e-9;
                    end = bound(wanted, (start + min).min(self.duration), ceiling);
                } else {
                    end = self.snap_end(anchor, tolerance).max(min);
                    let wanted = self.snap_start(time, tolerance);
                    let floor = (end - max).max(0.0);
                    limited = wanted < floor - 1e-9;
                    start = bound(wanted, floor, (end - min).max(0.0));
                }
            }
        }
        drag.limited = limited;
        self.drag = Some(drag);
        let region = self.normalise(start, end);
        // Le curseur suit le bord saisi : l'écran d'un mème montre l'image
        // exacte de la coupe.
        self.cursor = if drag.mode == DragMode::Right {
            region.end
        } else {
            region.start
        };
        Some(region)
    }

    /// Maintien d'une poignée sans bouger : la vue se resserre sur
    /// `LOUPE_SECONDS` autour du bord, qui reste sous le pointeur (`x` dans une
    /// piste de `width` px). `false` si le geste ne s'y prête pas.
    pub fn open_loupe(&mut self, x: f32, width: f32) -> bool {
        let Some(mut drag) = self.drag else {
            return false;
        };
        if drag.moved
            || drag.loupe.is_some()
            || !matches!(drag.mode, DragMode::Left | DragMode::Right)
            || self.view.span() <= LOUPE_SECONDS + 1e-9
        {
            return false;
        }
        let edge = if drag.mode == DragMode::Left {
            self.region.start
        } else {
            self.region.end
        };
        let fraction = f64::from((x / width.max(1.0)).clamp(0.0, 1.0));
        drag.loupe = Some(self.view);
        drag.origin_x = x;
        self.drag = Some(drag);
        self.set_view(
            edge - LOUPE_SECONDS * fraction,
            edge + LOUPE_SECONDS * (1.0 - fraction),
        );
        true
    }

    pub fn loupe_open(&self) -> bool {
        self.drag.is_some_and(|drag| drag.loupe.is_some())
    }

    /// Le geste en cours bute sur la durée maximale.
    pub fn limit_hit(&self) -> bool {
        self.drag.is_some_and(|drag| drag.limited)
    }

    /// Fin du geste : un appui sans déplacement pose le curseur, et la loupe
    /// rend la vue d'avant.
    pub fn end_drag(&mut self) -> DragEnd {
        let Some(drag) = self.drag.take() else {
            return DragEnd::None;
        };
        if let Some(view) = drag.loupe {
            self.view = view;
        }
        if drag.moved {
            DragEnd::Moved
        } else if drag.loupe.is_some() {
            DragEnd::Loupe
        } else {
            self.set_cursor(drag.origin_time);
            DragEnd::Click(self.cursor)
        }
    }

    // --- Bornes ------------------------------------------------------------

    /// Début posé (touche I, « Début ici », temps tapé). Une fin qui ne va
    /// plus avec ce début suit en gardant la longueur de la sélection.
    pub fn set_start(&mut self, seconds: f64) -> Region {
        let min = self.min_window();
        let max = self.max_seconds.max(min);
        let length = bound(self.region.length(), min, max);
        let start = sanitize(seconds).min((self.duration - min).max(0.0));
        let mut end = self.region.end;
        if !(end >= start + min - 1e-9 && end <= start + max + 1e-9) {
            end = (start + length).min(self.duration);
        }
        let region = self.normalise(start, end);
        self.cursor = region.start;
        region
    }

    /// Fin posée (touche O, « Fin ici », temps tapé). Un début qui ne va plus
    /// avec cette fin recule en gardant la longueur de la sélection.
    pub fn set_end(&mut self, seconds: f64) -> Region {
        let min = self.min_window();
        let max = self.max_seconds.max(min);
        let length = bound(self.region.length(), min, max);
        let end = sanitize(seconds).max(min).min(self.duration);
        let mut start = self.region.start;
        if !(start <= end - min + 1e-9 && start >= end - max - 1e-9) {
            start = (end - length).max(0.0);
        }
        let region = self.normalise(start, end);
        self.cursor = region.end;
        region
    }

    /// « Début ici » (I) : le début se cale sur le curseur.
    pub fn fix_start(&mut self) -> Region {
        self.set_start(self.cursor)
    }

    /// « Fin ici » (O) : la fin se cale sur le curseur.
    pub fn fix_end(&mut self) -> Region {
        self.set_end(self.cursor)
    }

    // --- Lecture -----------------------------------------------------------

    /// « ▶ Lire » : du curseur s'il est dans la sélection, sinon de son début,
    /// jusqu'à la fin de la sélection.
    pub fn play(&self) -> PlaySpan {
        let from = if self.cursor >= self.region.start
            && self.cursor < self.region.end - MIN_PLAY_SECONDS
        {
            self.cursor
        } else {
            self.region.start
        };
        self.play_span(from, self.region.end)
    }

    /// « Tester » : rejoue exactement la fenêtre choisie.
    pub fn play_selection(&self) -> PlaySpan {
        self.play_span(self.region.start, self.region.end)
    }

    /// Même clamp que `play` de Tauri (`max(0.05 s, …)`), avec une garde en fin
    /// de fichier : un curseur collé à la fin rejoue les 50 derniers ms au lieu
    /// de ne rien jouer.
    pub fn play_span(&self, from: f64, to: f64) -> PlaySpan {
        let duration = self.duration;
        let mut start = sanitize(from).min(duration);
        let mut end = sanitize(to)
            .min(duration)
            .max((start + MIN_PLAY_SECONDS).min(duration));
        if end <= start {
            start = (end - MIN_PLAY_SECONDS).max(0.0);
            end = (start + MIN_PLAY_SECONDS).min(duration);
        }
        PlaySpan { start, end }
    }

    #[cfg(any(debug_assertions, test))]
    pub fn readout(&self) -> String {
        readout(self.region, Some(self.cursor), self.max_seconds)
    }

    pub fn over_limit(&self) -> bool {
        selection_over_limit(self.region, self.max_seconds)
    }
}

/// Lecture `m:ss.d` de Tauri, avec retenue correcte à 60 s (Tauri affiche
/// « 59:60.0 » à la fin d'une piste d'une heure ; ici « 60:00.0 »).
pub fn format_time(seconds: f64) -> String {
    let tenths = (sanitize(seconds) * 10.0).round() as u64;
    let minutes = tenths / 600;
    let rest = tenths % 600;
    format!("{minutes}:{:02}.{}", rest / 10, rest % 10)
}

/// « 0:00.0–0:20.0 · 20.0 s / 20 s max » et « · ● 0:03.2 » avec un curseur.
/// Pour les traces de contrôle et les tests, comme `Trimmer::readout`.
#[cfg(any(debug_assertions, test))]
pub fn readout(region: Region, cursor: Option<f64>, max_seconds: f64) -> String {
    let mut text = format!(
        "{}–{} · {:.1} s / {} s max",
        format_time(region.start),
        format_time(region.end),
        region.length(),
        max_seconds
    );
    if let Some(cursor) = cursor {
        text.push_str(&format!(" · ● {}", format_time(cursor)));
    }
    text
}

/// `overLimit` de Tauri : 10 ms de tolérance pour ne pas signaler une fenêtre
/// pleine à cause de l'arrondi du glisser.
pub fn selection_over_limit(region: Region, max_seconds: f64) -> bool {
    region.length() > max_seconds + 0.01
}

/// Gain borné 0–3 ; une valeur non finie retombe sur le défaut (1).
pub fn clamp_gain(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(GAIN_MIN, GAIN_MAX)
    } else {
        GAIN_DEFAULT
    }
}

/// Gain au pas de 0,05 du curseur Tauri, borné.
pub fn quantize_gain(value: f32) -> f32 {
    let clamped = clamp_gain(value);
    ((clamped / GAIN_STEP).round() * GAIN_STEP).clamp(GAIN_MIN, GAIN_MAX)
}

/// Pourcentage affiché à côté du curseur (`Math.round(gain * 100)`).
pub fn gain_percent(value: f32) -> u32 {
    (clamp_gain(value) * 100.0).round() as u32
}

/// Position du curseur de gain dans `[0, 1]`, pour la piste peinte.
#[cfg(test)]
pub fn gain_fraction(value: f32) -> f32 {
    (clamp_gain(value) - GAIN_MIN) / (GAIN_MAX - GAIN_MIN)
}

#[cfg(test)]
mod tests {
    use super::{
        CANVAS_WIDTH, DecodeBounds, DragEnd, DragMode, GAIN_DEFAULT, Lane, Peak, PeakEnvelope,
        PlaySpan, Region, Trimmer, View, clamp_gain, decode_bounds, format_time, gain_fraction,
        gain_percent, peaks, peaks_range, quantize_gain, readout,
        selection_over_limit,
    };

    fn close(left: f64, right: f64) -> bool {
        (left - right).abs() < 1e-6
    }

    /// PCM déterministe : couvre les deux signes et l'échelle complète.
    fn fixture(frames: usize) -> Vec<i16> {
        let mut state = 0x1234_5678u32;
        (0..frames)
            .map(|_| {
                state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                ((state >> 16) as i32 - 32_768) as i16
            })
            .collect()
    }

    #[test]
    fn peaks_read_every_channel_not_only_the_first() {
        // Canal gauche muet, canal droit seul porteur du signal : la référence
        // ne lirait que le gauche et peindrait une piste vide.
        let samples = [0, 16_000, 0, -16_000, 0, 8_000, 0, 0];
        let peaks = peaks(&samples, 2, 2);
        assert_eq!(peaks.len(), 2);
        assert!(close(f64::from(peaks[0].min), -16_000.0 / 32_768.0));
        assert!(close(f64::from(peaks[0].max), 16_000.0 / 32_768.0));
        assert_eq!(peaks[1].min, 0.0);
        assert!(close(f64::from(peaks[1].max), 8_000.0 / 32_768.0));
    }

    #[test]
    fn peaks_normalise_the_full_scale() {
        let peak = peaks(&[i16::MIN, i16::MAX], 1, 1)[0];
        assert_eq!(peak.min, -1.0);
        assert!(close(f64::from(peak.max), f64::from(i16::MAX) / 32_768.0));
    }

    #[test]
    fn peaks_use_the_reference_bucket_rule_and_drop_the_tail() {
        // 1200 trames, 500 colonnes : per = 2, les 200 dernières trames sont
        // ignorées comme dans computePeaks.
        let samples: Vec<i16> = (0..1200).map(|frame| frame as i16).collect();
        let peaks = peaks(&samples, 1, 500);
        assert_eq!(peaks.len(), 500);
        assert_eq!(peaks[499].max, 999.0 / 32_768.0);
        assert_eq!(peaks[499].min, 998.0 / 32_768.0);
    }

    #[test]
    fn peaks_of_an_empty_track_are_silent_buckets() {
        let silent = peaks(&[], 2, 600);
        assert_eq!(silent.len(), 600);
        assert!(silent.iter().all(|peak| *peak == Peak::SILENT));
        assert!(peaks(&[], 2, 0).is_empty());
    }

    #[test]
    fn peaks_ignore_an_incomplete_last_frame() {
        let samples = [1_000, -1_000, 2_000, -2_000, 9_999];
        let peaks = peaks(&samples, 2, 2);
        assert_eq!(peaks.len(), 2);
        assert!(close(f64::from(peaks[1].min), -2_000.0 / 32_768.0));
        assert!(close(f64::from(peaks[1].max), 2_000.0 / 32_768.0));
    }

    #[test]
    fn peaks_range_only_scans_the_window() {
        // 1 s à 1 kHz : silence avant 0,5 s, plein échelle ensuite.
        let samples: Vec<i16> = (0..1000)
            .map(|frame| if frame < 500 { 0 } else { 32_767 })
            .collect();
        let peaks = peaks_range(&samples, 1, 1000, 0.2, 0.7, 5);
        assert_eq!(peaks.len(), 5);
        assert_eq!(peaks[0], Peak::SILENT);
        assert_eq!(peaks[2], Peak::SILENT);
        assert!(close(f64::from(peaks[3].max), 32_767.0 / 32_768.0));
        assert!(close(f64::from(peaks[4].max), 32_767.0 / 32_768.0));
    }

    #[test]
    fn peaks_range_beyond_the_track_is_silent() {
        let samples = fixture(1000);
        let peaks = peaks_range(&samples, 1, 1000, 2.0, 3.0, 4);
        assert!(peaks.iter().all(|peak| *peak == Peak::SILENT));
    }

    #[test]
    fn peak_envelope_keeps_the_requested_rate() {
        let envelope = PeakEnvelope::new(8_000);
        assert_eq!(envelope.sample_rate(), 8_000);
        assert_eq!(PeakEnvelope::new(0).sample_rate(), 1);
    }

    #[test]
    fn peak_envelope_matches_direct_peaks() {
        let samples = fixture(6000);
        let mut envelope = PeakEnvelope::new(1000);
        // Tranches de 7 trames : la cellule de 10 ms est coupée en plein milieu.
        let mut index = 0;
        while index < samples.len() {
            let end = (index + 7).min(samples.len());
            envelope.push(&samples[index..end], 1);
            index = end;
        }
        assert!(close(envelope.duration(), 6.0));
        assert_eq!(envelope.peaks(600), peaks(&samples, 1, 600));
    }

    #[test]
    fn peak_envelope_range_matches_direct_range() {
        let samples = fixture(6000);
        let mut envelope = PeakEnvelope::new(1000);
        envelope.push(&samples, 1);
        assert_eq!(
            envelope.peaks_range(1.0, 5.0, 40),
            peaks_range(&samples, 1, 1000, 1.0, 5.0, 40)
        );
    }

    #[test]
    fn peak_envelope_keeps_a_partial_last_cell_out_of_the_buckets() {
        let samples = fixture(6005);
        let mut envelope = PeakEnvelope::new(1000);
        let mut index = 0;
        while index < samples.len() {
            let end = (index + 13).min(samples.len());
            envelope.push(&samples[index..end], 1);
            index = end;
        }
        assert!(close(envelope.duration(), 6.005));
        assert_eq!(envelope.peaks(600), peaks(&samples, 1, 600));
    }

    #[test]
    fn peak_envelope_keeps_multichannel_peaks() {
        let mut envelope = PeakEnvelope::new(1000);
        envelope.push(&[0, 16_000, 0, -16_000], 2);
        let peaks = envelope.peaks(1);
        assert!(close(f64::from(peaks[0].min), -16_000.0 / 32_768.0));
        assert!(close(f64::from(peaks[0].max), 16_000.0 / 32_768.0));
    }

    #[test]
    fn region_starts_at_zero_and_stops_at_the_limit() {
        assert_eq!(
            Trimmer::sound(120.0).region(),
            Region {
                start: 0.0,
                end: 20.0
            }
        );
        assert_eq!(
            Trimmer::sound(5.0).region(),
            Region {
                start: 0.0,
                end: 5.0
            }
        );
        assert_eq!(
            Trimmer::sound(0.0).region(),
            Region {
                start: 0.0,
                end: 0.0
            }
        );
    }

    #[test]
    fn set_region_clamps_to_the_minimum_and_maximum() {
        let mut trimmer = Trimmer::sound(120.0);
        assert_eq!(
            trimmer.set_region(10.0, 10.1),
            Region {
                start: 10.0,
                end: 10.3
            }
        );
        assert_eq!(
            trimmer.set_region(30.0, 60.0),
            Region {
                start: 30.0,
                end: 50.0
            }
        );
        assert_eq!(
            trimmer.set_region(-5.0, 3.0),
            Region {
                start: 0.0,
                end: 3.0
            }
        );
        assert_eq!(
            trimmer.set_region(100.0, 100.0),
            Region {
                start: 100.0,
                end: 100.3
            }
        );
    }

    #[test]
    fn the_cursor_starts_on_the_selection_and_the_view_shows_everything() {
        let trimmer = Trimmer::sound(120.0);
        assert!(close(trimmer.cursor(), 0.0));
        assert_eq!(
            trimmer.view(),
            View {
                start: 0.0,
                end: 120.0
            }
        );
        assert!(!trimmer.zoomed());
    }

    #[test]
    fn drag_right_handle_stops_at_the_maximum_and_the_cursor_follows() {
        let mut trimmer = Trimmer::sound(120.0);
        let lane = Lane::overview(120.0); // 0,2 s/px
        trimmer.begin_drag(DragMode::Right, lane.x_of(20.0), lane);
        let region = trimmer.drag_to(lane.x_of(60.0), lane).expect("geste armé");
        assert!(close(region.start, 0.0));
        assert!(close(region.end, 20.0));
        assert!(trimmer.limit_hit());
        assert!(!trimmer.over_limit());
        let region = trimmer.drag_to(lane.x_of(12.0), lane).expect("geste armé");
        assert!(close(region.end, 12.0));
        assert!(!trimmer.limit_hit());
        assert!(close(trimmer.cursor(), 12.0));
        assert_eq!(trimmer.end_drag(), DragEnd::Moved);
    }

    #[test]
    fn drag_right_handle_stops_at_the_minimum() {
        let mut trimmer = Trimmer::sound(120.0);
        let lane = Lane::overview(120.0);
        trimmer.begin_drag(DragMode::Right, lane.x_of(20.0), lane);
        let region = trimmer.drag_to(-1000.0, lane).expect("geste armé");
        assert!(close(region.start, 0.0));
        assert!(close(region.end, 0.3));
    }

    #[test]
    fn drag_left_handle_stops_at_zero_and_at_the_minimum() {
        let mut trimmer = Trimmer::sound(120.0);
        trimmer.set_region(10.0, 20.0);
        let lane = Lane::overview(120.0);
        trimmer.begin_drag(DragMode::Left, lane.x_of(10.0), lane);
        let region = trimmer.drag_to(-50.0, lane).expect("geste armé");
        assert!(close(region.start, 0.0));
        assert!(close(region.end, 20.0));
        assert!(close(trimmer.cursor(), 0.0));
        let region = trimmer.drag_to(lane.x_of(90.0), lane).expect("geste armé");
        assert!(close(region.start, 19.7));
        assert!(close(region.end, 20.0));
    }

    #[test]
    fn drag_body_keeps_its_length_and_stays_inside() {
        let mut trimmer = Trimmer::sound(120.0);
        let lane = Lane::overview(120.0);
        trimmer.begin_drag(DragMode::Body, lane.x_of(10.0), lane);
        let region = trimmer.drag_to(lane.x_of(115.0), lane).expect("geste armé");
        assert!(close(region.start, 100.0));
        assert!(close(region.end, 120.0));
        let region = trimmer.drag_to(0.0, lane).expect("geste armé");
        assert!(close(region.start, 0.0));
        assert!(close(region.end, 20.0));
    }

    #[test]
    fn a_press_without_movement_places_the_cursor() {
        let mut trimmer = Trimmer::sound(120.0);
        let lane = Lane::overview(120.0);
        trimmer.begin_drag(trimmer.hit(lane.x_of(60.0), lane), lane.x_of(60.0), lane);
        assert_eq!(trimmer.drag_to(lane.x_of(60.0) + 3.0, lane), None);
        assert_eq!(trimmer.end_drag(), DragEnd::Click(60.0));
        assert!(close(trimmer.cursor(), 60.0));
        assert_eq!(
            trimmer.region(),
            Region {
                start: 0.0,
                end: 20.0
            }
        );
        assert_eq!(trimmer.end_drag(), DragEnd::None);
    }

    #[test]
    fn hit_picks_the_nearest_handle_then_the_body_then_a_new_selection() {
        let mut trimmer = Trimmer::sound(120.0);
        trimmer.set_region(10.0, 30.0);
        let lane = Lane::overview(120.0);
        assert_eq!(trimmer.hit(lane.x_of(10.0) + 3.0, lane), DragMode::Left);
        assert_eq!(trimmer.hit(lane.x_of(30.0) - 3.0, lane), DragMode::Right);
        assert_eq!(trimmer.hit(lane.x_of(20.0), lane), DragMode::Body);
        assert_eq!(trimmer.hit(lane.x_of(60.0), lane), DragMode::New);
        // Sélection plus étroite que les poignées : le côté de l'appui gagne.
        trimmer.set_region(50.0, 50.3);
        assert_eq!(trimmer.hit(lane.x_of(50.0) - 4.0, lane), DragMode::Left);
        assert_eq!(trimmer.hit(lane.x_of(50.3) + 4.0, lane), DragMode::Right);
    }

    #[test]
    fn dragging_outside_draws_a_new_selection_both_ways_within_the_limit() {
        let mut trimmer = Trimmer::sound(120.0);
        let lane = Lane::overview(120.0);
        trimmer.begin_drag(DragMode::New, lane.x_of(50.0), lane);
        let region = trimmer.drag_to(lane.x_of(60.0), lane).expect("geste armé");
        assert!(close(region.start, 50.0) && close(region.end, 60.0), "{region:?}");
        let region = trimmer.drag_to(lane.x_of(100.0), lane).expect("geste armé");
        assert!(close(region.start, 50.0) && close(region.end, 70.0), "{region:?}");
        assert!(trimmer.limit_hit());
        let region = trimmer.drag_to(lane.x_of(40.0), lane).expect("geste armé");
        assert!(close(region.start, 40.0) && close(region.end, 50.0), "{region:?}");
        let region = trimmer.drag_to(0.0, lane).expect("geste armé");
        assert!(close(region.start, 30.0) && close(region.end, 50.0), "{region:?}");
        assert!(close(trimmer.cursor(), 30.0));
    }

    #[test]
    fn fixed_length_turns_a_new_selection_into_a_move() {
        let mut trimmer = Trimmer::sound(120.0);
        let lane = Lane::overview(120.0);
        assert!(trimmer.toggle_lock());
        assert_eq!(trimmer.hit(lane.x_of(60.0), lane), DragMode::Body);
        trimmer.begin_drag(DragMode::New, lane.x_of(60.0), lane);
        let region = trimmer.drag_to(lane.x_of(70.0), lane).expect("geste armé");
        assert!(close(region.start, 10.0) && close(region.end, 30.0), "{region:?}");
    }

    #[test]
    fn holding_a_handle_opens_a_loupe_around_it_until_release() {
        let mut trimmer = Trimmer::sound(120.0);
        trimmer.set_region(10.0, 30.0);
        let lane = Lane::overview(120.0);
        let x = lane.x_of(10.0);
        trimmer.begin_drag(DragMode::Left, x, lane);
        assert!(trimmer.open_loupe(x, CANVAS_WIDTH));
        assert!(trimmer.loupe_open());
        assert!(!trimmer.open_loupe(x, CANVAS_WIDTH));
        let view = trimmer.view();
        assert!(close(view.span(), 3.0));
        // Le bord reste sous le pointeur.
        let loupe = view.lane(CANVAS_WIDTH);
        assert!((loupe.x_of(10.0) - x).abs() < 0.01);
        let region = trimmer.drag_to(loupe.x_of(10.5), loupe).expect("geste armé");
        assert!((region.start - 10.5).abs() < 0.01, "{region:?}");
        assert_eq!(trimmer.end_drag(), DragEnd::Moved);
        assert!(!trimmer.zoomed());

        // Maintien sans bouger : la vue revient, rien n'a changé.
        trimmer.begin_drag(DragMode::Right, lane.x_of(30.0), lane);
        assert!(trimmer.open_loupe(lane.x_of(30.0), CANVAS_WIDTH));
        assert_eq!(trimmer.end_drag(), DragEnd::Loupe);
        assert!(!trimmer.zoomed());
        // Pas de loupe sur le corps.
        trimmer.begin_drag(DragMode::Body, lane.x_of(20.0), lane);
        assert!(!trimmer.open_loupe(lane.x_of(20.0), CANVAS_WIDTH));
    }

    #[test]
    fn the_view_zooms_around_a_point_within_bounds() {
        let mut trimmer = Trimmer::sound(120.0);
        let view = trimmer.zoom_at(60.0, 0.5);
        assert!(close(view.start, 30.0) && close(view.end, 90.0), "{view:?}");
        assert!(trimmer.zoomed());
        let view = trimmer.zoom_at(60.0, 0.0001);
        assert!(close(view.span(), 1.0) && close(view.start, 59.5), "{view:?}");
        let view = trimmer.pan(-500.0);
        assert!(close(view.start, 0.0) && close(view.end, 1.0), "{view:?}");
        let view = trimmer.zoom_at(0.0, 1000.0);
        assert!(close(view.start, 0.0) && close(view.end, 120.0), "{view:?}");
        trimmer.set_view(10.0, 20.0);
        trimmer.show(25.0);
        assert!(close(trimmer.view().end, 26.0), "{:?}", trimmer.view());
        trimmer.show(2.0);
        assert!(close(trimmer.view().start, 1.0), "{:?}", trimmer.view());
        assert!(!{
            trimmer.zoom_all();
            trimmer.zoomed()
        });
        // Source plus courte que le zoom minimal : la vue reste entière.
        let mut short = Trimmer::sound(0.5);
        assert!(close(short.zoom_at(0.2, 0.1).span(), 0.5));
    }

    #[test]
    fn the_minimap_zooms_on_the_selection_then_keeps_its_scale() {
        let mut trimmer = Trimmer::sound(120.0);
        let view = trimmer.begin_navigate(60.0);
        assert!(close(view.start, 47.0) && close(view.end, 73.0), "{view:?}");
        let view = trimmer.navigate_to(110.0).expect("navigation en cours");
        assert!(close(view.start, 94.0) && close(view.end, 120.0), "{view:?}");
        trimmer.end_navigate();
        assert_eq!(trimmer.navigate_to(10.0), None);
        // Depuis la vue entière, la mini-carte reprend l'échelle du dernier zoom.
        trimmer.zoom_at(110.0, 0.5);
        trimmer.zoom_all();
        let view = trimmer.navigate(30.0);
        assert!(close(view.span(), 13.0) && close(view.start, 23.5), "{view:?}");
    }

    #[test]
    fn show_all_toggles_back_to_the_last_zoom() {
        let mut trimmer = Trimmer::new(250.0, 0.5, 10.0);
        trimmer.set_region(125.0, 135.0);
        // Sans zoom mémorisé : la sélection de 10 s et 1,5 s de chaque côté.
        let view = trimmer.toggle_all();
        assert!(close(view.start, 123.5) && close(view.end, 136.5), "{view:?}");
        // Le + règle l'échelle ; « Tout voir » puis décoché la rend telle quelle.
        trimmer.set_cursor(126.0);
        let zoomed = trimmer.zoom_at(126.0, 0.6);
        assert!(close(zoomed.start, 124.5) && close(zoomed.span(), 7.8), "{zoomed:?}");
        trimmer.toggle_all();
        assert!(!trimmer.zoomed());
        assert_eq!(trimmer.toggle_all(), zoomed);
        // La loupe ne remplace pas le zoom mémorisé.
        let lane = zoomed.lane(CANVAS_WIDTH);
        let x = lane.x_of(125.0);
        trimmer.begin_drag(DragMode::Left, x, lane);
        assert!(trimmer.open_loupe(x, CANVAS_WIDTH));
        assert_eq!(trimmer.end_drag(), DragEnd::Loupe);
        assert_eq!(trimmer.view(), zoomed);
        trimmer.zoom_all();
        assert_eq!(trimmer.toggle_all(), zoomed);
        // Le + depuis la vue entière va droit au zoom mémorisé, puis zoome
        // d'un cran autour du curseur.
        trimmer.zoom_all();
        assert_eq!(trimmer.zoom_in(), zoomed);
        assert!(close(trimmer.zoom_in().span(), 7.8 * super::ZOOM_STEP));
        // Curseur parti hors du zoom mémorisé : même échelle, autour du curseur
        // quand la sélection est plus longue que la vue.
        let narrower = trimmer.view().span();
        trimmer.zoom_all();
        trimmer.set_region(10.0, 20.0);
        trimmer.set_cursor(10.0);
        let view = trimmer.toggle_all();
        assert!(close(view.span(), narrower) && close(view.start, 10.0 - narrower / 2.0), "{view:?}");
    }

    #[test]
    fn arrows_move_the_cursor_and_keep_it_in_view() {
        let mut trimmer = Trimmer::sound(120.0);
        trimmer.set_view(0.0, 10.0);
        trimmer.nudge_cursor(12.0);
        assert!(close(trimmer.cursor(), 12.0));
        assert!(trimmer.view().contains_time(12.0));
        trimmer.nudge_cursor(-500.0);
        assert!(close(trimmer.cursor(), 0.0));
    }

    #[test]
    fn edges_snap_to_silences_within_reach_only() {
        let mut trimmer = Trimmer::sound(60.0);
        trimmer.set_silences(vec![(0.0, 1.0), (10.0, 11.0), (59.0, 60.0)]);
        let lane = Lane::overview(60.0); // 0,1 s/px : aimant de 1,2 s
        trimmer.begin_drag(DragMode::Left, lane.x_of(0.0), lane);
        let region = trimmer.drag_to(lane.x_of(10.5), lane).expect("geste armé");
        assert!(close(region.start, 10.96), "{region:?}");
        let region = trimmer.drag_to(lane.x_of(5.0), lane).expect("geste armé");
        assert!(close(region.start, 5.0), "{region:?}");
        trimmer.end_drag();
        trimmer.begin_drag(DragMode::Right, lane.x_of(20.0), lane);
        let region = trimmer.drag_to(lane.x_of(10.5), lane).expect("geste armé");
        assert!(close(region.end, 10.06), "{region:?}");
        trimmer.end_drag();
        assert!(!trimmer.toggle_snap());
        trimmer.begin_drag(DragMode::Right, lane.x_of(10.06), lane);
        let region = trimmer.drag_to(lane.x_of(10.5), lane).expect("geste armé");
        assert!(close(region.end, 10.5), "{region:?}");
    }

    #[test]
    fn envelope_silences_need_a_quiet_run_long_enough() {
        let mut envelope = PeakEnvelope::new(1_000);
        let mut samples = Vec::new();
        for (seconds, level) in [(0.5, 16_000i16), (0.3, 0), (0.5, 16_000), (0.1, 0), (0.5, 16_000)] {
            samples.extend(std::iter::repeat_n(level, (seconds * 1_000.0) as usize));
        }
        envelope.push(&samples, 1);
        let silences = envelope.silences();
        assert_eq!(silences.len(), 1, "{silences:?}");
        assert!(close(silences[0].0, 0.5) && close(silences[0].1, 0.8), "{silences:?}");
        assert!(PeakEnvelope::new(1_000).silences().is_empty());
    }

    #[test]
    fn fix_start_snaps_to_the_cursor_and_keeps_the_maximum() {
        let mut trimmer = Trimmer::sound(120.0);
        trimmer.set_cursor(10.0);
        assert_eq!(
            trimmer.fix_start(),
            Region {
                start: 10.0,
                end: 20.0
            }
        );
        trimmer.set_cursor(100.0);
        assert_eq!(
            trimmer.fix_start(),
            Region {
                start: 100.0,
                end: 110.0
            }
        );
        trimmer.set_cursor(119.9);
        assert_eq!(
            trimmer.fix_start(),
            Region {
                start: 119.7,
                end: 120.0
            }
        );
    }

    #[test]
    fn fix_end_snaps_to_the_cursor_and_keeps_the_minimum() {
        let mut trimmer = Trimmer::sound(120.0);
        trimmer.set_cursor(5.0);
        assert_eq!(
            trimmer.fix_end(),
            Region {
                start: 0.0,
                end: 5.0
            }
        );
        trimmer.set_region(10.0, 30.0);
        trimmer.set_cursor(10.1);
        // La fin passe devant le début : le début recule en gardant la
        // longueur, bornée par zéro.
        assert_eq!(
            trimmer.fix_end(),
            Region {
                start: 0.0,
                end: 10.1
            }
        );
        assert!(close(trimmer.cursor(), 10.1));
    }

    #[test]
    fn typed_bounds_carry_the_selection_along_when_they_cross_it() {
        let mut trimmer = Trimmer::sound(120.0);
        let region = trimmer.set_start(30.0);
        assert!(close(region.start, 30.0) && close(region.end, 50.0), "{region:?}");
        let region = trimmer.set_end(40.0);
        assert!(close(region.start, 30.0) && close(region.end, 40.0), "{region:?}");
        let region = trimmer.set_end(5.0);
        assert!(close(region.start, 0.0) && close(region.end, 5.0), "{region:?}");
        let region = trimmer.set_start(f64::NAN);
        assert!(close(region.start, 0.0), "{region:?}");
    }

    #[test]
    fn play_starts_at_the_cursor_inside_the_selection_otherwise_at_its_start() {
        let mut trimmer = Trimmer::sound(120.0);
        trimmer.set_region(10.0, 30.0);
        trimmer.set_cursor(15.0);
        let span = trimmer.play();
        assert!(close(span.start, 15.0) && close(span.end, 30.0));
        trimmer.set_cursor(5.0);
        assert!(close(trimmer.play().start, 10.0));
        trimmer.set_cursor(29.99);
        assert!(close(trimmer.play().start, 10.0));
    }

    #[test]
    fn play_selection_is_the_region() {
        let mut trimmer = Trimmer::sound(120.0);
        trimmer.set_region(10.0, 30.0);
        let span = trimmer.play_selection();
        assert!(close(span.start, 10.0));
        assert!(close(span.end, 30.0));
        assert!(close(span.duration(), 20.0));
    }

    #[test]
    fn play_span_never_returns_less_than_fifty_milliseconds() {
        let trimmer = Trimmer::sound(120.0);
        let span = trimmer.play_span(5.0, 5.0);
        assert!(close(span.start, 5.0));
        assert!(close(span.end, 5.05));

        let span = trimmer.play_span(120.0, 120.0);
        assert!(close(span.start, 119.95));
        assert!(close(span.end, 120.0));
    }

    #[test]
    fn play_cursor_follows_elapsed_time_and_stops_at_the_end() {
        let span = PlaySpan {
            start: 10.0,
            end: 20.0,
        };
        assert!(close(span.cursor_after(0.0), 10.0));
        assert!(close(span.cursor_after(2.5), 12.5));
        assert!(close(span.cursor_after(15.0), 20.0));
        assert!(close(span.cursor_after(-3.0), 10.0));
        assert!(!span.exhausted(9.99));
        assert!(span.exhausted(10.0));
    }

    #[test]
    fn decode_bounds_convert_to_whole_milliseconds() {
        assert_eq!(
            decode_bounds(PlaySpan {
                start: 1.234,
                end: 2.5
            }),
            DecodeBounds {
                offset_ms: 1234,
                duration_ms: 1266
            }
        );
        assert_eq!(
            decode_bounds(PlaySpan {
                start: 0.0,
                end: 0.0
            }),
            DecodeBounds {
                offset_ms: 0,
                duration_ms: 1
            }
        );
    }

    #[test]
    fn readout_matches_the_reference_text() {
        let region = Region {
            start: 0.0,
            end: 20.0,
        };
        assert_eq!(
            readout(region, None, 20.0),
            "0:00.0–0:20.0 · 20.0 s / 20 s max"
        );
        assert_eq!(
            readout(region, Some(3.2), 20.0),
            "0:00.0–0:20.0 · 20.0 s / 20 s max · ● 0:03.2"
        );
        assert_eq!(
            Trimmer::sound(120.0).readout(),
            "0:00.0–0:20.0 · 20.0 s / 20 s max · ● 0:00.0"
        );
    }

    #[test]
    fn readout_flags_an_over_limit_selection() {
        let region = Region {
            start: 0.0,
            end: 20.0,
        };
        assert!(selection_over_limit(region, 10.0));
        assert!(!selection_over_limit(region, 20.0));
        assert!(!selection_over_limit(
            Region {
                start: 0.0,
                end: 10.0
            },
            10.0
        ));
        assert!(readout(region, None, 10.0).ends_with("/ 10 s max"));
    }

    #[test]
    fn format_time_uses_tenths_and_carries_at_sixty_seconds() {
        assert_eq!(format_time(0.0), "0:00.0");
        assert_eq!(format_time(5.04), "0:05.0");
        assert_eq!(format_time(5.06), "0:05.1");
        assert_eq!(format_time(20.0), "0:20.0");
        assert_eq!(format_time(65.4), "1:05.4");
        assert_eq!(format_time(59.96), "1:00.0");
        assert_eq!(format_time(3599.96), "60:00.0");
    }

    #[test]
    fn gain_is_clamped_quantised_and_read_as_a_percentage() {
        assert_eq!(clamp_gain(-1.0), 0.0);
        assert_eq!(clamp_gain(4.0), 3.0);
        assert_eq!(clamp_gain(f32::NAN), GAIN_DEFAULT);
        assert!(close(f64::from(quantize_gain(0.07)), 0.05));
        assert!(close(f64::from(quantize_gain(1.03)), 1.05));
        assert!(close(f64::from(quantize_gain(9.0)), 3.0));
        assert_eq!(gain_percent(1.0), 100);
        assert_eq!(gain_percent(0.05), 5);
        assert_eq!(gain_percent(2.5), 250);
        assert!(close(f64::from(gain_fraction(1.5)), 0.5));
    }

    #[test]
    fn lane_maps_pixels_and_seconds_both_ways() {
        let lane = Lane::new(10.0, 30.0, 600.0);
        assert!(close(lane.seconds_per_pixel(), 20.0 / 600.0));
        assert!(close(lane.time_at(300.0), 20.0));
        assert!(close(lane.time_at(-50.0), 10.0));
        assert!(close(lane.time_at(900.0), 30.0));
        assert!(close(f64::from(lane.x_at(20.0)), 300.0));
        assert!(close(f64::from(lane.percent(20.0)), 50.0));
        assert!(close(f64::from(lane.percent(5.0)), 0.0));
        assert!(close(f64::from(lane.percent(35.0)), 100.0));
        assert!(lane.contains(10.0) && lane.contains(30.0) && !lane.contains(30.1));
        assert!(close(
            f64::from(Lane::overview(10.0).width),
            f64::from(CANVAS_WIDTH)
        ));
    }
}
