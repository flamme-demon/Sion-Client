//! Retrouver le micro ou la sortie audio choisis par l'utilisateur.
//!
//! L'identifiant que donne WebRTC (sous Windows, celui du point de
//! terminaison Core Audio) est censé être stable, mais il change parfois :
//! pilote mis à jour, casque USB branché sur un autre port, appareil
//! Bluetooth réappairé, périphérique virtuel recréé au démarrage. On garde
//! donc aussi son nom, et on cherche dans cet ordre :
//! 1. le même identifiant ;
//! 2. sinon le même nom, s'il n'y a qu'un périphérique qui le porte ;
//! 3. sinon le même nom sans le numéro que Windows ajoute aux doublons
//!    (« Casque (2- HyperX) »), là encore s'il n'y en a qu'un.
//!
//! Sans résultat, l'appelant garde le périphérique par défaut.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found {
    /// Même identifiant qu'à l'enregistrement.
    Id(usize),
    /// Identifiant changé, retrouvé par son nom.
    Name(usize),
}

impl Found {
    pub fn index(self) -> usize {
        match self {
            Found::Id(index) | Found::Name(index) => index,
        }
    }
}

/// Position du périphérique enregistré (`id`, `name`) dans `devices`.
/// Un identifiant vide désigne le périphérique par défaut : rien à chercher.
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

/// Tient à jour le périphérique enregistré d'après la liste `(id, nom)` reçue :
/// son nouvel identifiant s'il n'est retrouvé que par son nom, et son nom
/// actuel. Renvoie vrai si l'un des deux a changé.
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

/// Seul périphérique qui répond à `matches` : deux casques du même modèle
/// sont indiscernables par leur nom, mieux vaut alors le défaut qu'un pari.
fn unique<T>(devices: &[T], matches: impl Fn(&T) -> bool) -> Option<usize> {
    let mut found = devices
        .iter()
        .enumerate()
        .filter(|(_, d)| matches(d))
        .map(|(index, _)| index);
    let first = found.next()?;
    found.next().is_none().then_some(first)
}

/// « Microphone (2- USB Audio) » devient « microphone (usb audio) » : Windows
/// numérote les périphériques de même nom, et ce numéro suit l'ordre de
/// branchement, pas le périphérique.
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
        // Le nom exact départage encore les deux casques...
        let devices = [
            ("{0.0.1}.{ddd}", "Casque (HyperX Cloud)"),
            ("{0.0.1}.{eee}", "Casque (2- HyperX Cloud)"),
        ];
        assert_eq!(
            find_in(&devices, "{0.0.1}.{bbb}", "Casque (2- HyperX Cloud)"),
            Some(Found::Name(1))
        );
        // ... mais sans numéro exact, on ne choisit pas au hasard.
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
        // Choix fait avant l'enregistrement du nom : le nom est complété.
        let (mut id, mut name) = ("{bbb}".to_owned(), String::new());
        assert!(refresh(
            &listed(&[("{bbb}", "Casque (HyperX)")]),
            &mut id,
            &mut name
        ));
        assert_eq!((id.as_str(), name.as_str()), ("{bbb}", "Casque (HyperX)"));
        // Identifiant changé au redémarrage : le nouveau est enregistré.
        assert!(refresh(
            &listed(&[("{ccc}", "Casque (2- HyperX)")]),
            &mut id,
            &mut name
        ));
        assert_eq!(
            (id.as_str(), name.as_str()),
            ("{ccc}", "Casque (2- HyperX)")
        );
        // Rien de neuf : rien à enregistrer.
        assert!(!refresh(
            &listed(&[("{ccc}", "Casque (2- HyperX)")]),
            &mut id,
            &mut name
        ));
        // Casque débranché : le choix est gardé pour son retour.
        assert!(!refresh(
            &listed(&[("{aaa}", "Realtek")]),
            &mut id,
            &mut name
        ));
        assert_eq!(id, "{ccc}");
        // Défaut : rien n'est rattaché.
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
