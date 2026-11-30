//! Cœur pur du découpeur vidéo de la Memeboard (lot 4A).
//!
//! Référence Tauri 2.0.2 : `src/components/chat/MemeTrimmer.tsx` et sa piste
//! `PisteMeme.tsx`. Ce module ne dépend ni de GPUI, ni de `sion-video`, ni de
//! `crate` : il porte les règles exactes du composant React — sélection et
//! curseur en millisecondes, vue d'ensemble et zoom, gestes de pointeur,
//! clavier, bornes 500 ms / 10 s, aperçu et corrélation des réponses
//! asynchrones — et se teste seul avec `rustc --edition=2024 --test`.
//!
//! Raccordement à la modale (lot 4B, hors de ce fichier) :
//!
//! 1. `ui/mod.rs` déclare `mod meme_trim;` (aucune autre modification n'est
//!    faite par ce lot). L'état `MemeTrim` vit sur `SionApp` (précédent
//!    `edit_gain` : seul un vrai widget garde une entité), recréé par
//!    `MemeTrim::new(duree_ms)` quand l'analyse de la source aboutit, remis à
//!    zéro à la fermeture. `region()` est la source de vérité de la découpe ;
//!    le champ texte `Début`/`Fin` du formulaire disparaît pour le mème.
//! 2. Zone d'image : 240 px de haut (`MemeTrimmer.tsx:22`). Image au curseur :
//!    `media::preview_frame(path, trim.preview().frame_at_ms(), &cancel)` dans
//!    `tokio::task::spawn_blocking`, sur le modèle exact de
//!    `ui/inline_player.rs:441-477` (annulation `AtomicBool`, sémaphore 1,
//!    réponse renvoyée par un `Event` avec le couple requête/clé). Délai de
//!    debounce : `PREVIEW_DEBOUNCE_MS` (120 ms, `MemeTrimmer.tsx:141`) ; aucune
//!    extraction pendant une lecture (`image_wanted`). Pour la borne de fin, la
//!    fenêtre d'aperçu porte `end_ms` : `frame_at_ms()` vise la dernière image
//!    de la plage, comme `memeboard_image(..., finMs)` (`meme_pop.rs:223-235`).
//! 3. Essai « Tester chez moi » : préparer le clip (cache ci-dessous) puis
//!    ouvrir `media::Player::open_with_state(prepared_path, 0, 1.0, false,
//!    events)` et peindre `take_frame()` à chaque `Event::PlayerTick`, dans la
//!    zone de 240 px — jamais l'overlay `Player` plein écran. Piloter le
//!    curseur avec `follow_playback(player.position_ms(), true)` ; arrêter le
//!    lecteur sur `player.ended()`, sur toute méthode de geste, sur changement
//!    de région et à la fermeture de la modale. Le clip préparé reste en cache
//!    pour « Envoyer ».
//! 4. Cache indexé par clip : `ClipKey { source, start_ms, end_ms }`. Tauri
//!    compare `${source}:${region.debut}:${region.fin}` avant de réencoder
//!    (`MemeboardPanel.tsx:572-573`, `:613-619`) : `PreparedCache` porte cette
//!    règle. Une préparation ou un essai lancé pour une clé qui n'est plus
//!    celle de la sélection courante est rejeté par `LatestRequest<ClipKey>`
//!    (le `vivant`/`prepare.cle === cle` de la référence). Un déplacement de
//!    sélection invalide donc l'ancien clip sans pouvoir le réutiliser.
//! 5. Publication : `draft.clip_range = Some(TimeRange { start, end })` depuis
//!    `region().seconds()` ; la validation de publication reste
//!    `imports::clip_range(start, end, true)` et les mêmes bornes 0,5–10 s.
//!    **Piège d'intégration** : `ui/board_import.rs::apply_import_preview`
//!    reconstruit aujourd'hui `clip_range` à partir des champs texte
//!    `import_fields.start/end` ; pour le mème, la région du découpeur est la
//!    source de vérité et ces deux champs disparaissent. `duration` et le
//!    poids du préparé restent lus dans `import_preview` (`memeboard.prepared`
//!    attend `duree` et `poids`, `MemeboardPanel.tsx:692-699`).
//! 6. Le contrôleur (`occupe`) désactive pistes et bornes : l'appelant ne
//!    convoque pas les méthodes de geste quand `busy`, et `can_fix(busy)`
//!    reproduit `peutFixer = curseur !== null && !occupe`.
//!
//! Limites de ce lot : aucune surface GPUI n'est ajoutée ici — le rendu des
//! deux pistes (50 px, 21 graduations, poignées de 12 px, curseur ambre) et la
//! sonde `board-meme-trimmer` appartiennent au lot d'intégration, qui les
//! vérifiera sur une copie isolée de l'arbre. Ce fichier ne change ni `mod.rs`,
//! ni `board_import.rs`, ni `media.rs`, ni `video_loader.rs`, ni `imports.rs`.

/// Durée minimale d'un extrait (`DUREE_MIN_MS`, `MemeTrimmer.tsx:23`).
pub const MIN_CLIP_MS: u64 = 500;
/// Durée maximale d'un mème (`MEME_DUREE_MAX_MS`, `memeboardService.ts:32`).
pub const MAX_CLIP_MS: u64 = 10_000;
/// Marge autour de la sélection pour la fenêtre zoomée (`MARGE_ZOOM_MS`).
pub const ZOOM_MARGIN_MS: u64 = 2_000;
/// Largeur minimale de la fenêtre zoomée (`Math.max(250, largeur)`).
pub const ZOOM_MIN_MS: u64 = 250;
/// Debounce d'une extraction d'image (`MemeTrimmer.tsx:141`).
pub const PREVIEW_DEBOUNCE_MS: u64 = 120;

/// Fenêtre temporelle en millisecondes entières, bornes incluses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Region {
    pub start_ms: u64,
    pub end_ms: u64,
}

impl Region {
    pub const fn new(start_ms: u64, end_ms: u64) -> Self {
        Self { start_ms, end_ms }
    }

    pub fn len_ms(self) -> u64 {
        self.end_ms.saturating_sub(self.start_ms)
    }

    pub fn contains(self, instant_ms: u64) -> bool {
        instant_ms >= self.start_ms && instant_ms <= self.end_ms
    }

    pub fn value(self, bound: Bound) -> u64 {
        match bound {
            Bound::Start => self.start_ms,
            Bound::End => self.end_ms,
        }
    }

    pub fn with(self, bound: Bound, value_ms: u64) -> Self {
        match bound {
            Bound::Start => Self::new(value_ms, self.end_ms),
            Bound::End => Self::new(self.start_ms, value_ms),
        }
    }

    /// Bornes en secondes pour `imports::TimeRange` (le formulaire et la
    /// publication restent en secondes, comme le cœur).
    pub fn seconds(self) -> (f64, f64) {
        (self.start_ms as f64 / 1000., self.end_ms as f64 / 1000.)
    }
}

/// Borne réglable à la main ou au clavier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bound {
    Start,
    End,
}

/// Touche du découpeur ; les autres touches ne sont pas traitées (la référence
/// filtre `ArrowLeft`, `ArrowRight`, `Home`, `End`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    ArrowLeft,
    ArrowRight,
    Home,
    End,
}

/// Modificateurs du clavier : `Alt` = 1 ms, `Shift` = 100 ms, sinon 10 ms.
/// `Alt` gagne sur `Shift` (`MemeTrimmer.tsx:220`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub alt: bool,
    pub shift: bool,
}

/// Fenêtre dont on extrait une image d'aperçu.
///
/// `end_ms: None` : image à `start_ms`. `end_ms: Some(fin)` : l'aperçu montre
/// la **dernière** image de la plage `start_ms..fin` (le curseur est alors sur
/// la fin de la vidéo, `MemeTrimmer.tsx:111-113`, `:229-231`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PreviewWindow {
    pub start_ms: u64,
    pub end_ms: Option<u64>,
}

impl PreviewWindow {
    /// Position à passer à `preview_frame`. Pour une plage, viser 1 ms avant la
    /// fin évite de demander une image à la durée exacte, où le décodeur n'a
    /// plus de trame (`preview_frame` renvoie la première trame à/après
    /// l'offset). Tauri borne la plage à 10 s et garde la dernière image.
    pub fn frame_at_ms(self) -> u64 {
        self.end_ms
            .map(|end| end.saturating_sub(1))
            .unwrap_or(self.start_ms)
    }
}

/// Arrondi et borne d'une position en ms, dans l'ordre de la référence :
/// `Math.round(Math.max(min, Math.min(valeur, max)))`.
fn round_clamp(value: f64, min: f64, max: f64) -> u64 {
    let (min, max) = if min <= max { (min, max) } else { (max, min) };
    let value = if value.is_finite() { value } else { min };
    value.max(min).min(max).round() as u64
}

/// `borner` de la référence, sans panique sur des bornes inversées.
fn clamp_f64(value: f64, min: f64, max: f64) -> f64 {
    let (min, max) = if min <= max { (min, max) } else { (max, min) };
    if value.is_finite() {
        value.max(min).min(max)
    } else {
        min
    }
}

/// Durée exploitable : la référence force au moins 1 ms (`Math.max(1, dureeMs)`).
fn effective_duration(duration_ms: u64) -> u64 {
    duration_ms.max(1)
}

/// `fenetreAutour(centre, largeur, duree)` de `MemeTrimmer.tsx:46-50`.
///
/// La fenêtre fait au moins [`ZOOM_MIN_MS`], au plus la durée de la source, et
/// reste dans `0..duree`. Les appels réels passent des largeurs entières ; les
/// largeurs fractionnaires sont arrondies à la milliseconde.
pub fn zoom_window(centre_ms: f64, width_ms: f64, duration_ms: u64) -> Region {
    let duration = effective_duration(duration_ms) as f64;
    let width = width_ms.max(ZOOM_MIN_MS as f64).min(duration).round();
    let start = round_clamp(centre_ms - width / 2., 0., (duration - width).max(0.));
    Region::new(start, start + width as u64)
}

/// Millisecondes par pixel pour une piste de largeur `width_px`.
pub fn ms_per_pixel(window: Region, width_px: f64) -> f64 {
    window.len_ms().max(1) as f64 / width_px.max(1.)
}

/// Instant sous le pointeur, `x_px` depuis le bord gauche de la piste.
pub fn instant_at(window: Region, x_px: f64, width_px: f64) -> f64 {
    let ratio = clamp_f64(x_px / width_px.max(1.), 0., 1.);
    window.start_ms as f64 + ratio * window.len_ms().max(1) as f64
}

/// Position d'un instant sur la piste, en pourcentage borné (`PisteMeme.tsx:25`).
pub fn track_percent(window: Region, instant_ms: u64) -> f64 {
    let duration = window.len_ms().max(1) as f64;
    clamp_f64(
        (instant_ms as f64 - window.start_ms as f64) / duration * 100.,
        0.,
        100.,
    )
}

/// Géométrie peinte d'une piste (`PisteMeme.tsx:25-70`) : sélection, poignées
/// visibles seulement si leur borne est dans la fenêtre, curseur ambre.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrackGeometry {
    pub selection_visible: bool,
    pub selection_left_pct: f64,
    /// Largeur peinte, jamais sous 0,4 % (`Math.max(droite - gauche, 0.4)`).
    pub selection_width_pct: f64,
    pub start_handle_pct: Option<f64>,
    pub end_handle_pct: Option<f64>,
    pub cursor_pct: Option<f64>,
}

/// Calcule la géométrie d'une piste pour une fenêtre, une sélection et un
/// curseur donnés.
pub fn track_geometry(window: Region, region: Region, cursor_ms: Option<u64>) -> TrackGeometry {
    let visible = region.end_ms >= window.start_ms && region.start_ms <= window.end_ms;
    let left = track_percent(window, region.start_ms);
    let right = track_percent(window, region.end_ms);
    TrackGeometry {
        selection_visible: visible,
        selection_left_pct: if visible { left } else { 0. },
        selection_width_pct: if visible { (right - left).max(0.4) } else { 0. },
        start_handle_pct: window
            .contains(region.start_ms)
            .then(|| track_percent(window, region.start_ms)),
        end_handle_pct: window
            .contains(region.end_ms)
            .then(|| track_percent(window, region.end_ms)),
        cursor_pct: cursor_ms
            .filter(|cursor| window.contains(*cursor))
            .map(|cursor| track_percent(window, cursor)),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DragMode {
    Cursor,
    Start,
    End,
    Selection,
}

#[derive(Clone, Copy, Debug)]
struct Drag {
    mode: DragMode,
    x_px: f64,
    region: Region,
    cursor_ms: f64,
    ms_per_px: f64,
    follow_zoom: bool,
    zoom_width_ms: f64,
}

/// État complet du découpeur, équivalent aux `useState` de `MemeTrimmer`.
///
/// Toutes les méthodes qui déplacent le curseur ou commettent une région
/// correspondent à un `stopper()` de la référence : l'appelant arrête le
/// lecteur d'essai et efface le clip « en cours de test » autour de l'appel.
#[derive(Clone, Debug)]
pub struct MemeTrim {
    duration_ms: u64,
    min_ms: u64,
    max_ms: u64,
    region: Region,
    zoom: Region,
    cursor_ms: Option<u64>,
    preview: PreviewWindow,
    drag: Option<Drag>,
}

impl MemeTrim {
    /// État initial après analyse : sélection `0..min(10 s, durée)`, zoom
    /// `min(10 s, durée) + 2 × 2 s` centré sur la sélection, sans curseur.
    pub fn new(duration_ms: u64) -> Self {
        let duration_ms = effective_duration(duration_ms);
        let min_ms = MIN_CLIP_MS.min(duration_ms);
        let max_ms = MAX_CLIP_MS.min(duration_ms);
        let region = Region::new(0, max_ms);
        let zoom = zoom_window(
            max_ms as f64 / 2.,
            (max_ms + 2 * ZOOM_MARGIN_MS) as f64,
            duration_ms,
        );
        Self {
            duration_ms,
            min_ms,
            max_ms,
            region,
            zoom,
            cursor_ms: None,
            preview: PreviewWindow::default(),
            drag: None,
        }
    }

    /// Nouvelle source analysée : tout est remis à zéro, y compris un geste
    /// en cours. L'appelant vide aussi ses caches d'aperçu et de clip.
    pub fn reset(&mut self, duration_ms: u64) {
        *self = Self::new(duration_ms);
    }

    pub fn duration_ms(&self) -> u64 {
        self.duration_ms
    }

    pub fn min_ms(&self) -> u64 {
        self.min_ms
    }

    pub fn max_ms(&self) -> u64 {
        self.max_ms
    }

    pub fn region(&self) -> Region {
        self.region
    }

    pub fn zoom(&self) -> Region {
        self.zoom
    }

    pub fn cursor_ms(&self) -> Option<u64> {
        self.cursor_ms
    }

    pub fn preview(&self) -> PreviewWindow {
        self.preview
    }

    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Piste du haut : toute la source.
    pub fn overview(&self) -> Region {
        Region::new(0, self.duration_ms)
    }

    /// `peutFixer = curseur !== null && !occupe` (`MemeTrimmer.tsx:278`).
    pub fn can_fix(&self, busy: bool) -> bool {
        self.cursor_ms.is_some() && !busy
    }

    fn zoom_min_width_ms(&self) -> u64 {
        ZOOM_MIN_MS.min(self.duration_ms)
    }

    /// Bouton « Zoomer » désactivé à la largeur minimale (`:293`).
    pub fn can_zoom_in(&self) -> bool {
        self.zoom.len_ms() > self.zoom_min_width_ms()
    }

    /// Bouton « Dézoomer » désactivé quand le zoom couvre la source (`:292`).
    pub fn can_zoom_out(&self) -> bool {
        self.zoom.len_ms() < self.duration_ms
    }

    pub fn overview_geometry(&self) -> TrackGeometry {
        track_geometry(self.overview(), self.region, self.cursor_ms)
    }

    pub fn zoom_geometry(&self) -> TrackGeometry {
        track_geometry(self.zoom, self.region, self.cursor_ms)
    }

    /// Fenêtre d'aperçu pour un curseur : la dernière seconde quand on est sur
    /// la fin (`placerCurseur`, `MemeTrimmer.tsx:108-114`).
    fn preview_at(&self, point_ms: u64) -> PreviewWindow {
        if point_ms >= self.duration_ms {
            PreviewWindow {
                start_ms: self.duration_ms.saturating_sub(1_000),
                end_ms: Some(self.duration_ms),
            }
        } else {
            PreviewWindow {
                start_ms: point_ms,
                end_ms: None,
            }
        }
    }

    /// Retient un curseur déjà borné et met l'aperçu à jour.
    fn retain_cursor(&mut self, point_ms: u64) -> u64 {
        let point = point_ms.min(self.duration_ms);
        self.cursor_ms = Some(point);
        self.preview = self.preview_at(point);
        point
    }

    /// Curseur posé sur une borne, avec l'aperçu de cette borne :
    /// début → image du début ; fin → plage entière (dernière image).
    fn retain_bound(&mut self, bound: Bound) -> u64 {
        let value = self.region.value(bound);
        self.cursor_ms = Some(value);
        self.preview = match bound {
            Bound::Start => PreviewWindow {
                start_ms: self.region.start_ms,
                end_ms: None,
            },
            Bound::End => PreviewWindow {
                start_ms: self.region.start_ms,
                end_ms: Some(self.region.end_ms),
            },
        };
        value
    }

    /// Place le curseur (clic, glissement, lecture) et met l'aperçu à jour.
    pub fn place_cursor(&mut self, instant_ms: f64) -> u64 {
        let point = round_clamp(instant_ms, 0., self.duration_ms as f64);
        self.retain_cursor(point)
    }

    /// Applique une région et signale si elle a changé — c'est exactement le
    /// `if (r.debut !== precedent.debut || r.fin !== precedent.fin) onChange(…)`
    /// de `commettre` (`MemeTrimmer.tsx:116-125`). `bound` décide du curseur et
    /// de l'aperçu.
    pub fn commit(&mut self, region: Region, bound: Bound) -> bool {
        let end = region.end_ms.min(self.duration_ms);
        let start = region.start_ms.min(end);
        let next = Region::new(start, end);
        let previous = self.region;
        self.region = next;
        self.cursor_ms = Some(next.value(bound));
        self.preview = match bound {
            Bound::Start => PreviewWindow {
                start_ms: next.start_ms,
                end_ms: None,
            },
            Bound::End => PreviewWindow {
                start_ms: next.start_ms,
                end_ms: Some(next.end_ms),
            },
        };
        next != previous
    }

    fn begin_drag(
        &mut self,
        mode: DragMode,
        x_px: f64,
        window: Region,
        width_px: f64,
        follow_zoom: bool,
    ) {
        let cursor = self
            .cursor_ms
            .map(|cursor| cursor as f64)
            .unwrap_or(self.region.start_ms as f64);
        self.drag = Some(Drag {
            mode,
            x_px,
            region: self.region,
            cursor_ms: cursor,
            ms_per_px: ms_per_pixel(window, width_px),
            follow_zoom,
            zoom_width_ms: self.zoom.len_ms() as f64,
        });
    }

    /// Poignée de la vue d'ensemble : le zoom suit la sélection
    /// (`suivreZoom: true`, `MemeTrimmer.tsx:289`).
    pub fn begin_handle_on_overview(&mut self, bound: Bound, x_px: f64, width_px: f64) {
        let mode = match bound {
            Bound::Start => DragMode::Start,
            Bound::End => DragMode::End,
        };
        self.begin_drag(mode, x_px, self.overview(), width_px, true);
        self.retain_bound(bound);
    }

    /// Poignée de la vue zoomée : le zoom ne bouge pas pendant le geste
    /// (`suivreZoom: false`, `MemeTrimmer.tsx:296-297`).
    pub fn begin_handle_in_zoom(&mut self, bound: Bound, x_px: f64, width_px: f64) {
        let mode = match bound {
            Bound::Start => DragMode::Start,
            Bound::End => DragMode::End,
        };
        self.begin_drag(mode, x_px, self.zoom, width_px, false);
        self.retain_bound(bound);
    }

    /// Glissement du corps de la sélection dans la vue d'ensemble.
    pub fn begin_selection_drag(&mut self, x_px: f64, width_px: f64) {
        self.begin_drag(DragMode::Selection, x_px, self.overview(), width_px, true);
    }

    /// Clic sur le fond de la vue d'ensemble : garde la longueur, recentre la
    /// sélection et le zoom, puis arme le glissement de sélection
    /// (`positionnerSelection`, `MemeTrimmer.tsx:163-173`).
    pub fn click_overview(&mut self, instant_ms: f64, x_px: f64, width_px: f64) {
        let length = self.region.len_ms();
        let max_start = self.duration_ms.saturating_sub(length) as f64;
        let start = clamp_f64(instant_ms - length as f64 / 2., 0., max_start);
        let end = start + length as f64;
        let committed = Region::new(
            round_clamp(start, 0., max_start),
            round_clamp(end, 0., self.duration_ms as f64),
        );
        // La référence capture la largeur du zoom AVANT `centrerSelection`
        // (`setZoom` est asynchrone en React) : le glissement qui suit garde
        // l'échelle précédente.
        let zoom_width = self.zoom.len_ms() as f64;
        self.commit(committed, Bound::Start);
        self.zoom = zoom_window(
            (start + end) / 2.,
            length as f64 + 2. * ZOOM_MARGIN_MS as f64,
            self.duration_ms,
        );
        self.drag = Some(Drag {
            mode: DragMode::Selection,
            x_px,
            region: committed,
            cursor_ms: start,
            ms_per_px: ms_per_pixel(self.overview(), width_px),
            follow_zoom: true,
            zoom_width_ms: zoom_width,
        });
    }

    /// Clic sur le fond de la vue zoomée : place le curseur sans toucher à la
    /// sélection, puis arme le glissement du curseur (`viser`, `:175-180`).
    pub fn click_zoom(&mut self, instant_ms: f64, x_px: f64, width_px: f64) {
        self.place_cursor(instant_ms);
        self.drag = Some(Drag {
            mode: DragMode::Cursor,
            x_px,
            region: self.region,
            cursor_ms: instant_ms,
            ms_per_px: ms_per_pixel(self.zoom, width_px),
            follow_zoom: false,
            zoom_width_ms: self.zoom.len_ms() as f64,
        });
    }

    /// Déplacement du pointeur pendant un geste. Renvoie `true` quand la région
    /// a changé (l'appelant met alors à jour `clip_range` et invalide le clip
    /// préparé). Le delta est calculé depuis la position capturée au
    /// `pointerdown`, jamais accumulé : le zoom qui suit ne fait pas dériver la
    /// sélection (`PisteMeme.tsx:20-21`).
    pub fn drag_to(&mut self, x_px: f64) -> bool {
        let Some(drag) = self.drag else {
            return false;
        };
        let delta = (x_px - drag.x_px) * drag.ms_per_px;
        match drag.mode {
            DragMode::Cursor => {
                self.place_cursor(drag.cursor_ms + delta);
                false
            }
            DragMode::Selection => {
                let length = drag.region.len_ms();
                let max_start = self.duration_ms.saturating_sub(length) as f64;
                let start = clamp_f64(drag.region.start_ms as f64 + delta, 0., max_start);
                let end = start + length as f64;
                let changed = self.commit(
                    Region::new(
                        round_clamp(start, 0., max_start),
                        round_clamp(end, 0., self.duration_ms as f64),
                    ),
                    Bound::Start,
                );
                if drag.follow_zoom {
                    self.zoom =
                        zoom_window((start + end) / 2., drag.zoom_width_ms, self.duration_ms);
                }
                changed
            }
            DragMode::Start => {
                let min = (drag.region.end_ms as f64 - self.max_ms as f64).max(0.);
                let max = drag.region.end_ms as f64 - self.min_ms as f64;
                let start = clamp_f64(drag.region.start_ms as f64 + delta, min, max);
                let changed = self.commit(
                    Region::new(round_clamp(start, min, max), drag.region.end_ms),
                    Bound::Start,
                );
                if drag.follow_zoom {
                    self.zoom = zoom_window(
                        (start + drag.region.end_ms as f64) / 2.,
                        drag.zoom_width_ms,
                        self.duration_ms,
                    );
                }
                changed
            }
            DragMode::End => {
                let min = drag.region.start_ms as f64 + self.min_ms as f64;
                let max =
                    (drag.region.start_ms as f64 + self.max_ms as f64).min(self.duration_ms as f64);
                let end = clamp_f64(drag.region.end_ms as f64 + delta, min, max);
                let changed = self.commit(
                    Region::new(drag.region.start_ms, round_clamp(end, min, max)),
                    Bound::End,
                );
                if drag.follow_zoom {
                    self.zoom = zoom_window(
                        (drag.region.start_ms as f64 + end) / 2.,
                        drag.zoom_width_ms,
                        self.duration_ms,
                    );
                }
                changed
            }
        }
    }

    /// `pointerup` / `pointercancel` / `blur` : le geste s'arrête.
    pub fn end_drag(&mut self) {
        self.drag = None;
    }

    /// Flèches sur une poignée : `Alt` = 1 ms, `Shift` = 100 ms, sinon 10 ms ;
    /// `Home`/`End` collent à la borne extrême autorisée (`toucheBorne`,
    /// `MemeTrimmer.tsx:215-225`). Renvoie `true` si la région a changé.
    pub fn handle_key(&mut self, bound: Bound, key: Key, modifiers: Modifiers) -> bool {
        let step = if modifiers.alt {
            1
        } else if modifiers.shift {
            100
        } else {
            10
        };
        let region = self.region;
        let (min, max) = match bound {
            Bound::Start => (
                region.end_ms.saturating_sub(self.max_ms),
                region.end_ms.saturating_sub(self.min_ms),
            ),
            Bound::End => (
                region.start_ms.saturating_add(self.min_ms),
                region
                    .start_ms
                    .saturating_add(self.max_ms)
                    .min(self.duration_ms),
            ),
        };
        let target = match key {
            Key::Home => min,
            Key::End => max,
            Key::ArrowLeft => region.value(bound).saturating_sub(step),
            Key::ArrowRight => region.value(bound).saturating_add(step),
        };
        let value = target.min(max.max(min)).max(min);
        self.commit(region.with(bound, value), bound)
    }

    /// « Fixer le début / la fin » : cale la borne sur le curseur, ou sur la
    /// position native exacte du lecteur quand elle est fournie (la référence
    /// relit `etatLecteurVideo()` au clic pour ne pas perdre la précision après
    /// une pause, `MemeTrimmer.tsx:244-267`). Recentre ensuite le zoom sur la
    /// sélection. `None` si aucun curseur n'existe encore.
    pub fn fix_bound(&mut self, bound: Bound, live_ms: Option<u64>) -> Option<bool> {
        let cursor = self.cursor_ms?;
        let point = live_ms.unwrap_or(cursor).min(self.duration_ms);
        let mut region = self.region;
        match bound {
            Bound::Start => {
                region.start_ms = point.min(self.duration_ms.saturating_sub(self.min_ms));
                if region.end_ms < region.start_ms.saturating_add(self.min_ms) {
                    region.end_ms = region
                        .start_ms
                        .saturating_add(self.max_ms)
                        .min(self.duration_ms);
                }
                if region.len_ms() > self.max_ms {
                    region.end_ms = region.start_ms.saturating_add(self.max_ms);
                }
            }
            Bound::End => {
                region.end_ms = point.max(self.min_ms).min(self.duration_ms);
                if region.start_ms > region.end_ms.saturating_sub(self.min_ms) {
                    region.start_ms = region.end_ms.saturating_sub(self.max_ms);
                }
                if region.len_ms() > self.max_ms {
                    region.start_ms = region.end_ms.saturating_sub(self.max_ms);
                }
            }
        }
        let changed = self.commit(region, bound);
        self.center_selection();
        Some(changed)
    }

    /// Variante « essai » de [`Self::fix_bound`] : la position du lecteur est
    /// relative au clip préparé, donc on rajoute le début de la sélection
    /// (`MemeTrimmer.tsx:252`).
    pub fn fix_bound_from_playback(
        &mut self,
        bound: Bound,
        position_ms: u64,
        trial: bool,
    ) -> Option<bool> {
        let offset = if trial { self.region.start_ms } else { 0 };
        self.fix_bound(bound, Some(position_ms.saturating_add(offset)))
    }

    /// Recentre le zoom sur la sélection courante avec 2 s de marge de chaque
    /// côté (`centrerSelection`, `:146-148`).
    pub fn center_selection(&mut self) {
        self.zoom = zoom_window(
            (self.region.start_ms + self.region.end_ms) as f64 / 2.,
            self.region.len_ms() as f64 + 2. * ZOOM_MARGIN_MS as f64,
            self.duration_ms,
        );
    }

    /// « Zoomer » (0,5) / « Dézoomer » (2) autour du curseur s'il est dans la
    /// fenêtre, sinon autour du centre de la fenêtre (`:269-272`).
    pub fn zoom_by(&mut self, factor: f64) {
        if !factor.is_finite() || factor <= 0. {
            return;
        }
        let centre = match self.cursor_ms {
            Some(cursor) if self.zoom.contains(cursor) => cursor as f64,
            _ => (self.zoom.start_ms + self.zoom.end_ms) as f64 / 2.,
        };
        self.zoom = zoom_window(centre, self.zoom.len_ms() as f64 * factor, self.duration_ms);
    }

    /// Position de départ du lecteur : `min(curseur ?? debut, duree - 1)`
    /// (`lireCurseur`, `MemeTrimmer.tsx:241`).
    pub fn playback_start_ms(&self) -> u64 {
        self.cursor_ms
            .unwrap_or(self.region.start_ms)
            .min(self.duration_ms.saturating_sub(1))
    }

    /// Pendant la lecture : le curseur suit le lecteur. En essai, la position
    /// est relative au clip préparé, donc on ajoute le début de sélection
    /// (`suivreLecture`, `:227-232`).
    pub fn follow_playback(&mut self, position_ms: u64, trial: bool) -> u64 {
        let offset = if trial { self.region.start_ms } else { 0 };
        self.place_cursor(position_ms.saturating_add(offset) as f64)
    }

    /// Aucune extraction d'image pendant une lecture (`:128-129`).
    pub fn image_wanted(&self, playing: bool) -> bool {
        !playing
    }

    /// Clé de la dernière demande d'image : source + fenêtre d'aperçu. Deux
    /// demandes de même clé sont identiques ; tout déplacement change la clé.
    pub fn preview_key(&self, source: &str) -> PreviewKey {
        PreviewKey {
            source: source.to_owned(),
            start_ms: self.preview.start_ms,
            end_ms: self.preview.end_ms,
        }
    }

    /// Clé du clip préparé : source + région en millisecondes, l'équivalent de
    /// `${source}:${region.debut}:${region.fin}` (`MemeboardPanel.tsx:583`).
    pub fn clip_key(&self, source: &str) -> ClipKey {
        ClipKey {
            source: source.to_owned(),
            start_ms: self.region.start_ms,
            end_ms: self.region.end_ms,
        }
    }
}

/// Identité d'une demande d'image d'aperçu.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PreviewKey {
    pub source: String,
    pub start_ms: u64,
    pub end_ms: Option<u64>,
}

/// Identité d'un clip préparé — le cache ne vaut que pour cette source et
/// cette région exactes.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ClipKey {
    pub source: String,
    pub start_ms: u64,
    pub end_ms: u64,
}

/// Dernière demande asynchrone (image ou préparation) : seule la réponse du
/// dernier [`LatestRequest::begin`] **et** de la clé encore désirée est
/// acceptée. C'est le drapeau `vivant` des effets React et le
/// `prepare.cle === cle` de `MemeboardPanel`, réunis.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LatestRequest<K> {
    next_token: u64,
    in_flight: Option<(u64, K)>,
    applied: Option<K>,
}

impl<K> Default for LatestRequest<K> {
    fn default() -> Self {
        Self {
            next_token: 0,
            in_flight: None,
            applied: None,
        }
    }
}

impl<K: Clone + PartialEq> LatestRequest<K> {
    /// Arme une demande et renvoie son jeton. Toute demande précédente devient
    /// obsolète.
    pub fn begin(&mut self, key: K) -> u64 {
        self.next_token = self.next_token.wrapping_add(1);
        self.in_flight = Some((self.next_token, key));
        self.next_token
    }

    pub fn is_current(&self, token: u64, key: &K) -> bool {
        self.in_flight
            .as_ref()
            .is_some_and(|(current, current_key)| *current == token && current_key == key)
    }

    /// Accepte une réponse. `false` si une demande plus récente est partie ou
    /// si la clé n'est plus celle qui est attendue : la réponse est jetée.
    pub fn accept(&mut self, token: u64, key: &K) -> bool {
        if !self.is_current(token, key) {
            return false;
        }
        self.applied = Some(key.clone());
        self.in_flight = None;
        true
    }

    /// Échec de la demande courante : elle n'est plus en vol.
    pub fn reject(&mut self, token: u64) {
        if self
            .in_flight
            .as_ref()
            .is_some_and(|(current, _)| *current == token)
        {
            self.in_flight = None;
        }
    }

    /// Invalide la demande en vol (fermeture de la modale, changement de
    /// source) sans toucher à la dernière valeur appliquée.
    pub fn invalidate(&mut self) {
        self.in_flight = None;
    }

    pub fn applied(&self) -> Option<&K> {
        self.applied.as_ref()
    }

    pub fn is_applied(&self, key: &K) -> bool {
        self.applied.as_ref() == Some(key)
    }
}

/// Cache à une entrée du clip préparé. `Tester chez moi` puis `Envoyer`
/// réutilisent le même fichier tant que la clé n'a pas changé
/// (`MemeboardPanel.tsx:572-573`, `:613-619`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreparedCache {
    key: Option<ClipKey>,
}

impl Default for PreparedCache {
    fn default() -> Self {
        Self { key: None }
    }
}

impl PreparedCache {
    pub fn is_prepared_for(&self, key: &ClipKey) -> bool {
        self.key.as_ref() == Some(key)
    }

    pub fn store(&mut self, key: ClipKey) {
        self.key = Some(key);
    }

    pub fn clear(&mut self) {
        self.key = None;
    }

    pub fn key(&self) -> Option<&ClipKey> {
        self.key.as_ref()
    }
}

/// `temps(ms)` de la référence : `m:ss.mmm`, arrondi à la milliseconde.
pub fn clock(ms: f64) -> String {
    let total = if ms.is_finite() {
        ms.max(0.).round() as u64
    } else {
        0
    };
    let seconds = total / 1000;
    format!("{}:{:02}.{:03}", seconds / 60, seconds % 60, total % 1000)
}

/// Étiquette d'une graduation de piste : deux décimales sous 5 s, une
/// au-dessus (`PisteMeme.tsx:45-48`).
pub fn track_time(window: Region, instant_ms: f64) -> String {
    let seconds = if instant_ms.is_finite() {
        instant_ms.max(0.) / 1000.
    } else {
        0.
    };
    let minutes = (seconds / 60.).floor() as u64;
    let seconds = seconds % 60.;
    if window.len_ms() < 5_000 {
        format!("{minutes}:{seconds:05.2}")
    } else {
        format!("{minutes}:{seconds:04.1}")
    }
}

/// Étiquette à une fraction (0, 0.5, 1) d'une fenêtre.
pub fn track_label(window: Region, fraction: f64) -> String {
    let instant = window.start_ms as f64 + window.len_ms().max(1) as f64 * fraction;
    track_time(window, instant)
}

#[cfg(test)]
mod tests {
    use super::{
        Bound, ClipKey, Key, LatestRequest, MemeTrim, Modifiers, PreparedCache, PreviewKey,
        PreviewWindow, Region, clock, instant_at, ms_per_pixel, track_geometry, track_label,
        track_percent, track_time, zoom_window,
    };

    fn mods(alt: bool, shift: bool) -> Modifiers {
        Modifiers { alt, shift }
    }

    fn close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "attendu {expected}, obtenu {actual}"
        );
    }

    #[test]
    fn initial_state_matches_tauri_and_handles_degenerate_durations() {
        let trim = MemeTrim::new(20_000);
        assert_eq!(trim.duration_ms(), 20_000);
        assert_eq!((trim.min_ms(), trim.max_ms()), (500, 10_000));
        assert_eq!(trim.region(), Region::new(0, 10_000));
        assert_eq!(trim.zoom(), Region::new(0, 14_000));
        assert_eq!(trim.cursor_ms(), None);
        assert_eq!(trim.preview(), PreviewWindow::default());

        let short = MemeTrim::new(400);
        assert_eq!((short.min_ms(), short.max_ms()), (400, 400));
        assert_eq!(short.region(), Region::new(0, 400));
        assert_eq!(short.zoom(), Region::new(0, 400));

        let empty = MemeTrim::new(0);
        assert_eq!(empty.duration_ms(), 1);
        assert_eq!((empty.min_ms(), empty.max_ms()), (1, 1));
        assert_eq!(empty.region(), Region::new(0, 1));
        assert_eq!(empty.zoom(), Region::new(0, 1));
    }

    #[test]
    fn zoom_window_clamps_centre_and_width_like_fenetre_autour() {
        assert_eq!(zoom_window(5_000., 14_000., 20_000), Region::new(0, 14_000));
        assert_eq!(zoom_window(0., 100., 20_000), Region::new(0, 250));
        assert_eq!(
            zoom_window(20_000., 100., 20_000),
            Region::new(19_750, 20_000)
        );
        assert_eq!(zoom_window(1_000., 50_000., 5_000), Region::new(0, 5_000));
        assert_eq!(zoom_window(-500., 4_000., 20_000), Region::new(0, 4_000));
        assert_eq!(
            zoom_window(19_999., 4_000., 20_000),
            Region::new(16_000, 20_000)
        );
    }

    #[test]
    fn track_geometry_and_pointer_helpers_follow_piste_meme() {
        let overview = Region::new(0, 20_000);
        let zoom = Region::new(0, 14_000);
        close(instant_at(overview, 250., 1_000.), 5_000.);
        close(instant_at(zoom, 250., 1_000.), 3_500.);
        close(ms_per_pixel(zoom, 1_000.), 14.);
        close(ms_per_pixel(overview, 0.), 20_000.);
        close(track_percent(zoom, 3_500), 25.);
        close(track_percent(zoom, 20_000), 100.);
        close(track_percent(Region::new(2_000, 6_000), 1_000), 0.);

        let geometry = track_geometry(zoom, Region::new(0, 10_000), Some(3_500));
        assert!(geometry.selection_visible);
        close(geometry.selection_left_pct, 0.);
        close(geometry.selection_width_pct, 10_000. / 14_000. * 100.);
        assert_eq!(geometry.start_handle_pct, Some(0.));
        close(geometry.end_handle_pct.unwrap(), 10_000. / 14_000. * 100.);
        close(geometry.cursor_pct.unwrap(), 25.);

        let tiny = track_geometry(Region::new(0, 100_000), Region::new(0, 100), None);
        close(tiny.selection_width_pct, 0.4);

        let outside = track_geometry(
            Region::new(5_000, 9_000),
            Region::new(0, 1_000),
            Some(2_000),
        );
        assert!(!outside.selection_visible);
        assert_eq!(outside.start_handle_pct, None);
        assert_eq!(outside.end_handle_pct, None);
        assert_eq!(outside.cursor_pct, None);
    }

    #[test]
    fn zoom_click_places_cursor_without_touching_selection() {
        let mut trim = MemeTrim::new(20_000);
        let zoom = trim.zoom();
        trim.click_zoom(instant_at(zoom, 250., 1_000.), 250., 1_000.);
        assert_eq!(trim.cursor_ms(), Some(3_500));
        assert_eq!(
            trim.preview(),
            PreviewWindow {
                start_ms: 3_500,
                end_ms: None
            }
        );
        assert_eq!(trim.region(), Region::new(0, 10_000));
        assert!(trim.is_dragging());
    }

    #[test]
    fn fixing_start_then_end_reproduces_the_react_scenario() {
        let mut trim = MemeTrim::new(20_000);
        trim.click_zoom(instant_at(trim.zoom(), 250., 1_000.), 250., 1_000.);
        assert_eq!(trim.fix_bound(Bound::Start, None), Some(true));
        assert_eq!(trim.region(), Region::new(3_500, 10_000));
        assert_eq!(trim.cursor_ms(), Some(3_500));
        assert_eq!(
            trim.preview(),
            PreviewWindow {
                start_ms: 3_500,
                end_ms: None
            }
        );
        assert_eq!(trim.zoom(), Region::new(1_500, 12_000));

        trim.click_zoom(instant_at(trim.zoom(), 500., 1_000.), 500., 1_000.);
        assert_eq!(trim.cursor_ms(), Some(6_750));
        assert_eq!(trim.fix_bound(Bound::End, None), Some(true));
        assert_eq!(trim.region(), Region::new(3_500, 6_750));
        assert_eq!(
            trim.preview(),
            PreviewWindow {
                start_ms: 3_500,
                end_ms: Some(6_750)
            }
        );
        assert_eq!(trim.zoom(), Region::new(1_500, 8_750));
    }

    #[test]
    fn fixing_start_near_the_end_builds_a_500ms_clip_and_previews_the_last_second() {
        let mut trim = MemeTrim::new(20_000);
        trim.place_cursor(20_000.);
        assert_eq!(
            trim.preview(),
            PreviewWindow {
                start_ms: 19_000,
                end_ms: Some(20_000)
            }
        );
        assert_eq!(trim.fix_bound(Bound::Start, None), Some(true));
        assert_eq!(trim.region(), Region::new(19_500, 20_000));
        assert_eq!(trim.cursor_ms(), Some(19_500));
        assert_eq!(trim.zoom(), Region::new(15_500, 20_000));
    }

    #[test]
    fn fixing_end_below_the_minimum_produces_a_500ms_clip() {
        let mut trim = MemeTrim::new(20_000);
        trim.place_cursor(200.);
        assert_eq!(trim.fix_bound(Bound::End, None), Some(true));
        assert_eq!(trim.region(), Region::new(0, 500));
        assert_eq!(trim.cursor_ms(), Some(500));
        assert_eq!(
            trim.preview(),
            PreviewWindow {
                start_ms: 0,
                end_ms: Some(500)
            }
        );
    }

    #[test]
    fn fixing_without_a_cursor_is_a_no_op() {
        let mut trim = MemeTrim::new(20_000);
        assert_eq!(trim.fix_bound(Bound::Start, None), None);
        assert_eq!(trim.fix_bound(Bound::End, Some(4_000)), None);
        assert_eq!(trim.region(), Region::new(0, 10_000));
    }

    #[test]
    fn dragging_the_selection_moves_it_and_keeps_its_length_and_zoom_follows() {
        let mut trim = MemeTrim::new(20_000);
        trim.begin_selection_drag(100., 1_000.);
        assert!(trim.drag_to(350.));
        assert_eq!(trim.region(), Region::new(5_000, 15_000));
        assert_eq!(trim.cursor_ms(), Some(5_000));
        assert_eq!(trim.zoom(), Region::new(3_000, 17_000));
        assert!(!trim.drag_to(350.));
        trim.end_drag();
        assert!(!trim.drag_to(800.));
        assert_eq!(trim.region(), Region::new(5_000, 15_000));
    }

    #[test]
    fn selection_drag_clamps_at_both_ends() {
        let mut trim = MemeTrim::new(20_000);
        trim.begin_selection_drag(0., 1_000.);
        assert!(trim.drag_to(10_000.));
        assert_eq!(trim.region(), Region::new(10_000, 20_000));
        trim.end_drag();

        trim.begin_selection_drag(0., 1_000.);
        assert!(trim.drag_to(-10_000.));
        assert_eq!(trim.region(), Region::new(0, 10_000));
    }

    #[test]
    fn clicking_the_overview_repositions_and_recentres_before_dragging() {
        let mut trim = MemeTrim::new(20_000);
        trim.click_overview(2_000., 100., 1_000.);
        assert_eq!(trim.region(), Region::new(0, 10_000));
        assert_eq!(trim.zoom(), Region::new(0, 14_000));
        assert!(trim.drag_to(350.));
        assert_eq!(trim.region(), Region::new(5_000, 15_000));
        assert_eq!(trim.zoom(), Region::new(3_000, 17_000));

        let mut end = MemeTrim::new(20_000);
        end.click_overview(20_000., 1_000., 1_000.);
        assert_eq!(end.region(), Region::new(10_000, 20_000));
        assert_eq!(end.zoom(), Region::new(6_000, 20_000));
    }

    #[test]
    fn end_handle_stops_at_ten_seconds_without_moving_the_start() {
        let mut trim = MemeTrim::new(20_000);
        trim.begin_handle_on_overview(Bound::End, 505., 1_000.);
        assert_eq!(trim.cursor_ms(), Some(10_000));
        assert_eq!(
            trim.preview(),
            PreviewWindow {
                start_ms: 0,
                end_ms: Some(10_000)
            }
        );
        assert!(!trim.drag_to(515.));
        assert_eq!(trim.region(), Region::new(0, 10_000));

        trim.end_drag();
        trim.begin_handle_on_overview(Bound::End, 0., 1_000.);
        assert!(trim.drag_to(-10_000.));
        assert_eq!(trim.region(), Region::new(0, 500));
    }

    #[test]
    fn start_handle_clamps_between_maximum_and_minimum_length() {
        let mut trim = MemeTrim::new(20_000);
        trim.begin_handle_on_overview(Bound::Start, 0., 1_000.);
        assert!(trim.drag_to(5_000.));
        assert_eq!(trim.region(), Region::new(9_500, 10_000));
        trim.end_drag();

        trim.begin_handle_on_overview(Bound::Start, 0., 1_000.);
        assert!(trim.drag_to(-10_000.));
        assert_eq!(trim.region(), Region::new(0, 10_000));
    }

    #[test]
    fn zoom_handle_keeps_its_scale_and_uses_the_ms_per_pixel_captured_at_pointer_down() {
        let mut trim = MemeTrim::new(60_000);
        assert_eq!(trim.zoom(), Region::new(0, 14_000));
        trim.begin_handle_in_zoom(Bound::Start, 12., 1_000.);
        assert!(trim.drag_to(112.));
        assert_eq!(trim.region(), Region::new(1_400, 10_000));
        assert!(trim.drag_to(212.));
        assert_eq!(trim.region(), Region::new(2_800, 10_000));
        assert_eq!(trim.zoom(), Region::new(0, 14_000));
        assert!(trim.handle_key(Bound::Start, Key::ArrowRight, mods(true, false)));
        assert_eq!(trim.region(), Region::new(2_801, 10_000));
    }

    #[test]
    fn cursor_drag_moves_only_the_cursor() {
        let mut trim = MemeTrim::new(60_000);
        trim.click_zoom(7_000., 500., 1_000.);
        assert_eq!(trim.cursor_ms(), Some(7_000));
        assert!(!trim.drag_to(600.));
        assert_eq!(trim.cursor_ms(), Some(8_400));
        assert_eq!(trim.region(), Region::new(0, 10_000));
        assert!(!trim.drag_to(-1_000.));
        assert_eq!(trim.cursor_ms(), Some(0));
        assert_eq!(
            trim.preview(),
            PreviewWindow {
                start_ms: 0,
                end_ms: None
            }
        );
    }

    #[test]
    fn keyboard_steps_one_ten_and_hundred_ms_with_home_and_end() {
        let mut trim = MemeTrim::new(60_000);
        assert!(trim.handle_key(Bound::Start, Key::ArrowRight, mods(false, false)));
        assert_eq!(trim.region().start_ms, 10);
        assert_eq!(trim.cursor_ms(), Some(10));
        assert!(trim.handle_key(Bound::Start, Key::ArrowRight, mods(false, true)));
        assert_eq!(trim.region().start_ms, 110);
        assert!(trim.handle_key(Bound::Start, Key::ArrowRight, mods(true, false)));
        assert_eq!(trim.region().start_ms, 111);
        assert!(trim.handle_key(Bound::Start, Key::ArrowRight, mods(true, true)));
        assert_eq!(trim.region().start_ms, 112);
        assert!(trim.handle_key(Bound::Start, Key::ArrowLeft, mods(false, false)));
        assert_eq!(trim.region().start_ms, 102);
        assert!(trim.handle_key(Bound::Start, Key::Home, mods(false, false)));
        assert_eq!(trim.region().start_ms, 0);
        assert!(trim.handle_key(Bound::Start, Key::End, mods(false, false)));
        assert_eq!(trim.region(), Region::new(9_500, 10_000));
        assert!(trim.handle_key(Bound::Start, Key::ArrowLeft, mods(false, false)));
        assert_eq!(trim.region(), Region::new(9_490, 10_000));

        assert!(trim.handle_key(Bound::End, Key::Home, mods(false, false)));
        assert_eq!(trim.region(), Region::new(9_490, 9_990));
        assert!(trim.handle_key(Bound::End, Key::End, mods(false, false)));
        assert_eq!(trim.region(), Region::new(9_490, 19_490));
        assert_eq!(trim.cursor_ms(), Some(19_490));
        assert!(!trim.handle_key(Bound::End, Key::ArrowRight, mods(false, false)));
        assert!(trim.handle_key(Bound::End, Key::ArrowLeft, mods(false, true)));
        assert_eq!(trim.region(), Region::new(9_490, 19_390));
    }

    #[test]
    fn keyboard_clamps_at_zero_and_keeps_the_maximum_length() {
        let mut trim = MemeTrim::new(20_000);
        assert!(!trim.handle_key(Bound::Start, Key::ArrowLeft, mods(false, false)));
        assert_eq!(trim.region(), Region::new(0, 10_000));

        let mut wide = MemeTrim::new(30_000);
        wide.begin_selection_drag(0., 1_000.);
        wide.drag_to(400.);
        assert_eq!(wide.region(), Region::new(12_000, 22_000));
        wide.end_drag();
        assert!(!wide.handle_key(Bound::End, Key::End, mods(false, false)));
        assert_eq!(wide.region(), Region::new(12_000, 22_000));
        assert!(!wide.handle_key(Bound::Start, Key::Home, mods(false, false)));
        assert_eq!(wide.region(), Region::new(12_000, 22_000));
    }

    #[test]
    fn zoom_controls_follow_the_cursor_then_the_window_centre_and_stop_at_bounds() {
        let mut trim = MemeTrim::new(60_000);
        trim.place_cursor(7_000.);
        trim.zoom_by(0.5);
        assert_eq!(trim.zoom(), Region::new(3_500, 10_500));
        trim.zoom_by(0.5);
        assert_eq!(trim.zoom(), Region::new(5_250, 8_750));
        trim.zoom_by(0.5);
        assert_eq!(trim.zoom(), Region::new(6_125, 7_875));
        trim.zoom_by(0.5);
        assert_eq!(trim.zoom(), Region::new(6_563, 7_438));
        trim.zoom_by(0.5);
        assert_eq!(trim.zoom(), Region::new(6_781, 7_219));
        assert!(trim.can_zoom_in());
        trim.zoom_by(0.5);
        assert_eq!(trim.zoom(), Region::new(6_875, 7_125));
        assert!(!trim.can_zoom_in());
        trim.zoom_by(0.5);
        assert_eq!(trim.zoom(), Region::new(6_875, 7_125));

        trim.place_cursor(20_000.);
        trim.zoom_by(2.);
        assert_eq!(trim.zoom(), Region::new(6_750, 7_250));
        for _ in 0..8 {
            trim.zoom_by(2.);
        }
        assert_eq!(trim.zoom(), Region::new(0, 60_000));
        assert!(!trim.can_zoom_out());
        assert!(trim.can_zoom_in());
    }

    #[test]
    fn centering_uses_the_selection_plus_two_margins() {
        let mut trim = MemeTrim::new(60_000);
        trim.place_cursor(7_500.);
        trim.fix_bound(Bound::End, None);
        assert_eq!(trim.region(), Region::new(0, 7_500));
        trim.place_cursor(2_500.);
        trim.fix_bound(Bound::Start, None);
        assert_eq!(trim.region(), Region::new(2_500, 7_500));
        assert_eq!(trim.zoom(), Region::new(500, 9_500));
        trim.center_selection();
        assert_eq!(trim.zoom(), Region::new(500, 9_500));
    }

    #[test]
    fn playback_follows_the_player_with_the_trial_offset_and_stops_at_the_last_frame() {
        let mut trim = MemeTrim::new(20_000);
        assert_eq!(trim.playback_start_ms(), 0);
        trim.place_cursor(7_350.);
        assert_eq!(trim.follow_playback(7_350, false), 7_350);
        assert_eq!(trim.playback_start_ms(), 7_350);

        trim.fix_bound(Bound::Start, None);
        assert_eq!(trim.region(), Region::new(7_350, 10_000));
        assert_eq!(trim.follow_playback(350, true), 7_700);
        assert_eq!(trim.follow_playback(20_000, false), 20_000);
        assert_eq!(
            trim.preview(),
            PreviewWindow {
                start_ms: 19_000,
                end_ms: Some(20_000)
            }
        );
        assert_eq!(trim.playback_start_ms(), 19_999);
    }

    #[test]
    fn fixing_from_playback_uses_the_live_position_and_the_trial_offset() {
        let mut trim = MemeTrim::new(20_000);
        trim.place_cursor(3_000.);
        trim.fix_bound(Bound::Start, None);
        assert_eq!(trim.region(), Region::new(3_000, 10_000));
        assert_eq!(
            trim.fix_bound_from_playback(Bound::End, 1_250, true),
            Some(true)
        );
        assert_eq!(trim.region(), Region::new(3_000, 4_250));
        assert_eq!(trim.cursor_ms(), Some(4_250));

        assert_eq!(
            trim.fix_bound_from_playback(Bound::End, 7_488, false),
            Some(true)
        );
        assert_eq!(trim.region(), Region::new(3_000, 7_488));
    }

    #[test]
    fn preview_keys_change_with_cursor_and_region_and_clip_key_is_the_region() {
        let mut trim = MemeTrim::new(20_000);
        assert_eq!(
            trim.clip_key("clip.mp4"),
            ClipKey {
                source: "clip.mp4".into(),
                start_ms: 0,
                end_ms: 10_000
            }
        );
        assert_eq!(
            trim.preview_key("clip.mp4"),
            PreviewKey {
                source: "clip.mp4".into(),
                start_ms: 0,
                end_ms: None
            }
        );
        trim.place_cursor(3_500.);
        assert_eq!(trim.preview_key("clip.mp4").start_ms, 3_500);
        trim.fix_bound(Bound::Start, None);
        assert_eq!(
            trim.clip_key("clip.mp4"),
            ClipKey {
                source: "clip.mp4".into(),
                start_ms: 3_500,
                end_ms: 10_000
            }
        );
        trim.place_cursor(6_750.);
        trim.fix_bound(Bound::End, None);
        assert_eq!(
            trim.preview_key("clip.mp4"),
            PreviewKey {
                source: "clip.mp4".into(),
                start_ms: 3_500,
                end_ms: Some(6_750)
            }
        );
        assert_eq!(trim.clip_key("clip.mp4").end_ms, 6_750);
        assert_ne!(trim.clip_key("clip.mp4"), trim.clip_key("autre.mp4"));
    }

    #[test]
    fn latest_request_accepts_only_the_last_token_and_the_current_key() {
        let k1 = PreviewKey {
            source: "clip.mp4".into(),
            start_ms: 1_000,
            end_ms: None,
        };
        let k2 = PreviewKey {
            source: "clip.mp4".into(),
            start_ms: 2_000,
            end_ms: None,
        };
        let mut gate: LatestRequest<PreviewKey> = LatestRequest::default();
        assert!(gate.applied().is_none());
        let first = gate.begin(k1.clone());
        assert!(gate.is_current(first, &k1));
        let second = gate.begin(k2.clone());
        assert!(!gate.accept(first, &k1));
        assert!(!gate.is_applied(&k1));
        assert!(!gate.accept(second, &k1));
        assert!(gate.accept(second, &k2));
        assert!(gate.is_applied(&k2));
        assert!(!gate.accept(second, &k2));
        assert!(gate.applied().is_some());

        let third = gate.begin(k1.clone());
        gate.reject(second);
        assert!(gate.is_current(third, &k1));
        gate.invalidate();
        assert!(!gate.accept(third, &k1));
        assert!(gate.is_applied(&k2));
    }

    #[test]
    fn prepared_cache_is_keyed_by_source_and_exact_region() {
        let mut trim = MemeTrim::new(20_000);
        let key = trim.clip_key("clip.mp4");
        let mut cache = PreparedCache::default();
        assert!(!cache.is_prepared_for(&key));
        cache.store(key.clone());
        assert!(cache.is_prepared_for(&key));
        assert_eq!(cache.key(), Some(&key));

        trim.place_cursor(4_000.);
        trim.fix_bound(Bound::Start, None);
        assert_eq!(trim.region(), Region::new(4_000, 10_000));
        assert!(!cache.is_prepared_for(&trim.clip_key("clip.mp4")));
        assert!(!cache.is_prepared_for(&ClipKey {
            source: "autre.mp4".into(),
            start_ms: 0,
            end_ms: 10_000
        }));
        cache.clear();
        assert!(!cache.is_prepared_for(&key));
    }

    #[test]
    fn reset_clears_region_zoom_cursor_preview_and_drag() {
        let mut trim = MemeTrim::new(20_000);
        trim.place_cursor(4_000.);
        trim.begin_selection_drag(0., 1_000.);
        trim.drag_to(10.);
        assert!(trim.is_dragging());
        trim.reset(5_000);
        assert_eq!(trim.duration_ms(), 5_000);
        assert_eq!(trim.region(), Region::new(0, 5_000));
        assert_eq!(trim.zoom(), Region::new(0, 5_000));
        assert_eq!(trim.cursor_ms(), None);
        assert!(!trim.is_dragging());
        assert_eq!(trim.preview(), PreviewWindow::default());
        assert_eq!(trim.playback_start_ms(), 0);
    }

    #[test]
    fn can_fix_mirrors_peut_fixer_and_image_preview_is_gated_by_playback() {
        let mut trim = MemeTrim::new(20_000);
        assert!(!trim.can_fix(false));
        assert!(!trim.can_fix(true));
        trim.place_cursor(1_000.);
        assert!(trim.can_fix(false));
        assert!(!trim.can_fix(true));
        assert!(trim.image_wanted(false));
        assert!(!trim.image_wanted(true));
    }

    #[test]
    fn clocks_and_track_labels_match_tauri_formatting() {
        assert_eq!(clock(0.), "0:00.000");
        assert_eq!(clock(7_345.), "0:07.345");
        assert_eq!(clock(61_234.), "1:01.234");
        assert_eq!(clock(59_999.6), "1:00.000");
        assert_eq!(clock(-5.), "0:00.000");

        let short = Region::new(0, 4_000);
        assert_eq!(track_label(short, 0.), "0:00.00");
        assert_eq!(track_label(short, 0.5), "0:02.00");
        assert_eq!(track_label(short, 1.), "0:04.00");

        let long = Region::new(0, 14_000);
        assert_eq!(track_label(long, 0.), "0:00.0");
        assert_eq!(track_label(long, 0.5), "0:07.0");
        assert_eq!(track_label(long, 1.), "0:14.0");

        let minutes = Region::new(0, 120_000);
        assert_eq!(track_label(minutes, 0.5), "1:00.0");
        assert_eq!(track_label(minutes, 1.), "2:00.0");
        assert_eq!(track_time(short, 59_999.), "0:60.00");
    }

    #[test]
    fn preview_window_and_region_seconds_expose_the_integration_values() {
        assert_eq!(
            PreviewWindow {
                start_ms: 3_500,
                end_ms: None
            }
            .frame_at_ms(),
            3_500
        );
        assert_eq!(
            PreviewWindow {
                start_ms: 19_000,
                end_ms: Some(20_000)
            }
            .frame_at_ms(),
            19_999
        );
        assert_eq!(
            PreviewWindow {
                start_ms: 0,
                end_ms: Some(0)
            }
            .frame_at_ms(),
            0
        );
        assert_eq!(Region::new(3_500, 6_750).seconds(), (3.5, 6.75));
        assert_eq!(Region::new(3_500, 6_750).len_ms(), 3_250);
    }
}
