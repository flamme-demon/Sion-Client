//! Finds the microphone or the audio output chosen by the user.
//!
//! The identifier given by WebRTC (on Windows, that of the Core Audio endpoint)
//! is supposed to be stable, but it sometimes changes: updated driver, USB
//! headset plugged into another port, Bluetooth device paired again, virtual
//! device created again at startup. Its name is therefore kept too, and the
//! search goes in this order:
//! 1. the same identifier;
//! 2. otherwise the same name, if only one device carries it;
//! 3. otherwise the same name without the number that Windows adds to
//!    duplicates ("Headset (2- HyperX)"), again only if there is a single one.
//!
//! Without a result, the caller keeps the default device.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found {
    /// Same identifier as when it was saved.
    Id(usize),
    /// Changed identifier, found by its name.
    Name(usize),
}

impl Found {
    pub fn index(self) -> usize {
        match self {
            Found::Id(index) | Found::Name(index) => index,
        }
    }
}

/// Position of the saved device (`id`, `name`) in `devices`. An empty
/// identifier means the default device: nothing to look for.
pub fn find<T>(
    devices: &[T],
    id: &str,
    name: &str,
    describe: impl Fn(&T) -> (&str, &str),
) -> Option<Found> {
    if id.is_empty() {
        return None;
    }
    if let Some(index) = devices.iter().position(|d| describe(d).0 == id) {
        return Some(Found::Id(index));
    }
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    let wanted = base_name(name);
    unique(devices, |d| describe(d).1.trim() == name)
        .or_else(|| unique(devices, |d| base_name(describe(d).1) == wanted))
        .map(Found::Name)
}

/// Updates the saved device from the received `(id, name)` list: its new
/// identifier when it is only found by its name, and its current name. Returns
/// true when one of them has changed.
pub fn refresh(listed: &[(String, String)], id: &mut String, name: &mut String) -> bool {
    let Some(found) = find(listed, id, name, |d| (d.0.as_str(), d.1.as_str())) else {
        return false;
    };
    let (listed_id, listed_name) = &listed[found.index()];
    let changed = id != listed_id || name != listed_name;
    if let Found::Name(_) = found {
        log::info!(
            "[Sion][vocal] « {listed_name} » a changé d'identifiant, nouvel identifiant enregistré"
        );
    }
    id.clone_from(listed_id);
    name.clone_from(listed_name);
    changed
}

/// The only device that answers `matches`: two headsets of the same model
/// cannot be told apart by their name, so the default is better than a guess.
fn unique<T>(devices: &[T], matches: impl Fn(&T) -> bool) -> Option<usize> {
    let mut found = devices
        .iter()
        .enumerate()
        .filter(|(_, d)| matches(d))
        .map(|(index, _)| index);
    let first = found.next()?;
    found.next().is_none().then_some(first)
}

/// "Microphone (2- USB Audio)" becomes "microphone (usb audio)": Windows
/// numbers the devices of the same name, and this number follows the order in
/// which they were plugged in, not the device.
fn base_name(name: &str) -> String {
    let name = name.trim().to_lowercase();
    let mut out = String::with_capacity(name.len());
    let mut rest = name.as_str();
    loop {
        rest = without_duplicate_number(rest);
        match rest.find('(') {
            Some(at) => {
                out.push_str(&rest[..=at]);
                rest = &rest[at + 1..];
            }
            None => {
                out.push_str(rest);
                return out;
            }
        }
    }
}

fn without_duplicate_number(text: &str) -> &str {
    let digits = text.len() - text.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    if digits == 0 {
        return text;
    }
    text[digits..].strip_prefix("- ").unwrap_or(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find_in(devices: &[(&str, &str)], id: &str, name: &str) -> Option<Found> {
        find(devices, id, name, |d| (d.0, d.1))
    }

    #[test]
    fn the_saved_id_wins_even_when_the_name_changed() {
        let devices = [
            ("{0.0.1}.{aaa}", "Microphone (Realtek Audio)"),
            ("{0.0.1}.{bbb}", "Micro du casque (HyperX Cloud)"),
        ];
        assert_eq!(
            find_in(&devices, "{0.0.1}.{bbb}", "Casque (HyperX Cloud II)"),
            Some(Found::Id(1))
        );
    }

    #[test]
    fn a_device_whose_id_changed_is_found_by_its_name() {
        let devices = [
            ("{0.0.1}.{aaa}", "Microphone (Realtek Audio)"),
            ("{0.0.1}.{ccc}", "Micro du casque (HyperX Cloud)"),
        ];
        assert_eq!(
            find_in(&devices, "{0.0.1}.{bbb}", "Micro du casque (HyperX Cloud)"),
            Some(Found::Name(1))
        );
    }

    #[test]
    fn the_windows_duplicate_number_does_not_hide_the_device() {
        let devices = [
            ("{0.0.1}.{aaa}", "Microphone (Realtek Audio)"),
            ("{0.0.1}.{ccc}", "Casque (2- HyperX Cloud)"),
        ];
        assert_eq!(
            find_in(&devices, "{0.0.1}.{bbb}", "Casque (HyperX Cloud)"),
            Some(Found::Name(1))
        );
        let devices = [("{0.0.1}.{ddd}", "Casque (HyperX Cloud)")];
        assert_eq!(
            find_in(&devices, "{0.0.1}.{bbb}", "Casque (3- HyperX Cloud)"),
            Some(Found::Name(0))
        );
    }

    #[test]
    fn two_headsets_of_the_same_model_are_not_guessed() {
        // The exact name still tells the two headsets apart...
        let devices = [
            ("{0.0.1}.{ddd}", "Casque (HyperX Cloud)"),
            ("{0.0.1}.{eee}", "Casque (2- HyperX Cloud)"),
        ];
        assert_eq!(
            find_in(&devices, "{0.0.1}.{bbb}", "Casque (2- HyperX Cloud)"),
            Some(Found::Name(1))
        );
        // ... but without an exact number, no random choice.
        assert_eq!(
            find_in(&devices, "{0.0.1}.{bbb}", "Casque (3- HyperX Cloud)"),
            None
        );
        let twins = [("a", "USB Audio"), ("b", "USB Audio")];
        assert_eq!(find_in(&twins, "c", "USB Audio"), None);
    }

    #[test]
    fn the_default_device_and_unknown_devices_are_not_searched() {
        let devices = [("{0.0.1}.{aaa}", "Microphone (Realtek Audio)")];
        assert_eq!(find_in(&devices, "", "Microphone (Realtek Audio)"), None);
        assert_eq!(find_in(&devices, "{0.0.1}.{bbb}", ""), None);
        assert_eq!(find_in(&devices, "{0.0.1}.{bbb}", "Casque Bluetooth"), None);
    }

    #[test]
    fn refresh_records_the_new_id_and_the_current_name() {
        let listed = |pairs: &[(&str, &str)]| -> Vec<(String, String)> {
            pairs
                .iter()
                .map(|(i, n)| (i.to_string(), n.to_string()))
                .collect()
        };
        // Choice made before names were saved: the name is completed.
        let (mut id, mut name) = ("{bbb}".to_owned(), String::new());
        assert!(refresh(
            &listed(&[("{bbb}", "Casque (HyperX)")]),
            &mut id,
            &mut name
        ));
        assert_eq!((id.as_str(), name.as_str()), ("{bbb}", "Casque (HyperX)"));
        // Identifier changed at restart: the new one is saved.
        assert!(refresh(
            &listed(&[("{ccc}", "Casque (2- HyperX)")]),
            &mut id,
            &mut name
        ));
        assert_eq!(
            (id.as_str(), name.as_str()),
            ("{ccc}", "Casque (2- HyperX)")
        );
        // Nothing new: nothing to save.
        assert!(!refresh(
            &listed(&[("{ccc}", "Casque (2- HyperX)")]),
            &mut id,
            &mut name
        ));
        // Headset unplugged: the choice is kept for its return.
        assert!(!refresh(
            &listed(&[("{aaa}", "Realtek")]),
            &mut id,
            &mut name
        ));
        assert_eq!(id, "{ccc}");
        // Default: nothing is attached.
        let (mut id, mut name) = (String::new(), String::new());
        assert!(!refresh(
            &listed(&[("{aaa}", "Realtek")]),
            &mut id,
            &mut name
        ));
        assert!(name.is_empty());
    }

    #[test]
    fn duplicate_numbers_are_removed_only_where_windows_puts_them() {
        assert_eq!(
            base_name(" Casque (2- HyperX Cloud) "),
            "casque (hyperx cloud)"
        );
        assert_eq!(base_name("12- USB Audio Device"), "usb audio device");
        assert_eq!(
            base_name("Haut-parleurs (Realtek(R) Audio)"),
            "haut-parleurs (realtek(r) audio)"
        );
        assert_eq!(base_name("Line 2- In"), "line 2- in");
        assert_eq!(
            base_name("Focusrite 2i2 (2nd gen)"),
            "focusrite 2i2 (2nd gen)"
        );
    }
}
