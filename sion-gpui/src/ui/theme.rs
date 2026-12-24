use super::*;
use material_colors::{color::Rgb, hct::Hct, scheme::variant::SchemeTonalSpot};

#[derive(Clone, Copy)]
pub(super) struct Palette {
    pub background: Hsla,
    pub lowest: Hsla,
    pub surface: Hsla,
    pub card: Hsla,
    pub high: Hsla,
    pub highest: Hsla,
    pub border: Hsla,
    pub outline: Hsla,
    pub outline_variant: Hsla,
    pub text: Hsla,
    pub muted: Hsla,
    pub accent: Hsla,
    pub on_accent: Hsla,
    pub accent_container: Hsla,
    pub on_accent_container: Hsla,
    pub tertiary: Hsla,
    pub tertiary_container: Hsla,
    pub on_tertiary_container: Hsla,
    pub secondary_container: Hsla,
    pub green: Hsla,
    /// Orange du thème : pastille de reprise vocale (`--color-orange`).
    pub orange: Hsla,
    /// Jaune du thème (`color-yellow`, dark/light/custom) : anneau et pastille
    /// d'un son Soundboard/Memeboard en cours, comme `var(--color-yellow)`
    /// dans `UserAvatar.tsx`.
    pub yellow: Hsla,
    pub error: Hsla,
    pub on_error: Hsla,
    pub error_container: Hsla,
}

pub(super) fn tokens(preferences: &Preferences) -> BTreeMap<String, String> {
    static THEMES: std::sync::LazyLock<BTreeMap<String, BTreeMap<String, String>>> =
        std::sync::LazyLock::new(|| {
            serde_json::from_str(include_str!("../../assets/themes.json")).unwrap()
        });
    let id = if preferences.theme_id == "sion-amoled" {
        "sion-amoled"
    } else if preferences.dark {
        "sion-dark"
    } else {
        "sion-light"
    };
    let mut colors = THEMES[id].clone();
    colors.extend(preferences.theme_tokens.clone());
    if let Some(source) = preferences.accent_custom {
        let scheme =
            SchemeTonalSpot::new(Hct::new(Rgb::from_u32(source)), preferences.dark, Some(0.))
                .scheme;
        for (key, value) in [
            ("primary", scheme.primary()),
            ("on-primary", scheme.on_primary()),
            ("primary-container", scheme.primary_container()),
            ("on-primary-container", scheme.on_primary_container()),
            ("secondary", scheme.secondary()),
            ("on-secondary", scheme.on_secondary()),
            ("secondary-container", scheme.secondary_container()),
            ("on-secondary-container", scheme.on_secondary_container()),
            ("tertiary", scheme.tertiary()),
            ("on-tertiary", scheme.on_tertiary()),
            ("tertiary-container", scheme.tertiary_container()),
            ("on-tertiary-container", scheme.on_tertiary_container()),
        ] {
            colors.insert(
                format!("color-{key}"),
                format!("#{:02x}{:02x}{:02x}", value.red, value.green, value.blue),
            );
        }
    }
    colors
}
pub(super) fn color(value: &str) -> Option<Hsla> {
    let value = value.trim();
    if let Some(hex) = value.strip_prefix('#') {
        return match hex.len() {
            6 => u32::from_str_radix(hex, 16)
                .ok()
                .map(|value| rgb(value).into()),
            8 => u32::from_str_radix(hex, 16)
                .ok()
                .map(|value| rgba(value).into()),
            _ => None,
        };
    }
    if !value.starts_with("rgba(") {
        let parsed = value.parse::<svgtypes::Color>().ok()?;
        return Some(
            gpui::Rgba {
                r: parsed.red as f32 / 255.,
                g: parsed.green as f32 / 255.,
                b: parsed.blue as f32 / 255.,
                a: parsed.alpha as f32 / 255.,
            }
            .into(),
        );
    }
    let components: Vec<f32> = value
        .strip_prefix("rgba(")?
        .strip_suffix(')')?
        .split(',')
        .map(|value| value.trim().parse())
        .collect::<Result<_, _>>()
        .ok()?;
    if components.len() != 4 || components.iter().any(|value| !value.is_finite()) {
        return None;
    }
    Some(
        gpui::Rgba {
            r: components[0] / 255.,
            g: components[1] / 255.,
            b: components[2] / 255.,
            a: components[3].clamp(0., 1.),
        }
        .into(),
    )
}
impl Palette {
    pub(super) fn new(preferences: &Preferences) -> Self {
        let values = tokens(preferences);
        let get = |name: &str| {
            values
                .get(&format!("color-{name}"))
                .and_then(|value| color(value))
                .unwrap_or_else(|| rgb(0x191c20).into())
        };
        Self {
            background: get("surface"),
            lowest: get("surface-container-lowest"),
            surface: get("surface-container-low"),
            card: get("surface-container"),
            high: get("surface-container-high"),
            highest: get("surface-container-highest"),
            border: get("border"),
            outline: get("outline"),
            outline_variant: get("outline-variant"),
            text: get("on-surface"),
            muted: get("on-surface-variant"),
            accent: get("primary"),
            on_accent: get("on-primary"),
            accent_container: get("primary-container"),
            on_accent_container: get("on-primary-container"),
            tertiary: get("tertiary"),
            tertiary_container: get("tertiary-container"),
            on_tertiary_container: get("on-tertiary-container"),
            secondary_container: get("secondary-container"),
            green: get("green"),
            orange: get("orange"),
            yellow: get("yellow"),
            error: get("error"),
            on_error: get("on-error"),
            error_container: get("error-container"),
        }
    }
}
fn sion_highlight_theme() -> Arc<gpui_component::highlighter::HighlightTheme> {
    static THEME: std::sync::OnceLock<Arc<gpui_component::highlighter::HighlightTheme>> =
        std::sync::OnceLock::new();
    THEME
        .get_or_init(|| {
            let mut theme = (*gpui_component::highlighter::HighlightTheme::default_dark()).clone();
            theme.name = "Sion GitHub Dark".into();
            let color = |value| {
                serde_json::from_value(json!({"color": Hsla::from(rgb(value))}))
                    .expect("static syntax color")
            };
            let syntax = &mut theme.style.syntax;
            syntax.keyword = Some(color(0xff7b72));
            syntax.function = Some(color(0xd2a8ff));
            syntax.string = Some(color(0xa5d6ff));
            syntax.number = Some(color(0x79c0ff));
            syntax.boolean = Some(color(0x79c0ff));
            syntax.comment = Some(color(0x8b949e));
            Arc::new(theme)
        })
        .clone()
}

pub(super) fn component_theme(preferences: &Preferences, cx: &mut App) {
    let p = Palette::new(preferences);
    let theme = Theme::global_mut(cx);
    theme.font_family = body_font(preferences);
    theme.font_size = px(preferences.font_size);
    theme.mono_font_family = "Sion Mono".into();
    theme.mono_font_size = px(12.);
    theme.highlight_theme = sion_highlight_theme();
    theme.radius = px(10.);
    theme.radius_lg = px(20.);
    let c = &mut theme.colors;
    // Les champs de saisie (Input) utilisent p.high comme fond (surface-container-high)
    // et p.border comme couleur de bordure. Le texte est en p.muted (gris) pour
    // correspondre au Tauri.
    c.background = p.high;
    c.foreground = p.muted;
    c.primary = p.accent;
    c.primary_foreground = p.on_accent;
    c.primary_hover = Hsla {
        l: (p.accent.l + 0.03).min(1.),
        ..p.accent
    };
    c.primary_active = Hsla {
        l: (p.accent.l - 0.03).max(0.),
        ..p.accent
    };
    c.secondary = p.high;
    c.secondary_foreground = p.text;
    c.border = p.border;
    c.input = p.border;
    c.ring = p.accent;
    c.muted = p.card;
    c.muted_foreground = p.muted;
    c.popover = p.high;
    c.popover_foreground = p.text;
    c.accent = p.high;
    c.accent_foreground = p.accent;
    c.slider_bar = p.accent;
    c.slider_thumb = p.accent;
    // GPUI Kit 0.12 peint le curseur avec `tokens`, que `global_mut` ne
    // réaligne pas sur `colors` : sans ces deux lignes, piste et pastille
    // gardaient les teintes par défaut de la bibliothèque (blanc et noir).
    theme.tokens.slider_bar = p.accent.into();
    theme.tokens.slider_thumb = p.accent.into();
    // `global_mut` ne reconstruit pas non plus le thème de base, que lit le
    // markdown des messages : le code en ligne y gardait la police à chasse
    // fixe par défaut au lieu de Sion Mono (sous Linux DejaVu Sans Mono, sans
    // hauteur de capitales, et son fond se réduisait à une bande sous la
    // ligne de base).
    Theme::sync_base(cx);
    super::code_colors::install(sion_highlight_theme(), cx);
}

#[cfg(test)]
mod tests {
    use super::tokens;
    use crate::config::Preferences;
    #[test]
    fn native_material_accents_match_the_existing_tauri_calculation() {
        let cases: serde_json::Value =
            serde_json::from_str(include_str!("../../assets/accent-fixtures.json")).unwrap();
        for case in cases.as_array().unwrap() {
            let source =
                u32::from_str_radix(case["source"].as_str().unwrap().trim_start_matches('#'), 16)
                    .unwrap();
            let prefs = Preferences {
                dark: case["mode"] == "dark",
                accent_custom: Some(source),
                ..Default::default()
            };
            let actual = tokens(&prefs);
            for (key, value) in case["tokens"].as_object().unwrap() {
                if key != "color-accent" {
                    assert_eq!(
                        &actual[key],
                        value.as_str().unwrap(),
                        "{} {} {key}",
                        case["source"],
                        case["mode"]
                    );
                }
            }
        }
    }
}

pub(super) fn body_font(preferences: &Preferences) -> SharedString {
    let name = preferences
        .theme_tokens
        .get("font-family-sans")
        .and_then(|fonts| fonts.split(',').next())
        .map(|family| family.trim().trim_matches(['\'', '"']))
        .filter(|family| !family.is_empty())
        .unwrap_or("Roboto");
    match name {
        "Roboto" => "Sion Sans".into(),
        "Outfit" => "Sion Heading".into(),
        name => name.to_owned().into(),
    }
}
