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
//! **Lecture de la sélection (Tester).** `Trimmer::play_selection()` →
//! `decode_bounds(span)` → `decode_audio(path, offset_ms, duration_ms, 2,
//! 48_000, &stopped, …)` → mixage mono `(l + r) / 2` → `media::play_short_audio(
//! samples, gain, alive)`. `alive` et `stopped` sont armés à Pause et à la
//! fermeture ; la boucle de sortie teste `alive` toutes les 10 ms, donc l'arrêt
//! est immédiat. Ne pas passer par `media::play_clip` : il décode 20 s fixes et
//! supprime son fichier d'entrée, sans plage ni curseur. Le curseur de lecture
//! avance avec une horloge UI de 50 ms (`PlaySpan::cursor_after`), figé à
//! `span.end` quand `span.exhausted(elapsed)` ; à Pause, écrire le curseur à
//! `span.cursor_after(elapsed)` avant d'armer `alive`, c'est lui que « Fixer le
//! début/la fin » utilisera. Un clic dans le zoom arrête la préécoute puis
//! appelle `Trimmer::set_cursor`.
//!
//! **Peinture.** `Lane::overview(duration)` ou `Lane::new(zoom.start,
//! zoom.end, 600.)` ; `selection_bar` donne les pourcentages (avec le sliver de
//! 0,4 % de Tauri) ; le curseur n'est peint que si la piste contient le temps
//! (`Lane::contains`).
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
/// Hauteur d'une piste Tauri (`HEIGHT`), en pixels logiques.
pub const LANE_HEIGHT: f32 = 80.0;
/// Marge de temps affichée de part et d'autre de la sélection dans le zoom.
pub const ZOOM_PAD_SECONDS: f64 = 10.0;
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

/// Fenêtre du zoom : sélection ±10 s, arrondie aux secondes entières.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ZoomWindow {
    pub start: f64,
    pub end: f64,
}

impl ZoomWindow {
    pub fn lane(self, width: f32) -> Lane {
        Lane::new(self.start, self.end, width)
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

    pub fn percent(&self, seconds: f64) -> f32 {
        (((seconds - self.start) / self.span()) * 100.0).clamp(0.0, 100.0) as f32
    }

    pub fn contains(&self, seconds: f64) -> bool {
        seconds >= self.start && seconds <= self.end
    }
}

/// Rectangle de la sélection en pourcentages `(gauche, largeur)`. La largeur
/// garde le sliver de 0,4 % de Tauri pour rester visible sur la vue d'ensemble.
pub fn selection_bar(lane: Lane, region: Region) -> (f32, f32) {
    let left = lane.percent(region.start);
    let right = lane.percent(region.end);
    (left, (right - left).max(0.4))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DragMode {
    Body,
    Left,
    Right,
}

/// Geste en cours : origine en pixels et bornes au pointer-down, comme
/// `dragRef` de `AudioTrimmer.tsx`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drag {
    pub mode: DragMode,
    pub origin_x: f32,
    pub start0: f64,
    pub end0: f64,
    pub length0: f64,
    pub seconds_per_pixel: f64,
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

/// État du découpeur : région, curseur, geste en cours. Il ne suit pas la
/// lecture audio (l'entité GPUI garde le `PlaySpan` et le drapeau d'arrêt).
#[derive(Clone, Debug)]
pub struct Trimmer {
    duration: f64,
    min_seconds: f64,
    max_seconds: f64,
    region: Region,
    cursor: Option<f64>,
    drag: Option<Drag>,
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
            cursor: None,
            drag: None,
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

    #[cfg(any(debug_assertions, test))]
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

    pub fn region(&self) -> Region {
        self.region
    }

    pub fn cursor(&self) -> Option<f64> {
        self.cursor
    }

    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    #[cfg(test)]
    pub fn set_region(&mut self, start: f64, end: f64) -> Region {
        self.region = Region::normalised(
            start,
            end,
            self.duration,
            self.min_seconds,
            self.max_seconds,
        );
        self.region
    }

    /// Place le curseur (clic dans le zoom) ; il persiste à l'arrêt de la
    /// lecture pour que « Fixer le début/la fin » puisse s'y caler.
    pub fn set_cursor(&mut self, seconds: f64) {
        self.cursor = Some(sanitize(seconds).min(self.duration));
    }

    #[cfg(test)]
    pub fn clear_cursor(&mut self) {
        self.cursor = None;
    }

    /// Fenêtre de zoom, présente seulement sur un fichier plus long que la
    /// sélection + 20 s (règle `showZoom` de Tauri).
    /// Le zoom (sélection ± 10 s) n'existe que si cette fenêtre, avant son
    /// rognage aux bords du fichier, est plus courte que le fichier. Sa
    /// présence dépend donc de la longueur de la sélection, jamais de sa
    /// position : faire glisser la sélection ne fait plus apparaître puis
    /// disparaître la piste (ni sauter la fenêtre, dont la hauteur changeait).
    pub fn zoom(&self) -> Option<ZoomWindow> {
        if self.duration <= 0.0
            || self.region.length() + 2.0 * ZOOM_PAD_SECONDS >= self.duration - 0.5
        {
            return None;
        }
        let start = (self.region.start - ZOOM_PAD_SECONDS).floor().max(0.0);
        let end = (self.region.end + ZOOM_PAD_SECONDS)
            .ceil()
            .min(self.duration);
        Some(ZoomWindow { start, end })
    }

    pub fn begin_drag(&mut self, mode: DragMode, x: f32, lane: Lane) {
        self.drag = Some(Drag {
            mode,
            origin_x: x,
            start0: self.region.start,
            end0: self.region.end,
            length0: self.region.length(),
            seconds_per_pixel: lane.seconds_per_pixel(),
        });
    }

    /// Clic dans la vue d'ensemble : recentre la sélection sur le temps cliqué
    /// (même longueur) puis arme un glisser du corps, comme `beginSeek`.
    pub fn begin_seek(&mut self, click_sec: f64, x: f32, lane: Lane) -> Region {
        let length = self.region.length();
        let start = (sanitize(click_sec) - length / 2.0)
            .max(0.0)
            .min((self.duration - length).max(0.0));
        self.region = Region::normalised(
            start,
            start + length,
            self.duration,
            self.min_seconds,
            self.max_seconds,
        );
        self.begin_drag(DragMode::Body, x, lane);
        self.region
    }

    /// Applique le geste en cours à la position `x` ; `None` si aucun geste
    /// n'est armé.
    pub fn drag_to(&mut self, x: f32) -> Option<Region> {
        let drag = self.drag?;
        let delta = f64::from(x - drag.origin_x) * drag.seconds_per_pixel;
        let min = self.min_window();
        let max = self.max_seconds.max(min);
        let (mut start, mut end) = (drag.start0, drag.end0);
        match drag.mode {
            DragMode::Body => {
                let start_at = (drag.start0 + delta)
                    .max(0.0)
                    .min((self.duration - drag.length0).max(0.0));
                start = start_at;
                end = start_at + drag.length0;
            }
            DragMode::Left => {
                let ceiling = (drag.end0 - min).max(0.0);
                start = (drag.start0 + delta).max(0.0).min(ceiling);
                if end - start > max {
                    start = end - max;
                }
            }
            DragMode::Right => {
                let floor = (drag.start0 + min).min(self.duration);
                end = (drag.end0 + delta).max(floor).min(self.duration);
                if end - start > max {
                    end = start + max;
                }
            }
        }
        self.region = Region::normalised(
            start,
            end,
            self.duration,
            self.min_seconds,
            self.max_seconds,
        );
        Some(self.region)
    }

    pub fn end_drag(&mut self) {
        self.drag = None;
    }

    /// « ⇤ Fixer le début » : cale `start` sur le curseur, puis rallonge `end`
    /// jusqu'au maximum si la fenêtre serait plus courte que le minimum.
    pub fn fix_start(&mut self) -> Option<Region> {
        let cursor = self.cursor?;
        let min = self.min_window();
        let start = cursor.min((self.duration - min).max(0.0));
        let mut end = self.region.end;
        if end < start + min {
            end = (start + self.max_seconds).min(self.duration);
        }
        if end - start > self.max_seconds {
            end = start + self.max_seconds;
        }
        self.region = Region::normalised(
            start,
            end,
            self.duration,
            self.min_seconds,
            self.max_seconds,
        );
        Some(self.region)
    }

    /// « Fixer la fin ⇥ » : cale `end` sur le curseur, en reculant `start`
    /// jusqu'au maximum si la fenêtre serait plus courte que le minimum.
    pub fn fix_end(&mut self) -> Option<Region> {
        let cursor = self.cursor?;
        let min = self.min_window();
        let end = cursor.max(min).min(self.duration);
        let mut start = self.region.start;
        if start > end - min {
            start = (end - self.max_seconds).max(0.0);
        }
        if end - start > self.max_seconds {
            start = (end - self.max_seconds).max(0.0);
        }
        self.region = Region::normalised(
            start,
            end,
            self.duration,
            self.min_seconds,
            self.max_seconds,
        );
        Some(self.region)
    }

    /// « ▶ Lire (curseur) » : du curseur (ou du début de la sélection) à la fin
    /// du zoom quand il est affiché, sinon à la fin du fichier.
    pub fn play_from_cursor(&self) -> PlaySpan {
        let from = self.cursor.unwrap_or(self.region.start);
        let to = self.zoom().map_or(self.duration, |zoom| zoom.end);
        self.play_span(from, to)
    }

    /// « ▶ Sélection » : rejoue exactement la fenêtre choisie.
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
        readout(self.region, self.cursor, self.max_seconds)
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
        CANVAS_WIDTH, DecodeBounds, DragMode, GAIN_DEFAULT, Lane, Peak, PeakEnvelope, PlaySpan,
        Region, Trimmer, clamp_gain, decode_bounds, format_time, gain_fraction, gain_percent,
        peaks, peaks_range, quantize_gain, readout, selection_bar, selection_over_limit,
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
    fn drag_right_handle_stops_at_the_maximum() {
        let mut trimmer = Trimmer::sound(120.0);
        let lane = Lane::overview(120.0); // 0,2 s/px
        trimmer.begin_drag(DragMode::Right, 0.0, lane);
        let region = trimmer.drag_to(300.0).expect("geste armé");
        assert!(close(region.start, 0.0));
        assert!(close(region.end, 20.0));
        assert!(close(region.length(), 20.0));
        assert!(!trimmer.over_limit());
    }

    #[test]
    fn drag_right_handle_stops_at_the_minimum() {
        let mut trimmer = Trimmer::sound(120.0);
        let lane = Lane::overview(120.0);
        trimmer.begin_drag(DragMode::Right, 0.0, lane);
        let region = trimmer.drag_to(-1000.0).expect("geste armé");
        assert!(close(region.start, 0.0));
        assert!(close(region.end, 0.3));
    }

    #[test]
    fn drag_left_handle_stops_at_zero_and_at_the_minimum() {
        let mut trimmer = Trimmer::sound(120.0);
        let lane = Lane::overview(120.0);
        trimmer.begin_drag(DragMode::Left, 0.0, lane);
        let region = trimmer.drag_to(-50.0).expect("geste armé");
        assert!(close(region.start, 0.0));
        assert!(close(region.end, 20.0));

        trimmer.end_drag();
        trimmer.begin_drag(DragMode::Left, 0.0, lane);
        let region = trimmer.drag_to(200.0).expect("geste armé");
        assert!(close(region.start, 19.7));
        assert!(close(region.end, 20.0));
    }

    #[test]
    fn drag_body_keeps_its_length_and_stays_inside() {
        let mut trimmer = Trimmer::sound(120.0);
        let lane = Lane::overview(120.0);
        trimmer.begin_drag(DragMode::Body, 0.0, lane);
        let region = trimmer.drag_to(500.0).expect("geste armé");
        assert!(close(region.start, 100.0));
        assert!(close(region.end, 120.0));

        trimmer.end_drag();
        trimmer.begin_drag(DragMode::Body, 0.0, lane);
        let region = trimmer.drag_to(-500.0).expect("geste armé");
        assert!(close(region.start, 0.0));
        assert!(close(region.end, 20.0));
    }

    #[test]
    fn overview_click_recenters_the_selection_then_drags_its_body() {
        let mut trimmer = Trimmer::sound(120.0);
        let lane = Lane::overview(120.0);
        let region = trimmer.begin_seek(60.0, lane.x_at(60.0), lane);
        assert!(close(region.start, 50.0));
        assert!(close(region.end, 70.0));
        assert!(trimmer.is_dragging());
        let region = trimmer.drag_to(lane.x_at(60.0) + 10.0).expect("geste armé");
        assert!(close(region.start, 52.0));
        assert!(close(region.end, 72.0));
        trimmer.end_drag();
        assert!(!trimmer.is_dragging());
    }

    #[test]
    fn zoom_window_is_the_selection_plus_ten_seconds() {
        let mut trimmer = Trimmer::sound(120.0);
        trimmer.set_region(50.0, 70.0);
        let zoom = trimmer.zoom().expect("fichier long : zoom visible");
        assert!(close(zoom.start, 40.0));
        assert!(close(zoom.end, 80.0));

        trimmer.set_region(50.4, 70.4);
        let zoom = trimmer.zoom().expect("fichier long : zoom visible");
        assert!(close(zoom.start, 40.0));
        assert!(close(zoom.end, 81.0));
    }

    #[test]
    fn zoom_is_hidden_when_it_covers_the_file() {
        let mut trimmer = Trimmer::sound(25.0);
        trimmer.set_region(0.0, 20.0);
        assert!(trimmer.zoom().is_none());
        let mut trimmer = Trimmer::sound(45.0);
        trimmer.set_region(20.0, 40.0);
        let zoom = trimmer.zoom().expect("fenêtre plus courte que le fichier");
        assert!(close(zoom.start, 10.0));
        assert!(close(zoom.end, 45.0));
    }

    #[test]
    fn sliding_the_selection_never_toggles_the_zoom() {
        // Cas réel : 36,3 s, sélection de 20 s glissée de bout en bout. La
        // fenêtre (± 10 s) couvrait tout au milieu et se rognait aux bords :
        // le zoom clignotait pendant le glisser.
        let mut trimmer = Trimmer::sound(36.3);
        let mut start = 0.0;
        while start + 20.0 <= 36.3 {
            trimmer.set_region(start, start + 20.0);
            assert!(trimmer.zoom().is_none(), "zoom à {start}");
            start += 0.7;
        }
        let mut trimmer = Trimmer::sound(90.0);
        let mut start = 0.0;
        while start + 20.0 <= 90.0 {
            trimmer.set_region(start, start + 20.0);
            assert!(trimmer.zoom().is_some(), "zoom absent à {start}");
            start += 0.7;
        }
    }

    #[test]
    fn fix_start_snaps_to_the_cursor_and_keeps_the_maximum() {
        let mut trimmer = Trimmer::sound(120.0);
        trimmer.set_cursor(10.0);
        assert_eq!(
            trimmer.fix_start(),
            Some(Region {
                start: 10.0,
                end: 20.0
            })
        );

        trimmer.set_cursor(100.0);
        assert_eq!(
            trimmer.fix_start(),
            Some(Region {
                start: 100.0,
                end: 120.0
            })
        );

        trimmer.set_cursor(119.9);
        assert_eq!(
            trimmer.fix_start(),
            Some(Region {
                start: 119.7,
                end: 120.0
            })
        );
    }

    #[test]
    fn fix_end_snaps_to_the_cursor_and_keeps_the_minimum() {
        let mut trimmer = Trimmer::sound(120.0);
        trimmer.set_cursor(5.0);
        assert_eq!(
            trimmer.fix_end(),
            Some(Region {
                start: 0.0,
                end: 5.0
            })
        );

        trimmer.set_region(10.0, 30.0);
        trimmer.set_cursor(10.1);
        // La fin passe devant le début : Tauri recule le début jusqu'au
        // maximum, ici borné par zéro.
        assert_eq!(
            trimmer.fix_end(),
            Some(Region {
                start: 0.0,
                end: 10.1
            })
        );
    }

    #[test]
    fn fixing_a_bound_needs_a_cursor() {
        let mut trimmer = Trimmer::sound(120.0);
        assert_eq!(trimmer.fix_start(), None);
        assert_eq!(trimmer.fix_end(), None);
        assert_eq!(
            trimmer.region(),
            Region {
                start: 0.0,
                end: 20.0
            }
        );
        trimmer.set_cursor(12.0);
        trimmer.clear_cursor();
        assert_eq!(trimmer.fix_start(), None);
    }

    #[test]
    fn play_from_cursor_uses_the_zoom_end() {
        let mut trimmer = Trimmer::sound(120.0);
        trimmer.set_cursor(10.0);
        let span = trimmer.play_from_cursor();
        assert!(close(span.start, 10.0));
        assert!(close(span.end, 30.0));
        assert!(span.is_playable());
    }

    #[test]
    fn play_from_cursor_without_zoom_plays_to_the_end() {
        let mut trimmer = Trimmer::sound(15.0);
        trimmer.set_cursor(3.0);
        let span = trimmer.play_from_cursor();
        assert!(close(span.start, 3.0));
        assert!(close(span.end, 15.0));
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
            "0:00.0–0:20.0 · 20.0 s / 20 s max"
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

    #[test]
    fn selection_bar_keeps_a_visible_sliver() {
        let lane = Lane::new(0.0, 1000.0, 600.0);
        let (left, width) = selection_bar(
            lane,
            Region {
                start: 100.0,
                end: 100.05,
            },
        );
        assert!(close(f64::from(left), 10.0));
        assert_eq!(width, 0.4);

        let (left, width) = selection_bar(
            lane,
            Region {
                start: 100.0,
                end: 600.0,
            },
        );
        assert!(close(f64::from(left), 10.0));
        assert!(close(f64::from(width), 50.0));
    }
}
