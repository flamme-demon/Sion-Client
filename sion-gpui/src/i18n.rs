//! Shared Sion FR/EN catalogs, without a browser or a network request.
use serde_json::Value;
use std::sync::{
    LazyLock,
    atomic::{AtomicBool, Ordering},
};

static ENGLISH: AtomicBool = AtomicBool::new(false);
static FR: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../public/locales/fr/translation.json"))
        .expect("catalogue français Sion")
});
static EN: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../public/locales/en/translation.json"))
        .expect("catalogue anglais Sion")
});
static NATIVE_FR: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../assets/locales/fr.json"))
        .expect("compléments français GPUI")
});
static NATIVE_EN: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../assets/locales/en.json"))
        .expect("compléments anglais GPUI")
});

pub fn resolve(preference: &str, system: &str) -> &'static str {
    let requested = if preference.is_empty() {
        system
    } else {
        preference
    };
    match requested
        .split(['-', '_', '.', ':'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "en" => "en",
        _ => "fr",
    }
}

pub fn apply(preference: &str) {
    let system = sys_locale::get_locale().unwrap_or_default();
    let language = resolve(preference, &system);
    ENGLISH.store(language == "en", Ordering::Release);
    gpui_component::set_locale(language);
}

fn value<'a>(catalog: &'a Value, key: &str) -> Option<&'a str> {
    key.split('.')
        .try_fold(catalog, |value, part| value.get(part))
        .and_then(Value::as_str)
}

pub fn in_language<'a>(language: &str, key: &'a str) -> &'a str {
    let catalog: &'static Value = if language == "en" { &EN } else { &FR };
    let native: &'static Value = if language == "en" {
        &NATIVE_EN
    } else {
        &NATIVE_FR
    };
    value(catalog, key)
        .or_else(|| value(native, key))
        .or_else(|| value(&FR, key))
        .or_else(|| value(&NATIVE_FR, key))
        .unwrap_or(key)
}

pub fn language() -> &'static str {
    if ENGLISH.load(Ordering::Acquire) {
        "en"
    } else {
        "fr"
    }
}

pub fn t(key: &str) -> &str {
    in_language(language(), key)
}

pub fn args(key: &str, values: &[(&str, String)]) -> String {
    args_in(language(), key, values)
}

/// Same resolution as `args`, in the requested language: the pure rendering
/// functions (dates, summaries) can be tested in French and English without a
/// global state.
pub fn args_in(language: &str, key: &str, values: &[(&str, String)]) -> String {
    format_in(language, key, values)
}

fn format_in(language: &str, key: &str, values: &[(&str, String)]) -> String {
    let count = values.iter().find(|(key, _)| *key == "count");
    let plural = count.map(|(_, count)| {
        let one = count == "1" || (language == "fr" && count == "0");
        format!("{key}_{}", if one { "one" } else { "other" })
    });
    let key = plural
        .as_deref()
        .filter(|key| value(&FR, key).or_else(|| value(&NATIVE_FR, key)).is_some())
        .unwrap_or(key);
    interpolate(in_language(language, key), values)
}

fn interpolate(template: &str, values: &[(&str, String)]) -> String {
    let mut output = String::new();
    let mut remaining = template;
    while let Some(start) = remaining.find("{{") {
        output.push_str(&remaining[..start]);
        let Some(end) = remaining[start + 2..].find("}}") else {
            output.push_str(&remaining[start..]);
            return output;
        };
        let token = remaining[start + 2..start + 2 + end].trim();
        let original = &remaining[start..start + end + 4];
        output.push_str(
            values
                .iter()
                .find(|(key, _)| *key == token)
                .map(|(_, value)| value.as_str())
                .unwrap_or(original),
        );
        remaining = &remaining[start + end + 4..];
    }
    output.push_str(remaining);
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explicit_choice_wins_over_system_and_unsupported_locales_fall_back_to_french() {
        assert_eq!(resolve("en", "fr_FR.UTF-8"), "en");
        assert_eq!(resolve("fr", "en_GB"), "fr");
        assert_eq!(resolve("", "en_US.UTF-8"), "en");
        assert_eq!(resolve("", "fr-CA"), "fr");
        assert_eq!(resolve("", "de_DE.UTF-8"), "fr");
        assert_eq!(in_language("en", "settings.title"), "Settings");
        assert_eq!(in_language("fr", "settings.title"), "Paramètres");
    }
    #[test]
    fn a_channel_name_is_inserted_as_data_and_never_interpolated_again() {
        assert_eq!(
            interpolate(
                "Message #{{channel}} · {{count}}",
                &[("channel", "{{count}}".into()), ("count", "2".into())]
            ),
            "Message #{{count}} · 2"
        );
    }

    #[test]
    fn shared_and_native_counts_follow_the_selected_language() {
        assert_eq!(
            format_in("en", "members.count", &[("count", "0".into())]),
            "0 members"
        );
        assert_eq!(
            format_in("fr", "gpui.days", &[("count", "0".into())]),
            "0 jour"
        );
        assert_eq!(
            format_in("en", "gpui.days", &[("count", "1".into())]),
            "1 day"
        );
        assert_eq!(
            format_in("en", "gpui.days", &[("count", "2".into())]),
            "2 days"
        );
        assert_eq!(
            interpolate(
                "{{ name }} / {{missing}}",
                &[("name", "{{missing}}".into())]
            ),
            "{{missing}} / {{missing}}"
        );
    }
}
