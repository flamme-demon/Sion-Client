use collections::HashMap;

#[derive(Debug, Hash, PartialEq, Eq)]
pub(crate) enum SerialKind {
    DataDevice,
    InputMethod,
    MouseEnter,
    MousePress,
    KeyPress,
}

#[derive(Debug)]
struct SerialData {
    serial: u32,
}

impl SerialData {
    fn new(value: u32) -> Self {
        Self { serial: value }
    }
}

#[derive(Debug)]
/// Helper for tracking of different serial kinds.
pub(crate) struct SerialTracker {
    serials: HashMap<SerialKind, SerialData>,
}

impl SerialTracker {
    pub fn new() -> Self {
        Self {
            serials: HashMap::default(),
        }
    }

    pub fn update(&mut self, kind: SerialKind, value: u32) {
        self.serials.insert(kind, SerialData::new(value));
    }

    /// Returns the latest tracked serial of the provided [`SerialKind`]
    ///
    /// Will return 0 if not tracked.
    pub fn get(&self, kind: SerialKind) -> u32 {
        self.serials
            .get(&kind)
            .map(|serial_data| serial_data.serial)
            .unwrap_or(0)
    }

    /// Série la plus récente, tous types d'entrée confondus.
    ///
    /// `wl_data_device.set_selection` exige la série de l'événement qui a
    /// déclenché la copie : un clic dans un menu n'en produit aucune côté
    /// clavier, et la série 0 (ou une série clavier vieille de plusieurs
    /// minutes) est refusée par le compositeur — le presse-papiers reste
    /// alors vide. Les séries d'un siège sont croissantes, le maximum est
    /// donc la plus récente.
    pub fn latest(&self) -> u32 {
        self.serials
            .values()
            .map(|serial_data| serial_data.serial)
            .max()
            .unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::{SerialKind, SerialTracker};

    #[test]
    fn la_serie_la_plus_recente_couvre_la_souris() {
        let mut tracker = SerialTracker::new();
        assert_eq!(tracker.latest(), 0);
        tracker.update(SerialKind::KeyPress, 12);
        tracker.update(SerialKind::MousePress, 15);
        assert_eq!(tracker.latest(), 15);
        tracker.update(SerialKind::KeyPress, 16);
        assert_eq!(tracker.latest(), 16);
    }
}
