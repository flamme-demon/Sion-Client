//! Desktop geometry and movement rules ported from useLayoutStore.ts.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const ZONES: [&str; 4] = ["left", "right", "top", "bottom"];
/// Largeur sous laquelle Tauri replie le menu en rail et superpose les
/// colonnes latérales (`useFenetreEtroite.ts:11`, `Sidebar.tsx:114`).
pub const NARROW_WIDTH: f32 = 1100.;
/// Gouttière d'une zone de modules (`--sion-bulle-ecart`, `src/index.css:589`).
pub const PANEL_GAP: f32 = 12.;
/// Plancher d'une carte en colonne (`grid-auto-rows: minmax(180px, 1fr)`).
pub const PANEL_MIN_COLUMN: f32 = 180.;
/// Plancher d'une carte en rangée (`grid-auto-columns: minmax(300px, 1fr)`).
pub const PANEL_MIN_ROW: f32 = 300.;
pub const PANELS: [&str; 6] = [
    "members",
    "soundboard",
    "memeboard",
    "transcription",
    "pins",
    "threads",
];

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SidebarMode {
    #[default]
    Full,
    Rail,
    Hidden,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Background {
    pub path: String,
    pub opacity: f32,
    pub mode: String,
    pub anchor: String,
}
impl Default for Background {
    fn default() -> Self {
        Self {
            path: String::new(),
            opacity: 0.45,
            mode: "veil".into(),
            anchor: "mc".into(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct DesktopLayout {
    pub sidebar_mode: SidebarMode,
    pub sidebar_side: String,
    pub sidebar_width: f32,
    pub navigation_position: String,
    pub zone_sizes: BTreeMap<String, f32>,
    pub backgrounds: BTreeMap<String, Background>,
    pub share_height_vh: f32,
    pub share_floating: bool,
    pub share_rect: [f32; 4],
    /// Partager la position de ma souris sur les partages que je regarde.
    #[serde(default = "vrai")]
    pub share_cursor: bool,
    /// Tous les partages côte à côte (vrai) ou un seul à la fois avec
    /// précédent / suivant (faux).
    #[serde(default = "vrai")]
    pub share_mosaic: bool,
    /// Dernière géométrie de l'incrustation système : coin haut-gauche, taille
    /// « normale » et état agrandi. Restaurée à l'ouverture, comme le
    /// `pip-state.json` de Tauri.
    #[serde(default)]
    pub pip_origin: Option<[f32; 2]>,
    #[serde(default)]
    pub pip_size: Option<[f32; 2]>,
    #[serde(default)]
    pub pip_large: bool,
}
impl Default for DesktopLayout {
    fn default() -> Self {
        Self {
            sidebar_mode: SidebarMode::Full,
            sidebar_side: "left".into(),
            sidebar_width: 260.,
            navigation_position: "bottom".into(),
            zone_sizes: BTreeMap::from([
                ("left".into(), 360.),
                ("right".into(), 360.),
                ("top".into(), 280.),
                ("bottom".into(), 280.),
            ]),
            backgrounds: BTreeMap::new(),
            share_height_vh: 50.,
            share_floating: false,
            share_rect: [-1., -1., 440., 300.],
            share_cursor: true,
            share_mosaic: true,
            pip_origin: None,
            pip_size: None,
            pip_large: false,
        }
    }
}
fn vrai() -> bool {
    true
}
fn bound(value: f32, min: f32, max: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        fallback
    }
}
impl DesktopLayout {
    pub fn normalize(&mut self) {
        if self.sidebar_side != "right" {
            self.sidebar_side = "left".into();
        }
        if !ZONES.contains(&self.navigation_position.as_str()) {
            self.navigation_position = "bottom".into();
        }
        self.sidebar_width = bound(self.sidebar_width, 200., 400., 260.);
        for zone in ZONES {
            let value = self
                .zone_sizes
                .get(zone)
                .copied()
                .unwrap_or(if horizontal(zone) { 280. } else { 360. });
            self.set_size(zone, value);
        }
        self.zone_sizes
            .retain(|zone, _| ZONES.contains(&zone.as_str()));
        self.share_height_vh = bound(self.share_height_vh, 8., 85., 50.);
        self.share_rect[0] = if self.share_rect[0].is_finite() {
            self.share_rect[0]
        } else {
            -1.
        };
        self.share_rect[1] = if self.share_rect[1].is_finite() {
            self.share_rect[1]
        } else {
            -1.
        };
        self.share_rect[2] = bound(self.share_rect[2], 260., 7680., 440.);
        self.share_rect[3] = bound(self.share_rect[3], 160., 4320., 300.);
        self.backgrounds.retain(|scope, cfg| {
            (PANELS.contains(&scope.as_str()) || matches!(scope.as_str(), "chat" | "channels"))
                && !cfg.path.is_empty()
        });
        for cfg in self.backgrounds.values_mut() {
            cfg.opacity = bound(cfg.opacity, 0., 1., 0.45);
            if cfg.mode != "blur" {
                cfg.mode = "veil".into();
            }
            if !["tl", "tc", "tr", "ml", "mc", "mr", "bl", "bc", "br"]
                .contains(&cfg.anchor.as_str())
            {
                cfg.anchor = "mc".into();
            }
        }
    }
    pub fn cycle_sidebar(&mut self) {
        self.sidebar_mode = match self.sidebar_mode {
            SidebarMode::Full => SidebarMode::Rail,
            SidebarMode::Rail => SidebarMode::Hidden,
            SidebarMode::Hidden => SidebarMode::Full,
        };
    }
    pub fn resize_sidebar(&mut self, raw: f32) {
        if !raw.is_finite() {
            return;
        }
        match self.sidebar_mode {
            SidebarMode::Hidden => {}
            SidebarMode::Full if raw < 160. => self.sidebar_mode = SidebarMode::Rail,
            SidebarMode::Full => self.sidebar_width = raw.clamp(200., 400.),
            SidebarMode::Rail if raw >= 190. => {
                self.sidebar_mode = SidebarMode::Full;
                self.sidebar_width = raw.clamp(200., 400.);
            }
            _ => {}
        }
    }
    pub fn size(&self, zone: &str) -> f32 {
        self.zone_sizes
            .get(zone)
            .copied()
            .unwrap_or(if horizontal(zone) { 280. } else { 360. })
    }
    pub fn set_size(&mut self, zone: &str, value: f32) {
        if ZONES.contains(&zone) {
            self.zone_sizes.insert(
                zone.into(),
                if horizontal(zone) {
                    bound(value, 100., 520., 280.)
                } else {
                    bound(value, 300., 520., 360.)
                },
            );
        }
    }
}
/// Taille par défaut d'une zone, celle du double-clic sur sa poignée
/// (`ResizeHandle.tsx:136` / `PANNEAU_DEFAULT_WIDTH`, `PANNEAUX_BAS_DEFAULT_HEIGHT`).
pub fn default_size(zone: &str) -> f32 {
    if horizontal(zone) {
        280.
    } else {
        360.
    }
}
pub fn horizontal(zone: &str) -> bool {
    matches!(zone, "top" | "bottom")
}

/// Keep the floating share reachable after a resize or a monitor change.
pub fn share_rect(mut rect: [f32; 4], width: f32, height: f32) -> [f32; 4] {
    let width = width.max(1.);
    let height = height.max(1.);
    rect[2] = bound(rect[2], 260f32.min(width), width, 440f32.min(width));
    rect[3] = bound(rect[3], 160f32.min(height), height, 300f32.min(height));
    rect[0] = if rect[0] < 0. {
        (width - rect[2] - 24.).max(0.)
    } else {
        bound(rect[0], 0., width - rect[2], 0.)
    };
    rect[1] = if rect[1] < 0. {
        24f32.min(height - rect[3])
    } else {
        bound(rect[1], 0., height - rect[3], 0.)
    };
    rect
}
pub fn place(
    panels: &mut Vec<String>,
    positions: &mut BTreeMap<String, String>,
    id: &str,
    zone: &str,
    before: Option<&str>,
) {
    if !panels.iter().any(|panel| panel == id) || !ZONES.contains(&zone) || before == Some(id) {
        return;
    }
    panels.retain(|panel| panel != id);
    let index = before
        .and_then(|next| panels.iter().position(|panel| panel == next))
        .unwrap_or(panels.len());
    panels.insert(index, id.into());
    positions.insert(id.into(), zone.into());
}

/// Position qu'occupera `id` dans sa zone après un dépôt devant `before` :
/// nombre de cartes de la zone et index du module, une fois le déplacement
/// fait. Sert à peindre l'aperçu à la taille finale du module au lieu de
/// celle de la zone (Tauri mesure le miroir, `PanneauLateral.tsx:144-148`).
pub fn placement_position(order: &[String], id: &str, before: Option<&str>) -> (usize, usize) {
    let others: Vec<&String> = order.iter().filter(|other| other.as_str() != id).collect();
    let index = before
        .filter(|next| *next != id)
        .and_then(|next| others.iter().position(|other| other.as_str() == next))
        .unwrap_or(others.len());
    (others.len() + 1, index)
}

/// Rectangle final d'un module déposé : la zone partage sa longueur en parts
/// égales (`flex_1`), gouttière de 12 px et plancher de 180 px en colonne,
/// 300 px en rangée. `count` et `index` viennent de `placement_position`.
pub fn placement_rect(area: [f32; 4], horizontal: bool, count: usize, index: usize) -> [f32; 4] {
    let [x, y, width, height] = area;
    let count = count.max(1);
    let index = index.min(count - 1);
    let (start, extent, floor) = if horizontal {
        (x, width, PANEL_MIN_ROW)
    } else {
        (y, height, PANEL_MIN_COLUMN)
    };
    let slot = ((extent - PANEL_GAP * (count as f32 - 1.)) / count as f32).max(floor);
    let offset = index as f32 * (slot + PANEL_GAP);
    if horizontal {
        [start + offset, y, slot, height]
    } else {
        [x, start + offset, width, slot]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn floating_share_stays_reachable_after_monitor_changes() {
        assert_eq!(
            share_rect([1900., 1000., 440., 300.], 800., 600.),
            [360., 300., 440., 300.]
        );
        assert_eq!(
            share_rect([0., 0., 100., 20.], 800., 600.),
            [0., 0., 260., 160.]
        );
        assert_eq!(
            share_rect([0., 0., 440., 300.], 200., 120.),
            [0., 0., 200., 120.]
        );
    }
    #[test]
    fn sidebar_has_the_same_hysteresis_and_three_modes_as_tauri() {
        let mut layout = DesktopLayout::default();
        layout.resize_sidebar(159.);
        assert_eq!(layout.sidebar_mode, SidebarMode::Rail);
        layout.resize_sidebar(189.);
        assert_eq!(layout.sidebar_mode, SidebarMode::Rail);
        layout.resize_sidebar(190.);
        assert_eq!(layout.sidebar_mode, SidebarMode::Full);
        assert_eq!(layout.sidebar_width, 200.);
        for mode in [SidebarMode::Rail, SidebarMode::Hidden, SidebarMode::Full] {
            layout.cycle_sidebar();
            assert_eq!(layout.sidebar_mode, mode);
        }
    }
    #[test]
    fn moving_only_changes_the_requested_panel_and_keeps_order() {
        let mut panels = vec!["members".into(), "soundboard".into(), "pins".into()];
        let mut positions = BTreeMap::new();
        place(
            &mut panels,
            &mut positions,
            "pins",
            "bottom",
            Some("soundboard"),
        );
        assert_eq!(panels, vec!["members", "pins", "soundboard"]);
        assert_eq!(positions["pins"], "bottom");
        let previous = panels.clone();
        place(&mut panels, &mut positions, "pins", "left", Some("pins"));
        assert_eq!(panels, previous);
        assert_eq!(positions["pins"], "bottom");
    }
    #[test]
    fn four_zone_sizes_are_independent_and_bounded() {
        let mut layout = DesktopLayout::default();
        layout.set_size("top", 120.);
        layout.set_size("left", 510.);
        assert_eq!(layout.size("top"), 120.);
        assert_eq!(layout.size("bottom"), 280.);
        assert_eq!(layout.size("left"), 510.);
        assert_eq!(layout.size("right"), 360.);
        layout.set_size("bottom", f32::NAN);
        assert_eq!(layout.size("bottom"), 280.);
    }
    #[test]
    fn a_dropped_module_preview_is_the_size_of_its_final_slot() {
        // Colonne de 800 px avec deux cartes : 394 px chacune (gouttière 12).
        let column = [1138., 0., 358., 800.];
        assert_eq!(placement_rect(column, false, 2, 0), [1138., 0., 358., 394.]);
        assert_eq!(placement_rect(column, false, 2, 1), [1138., 406., 358., 394.]);
        // Rangée de 1138 px avec trois cartes : 371.33 px chacune.
        let row = [0., 0., 1138., 280.];
        let slot = placement_rect(row, true, 3, 1);
        assert_eq!(slot[0], 383.33334);
        assert!((slot[2] - 371.33334).abs() < 0.01, "{slot:?}");
        // Une carte seule occupe la zone entière.
        assert_eq!(placement_rect(column, false, 1, 0), column);
        // Cinq cartes dans 800 px dépassent la zone : plancher de 180 px.
        assert_eq!(placement_rect(column, false, 5, 4)[3], 180.);
        assert_eq!(placement_rect(column, false, 5, 4)[1], 768.);
    }
    #[test]
    fn the_preview_slot_index_follows_the_drop_target() {
        let order = vec!["members".to_owned(), "soundboard".to_owned(), "pins".to_owned()];
        assert_eq!(placement_position(&order, "pins", Some("soundboard")), (3, 1));
        assert_eq!(placement_position(&order, "pins", None), (3, 2));
        assert_eq!(placement_position(&order, "transcription", Some("members")), (4, 0));
        // Déposer sur soi-même ne change ni le nombre ni la place.
        assert_eq!(placement_position(&order, "members", Some("members")), (3, 2));
    }
}
