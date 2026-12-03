//! Budget d'admission vidéo distant et boîte aux lettres bornée.
//!
//! Ce module ne connaît ni LiveKit ni GPUI : il décide quels flux distants
//! peuvent être reçus, produit la séquence d'abonnement/désabonnement, et
//! comptabilise les trames en attente. `voice.rs` exécute le plan ; l'UI lit
//! `StreamInfo`.
//!
//! ## Budget
//!
//! `REMOTE_BUDGET_BYTES` est une **estimation de travail conservatrice**, pas
//! une mesure de RSS ni de VRAM. Chaque flux admis est compté trois fois sa
//! trame cible en BGRA (`w * h * 4`) : dernière image décodée + conversion CPU
//! en attente + copie prête pour le rendu/GPU. Les transitions sont incluses :
//! un flux n'est jamais considéré libéré avant l'arrêt de sa pompe et le
//! retrait de son image en attente, si bien qu'une promotion peut brièvement
//! chevaucher l'ancien flux. Le budget ne prétend pas couvrir les allocations
//! internes de libwebrtc ni la VRAM du compositeur.
//!
//! Cibles : caméra distante 640×360 (qualité Medium Tauri), partage en
//! vignette 1920×1080, partage focalisé 2560×1440. Le focus est toujours admis
//! dans le budget normal (il évince le reste au besoin), jamais comme une
//! exception illimitée.
//!
//! La boîte aux lettres garde au plus une trame par clé. Son plafond d'octets
//! utilise la taille réelle de la trame (`w * h * 4`, stride compris par
//! `RenderImage`), séparé entre distant et voie locale publiée : la caméra
//! locale n'est jamais suspendue par le budget distant.
use std::collections::HashMap;

/// Part du budget de travail vidéo distant : 192 Mio estimés.
pub const REMOTE_BUDGET_BYTES: u64 = 192 * 1024 * 1024;
/// Plafond des trames distantes en attente (une par clé).
pub const REMOTE_MAILBOX_BUDGET: u64 = 96 * 1024 * 1024;
/// Plafond des trames de la voie locale publiée (aperçu public).
pub const LOCAL_MAILBOX_BUDGET: u64 = 16 * 1024 * 1024;
/// Une trame individuelle absurde (écran 16K) est refusée avant comptage.
pub const MAX_FRAME_BYTES: u64 = 64 * 1024 * 1024;

pub const CAMERA_FRAME: (u32, u32) = (640, 360);
pub const SCREEN_VIGNETTE: (u32, u32) = (1920, 1080);
pub const SCREEN_FOCUS: (u32, u32) = (2560, 1440);

/// Coût d'une trame cible : trois copies BGRA (décodée, conversion, attente).
pub fn frame_cost(width: u32, height: u32) -> u64 {
    u64::from(width) * u64::from(height) * 4 * 3
}

/// Entrée du catalogue publiée à l'UI. `receiving` est faux pour un flux
/// publié mais suspendu par le budget.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StreamInfo {
    pub key: String,
    pub camera: bool,
    pub receiving: bool,
}

/// Commande d'abonnement produite par le plan et exécutée par `voice.rs`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SubscriptionCommand {
    Subscribe { key: String, focus: bool },
    Unsubscribe { key: String },
}

#[derive(Clone, Debug)]
struct Entry {
    key: String,
    camera: bool,
    seq: u64,
}

/// Admission des flux distants. Le catalogue est indépendant des premières
/// images : il est rempli par `TrackPublished`/`Connected`/`Reconnected`, et
/// `receiving` ne reflète que l'admission.
#[derive(Clone, Debug)]
pub struct VideoAdmission {
    entries: Vec<Entry>,
    focus: Option<String>,
    visible: Option<Vec<String>>,
    admitted: Vec<String>,
    next_seq: u64,
    budget: u64,
}

impl Default for VideoAdmission {
    fn default() -> Self {
        Self::with_budget(REMOTE_BUDGET_BYTES)
    }
}

impl VideoAdmission {
    pub fn with_budget(budget: u64) -> Self {
        Self {
            entries: Vec::new(),
            focus: None,
            visible: None,
            admitted: Vec::new(),
            next_seq: 0,
            budget,
        }
    }

    /// Ajoute ou met à jour un flux. Rend vrai si le catalogue change.
    pub fn add_stream(&mut self, key: &str, camera: bool) -> bool {
        if let Some(entry) = self
            .entries
            .iter_mut()
            .find(|entry| entry.key.as_str() == key)
        {
            if entry.camera == camera {
                return false;
            }
            entry.camera = camera;
        } else {
            let seq = self.next_seq;
            self.next_seq += 1;
            self.entries.push(Entry {
                key: key.to_owned(),
                camera,
                seq,
            });
        }
        self.recompute();
        true
    }

    /// Retire un flux (fin réelle, mute caméra, départ). Rend vrai s'il
    /// existait.
    pub fn remove_stream(&mut self, key: &str) -> bool {
        let before = self.entries.len();
        self.entries.retain(|entry| entry.key.as_str() != key);
        if self.entries.len() == before {
            return false;
        }
        self.recompute();
        true
    }

    /// Remplace le catalogue (reconnexion) : les clés déjà connues gardent
    /// leur rang d'arrivée, les nouvelles prennent la suite.
    pub fn replace_catalog<I>(&mut self, streams: I) -> bool
    where
        I: IntoIterator<Item = (String, bool)>,
    {
        let incoming: Vec<(String, bool)> = streams.into_iter().collect();
        let mut next: Vec<Entry> = Vec::with_capacity(incoming.len());
        for entry in &self.entries {
            if let Some((_, camera)) = incoming.iter().find(|(key, _)| key == &entry.key) {
                next.push(Entry {
                    key: entry.key.clone(),
                    camera: *camera,
                    seq: entry.seq,
                });
            }
        }
        for (key, camera) in incoming {
            if next.iter().any(|entry| entry.key == key) {
                continue;
            }
            let seq = self.next_seq;
            self.next_seq += 1;
            next.push(Entry { key, camera, seq });
        }
        let changed = next.len() != self.entries.len()
            || next.iter().any(|entry| {
                !self
                    .entries
                    .iter()
                    .any(|old| old.key == entry.key && old.camera == entry.camera)
            });
        self.entries = next;
        self.recompute();
        changed
    }

    /// Met à jour focus et demande visible. `None` = tous les flux éligibles
    /// visibles ; `Some(vide)` = aucune demande visible. Rend vrai si la vue
    /// ou l'admission change (canonisation incluse pour ne pas redéclencher au
    /// rendu).
    pub fn set_view(&mut self, focus: Option<&str>, visible: Option<&[String]>) -> bool {
        let focus = focus
            .map(str::trim)
            .filter(|key| !key.is_empty())
            .map(str::to_owned);
        let visible = visible.map(|keys| {
            let mut keys: Vec<String> = keys
                .iter()
                .map(|key| key.trim().to_owned())
                .filter(|key| !key.is_empty())
                .collect();
            keys.sort();
            keys.dedup();
            keys
        });
        if self.focus == focus && self.visible == visible {
            return false;
        }
        self.focus = focus;
        self.visible = visible;
        self.recompute();
        true
    }

    pub fn is_listed(&self, key: &str) -> bool {
        self.entries.iter().any(|entry| entry.key.as_str() == key)
    }

    pub fn is_admitted(&self, key: &str) -> bool {
        self.admitted
            .iter()
            .any(|admitted| admitted.as_str() == key)
    }

    pub fn focus_key(&self) -> Option<&str> {
        self.focus.as_deref()
    }

    #[cfg(test)]
    pub fn admitted_keys(&self) -> &[String] {
        &self.admitted
    }

    /// Fin d'appel : ni catalogue, ni vue, ni file ne survivent.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.admitted.clear();
        self.focus = None;
        self.visible = None;
        self.next_seq = 0;
    }

    /// Catalogue complet, trié par clé, avec l'état de réception.
    pub fn snapshot(&self) -> Vec<StreamInfo> {
        let mut streams: Vec<StreamInfo> = self
            .entries
            .iter()
            .map(|entry| StreamInfo {
                key: entry.key.clone(),
                camera: entry.camera,
                receiving: self.is_admitted(&entry.key),
            })
            .collect();
        streams.sort_by(|a, b| a.key.cmp(&b.key));
        streams
    }

    #[cfg(test)]
    pub fn admitted_bytes(&self) -> u64 {
        self.cost_of_admitted()
    }

    /// Plafond effectif, exposé au harnais qui pilote un seuil réduit.
    #[cfg(any(debug_assertions, test))]
    pub fn budget(&self) -> u64 {
        self.budget
    }

    /// Séquence exacte à appliquer pour passer de `current` (pompes
    /// réellement actives, ordre indifférent) à l'admission courante.
    pub fn plan(&self, current: &[String]) -> Vec<SubscriptionCommand> {
        let mut current: Vec<String> = current.to_vec();
        current.sort();
        current.dedup();
        let mut plan = Vec::new();
        for key in &current {
            if !self.is_admitted(key) {
                plan.push(SubscriptionCommand::Unsubscribe { key: key.clone() });
            }
        }
        for key in &self.admitted {
            let focus = self.focus.as_deref() == Some(key.as_str());
            if !current.iter().any(|active| active == key) {
                plan.push(SubscriptionCommand::Subscribe {
                    key: key.clone(),
                    focus,
                });
            }
        }
        plan
    }

    fn cost_of(&self, entry: &Entry) -> u64 {
        if entry.camera {
            frame_cost(CAMERA_FRAME.0, CAMERA_FRAME.1)
        } else if self.focus.as_deref() == Some(entry.key.as_str()) {
            frame_cost(SCREEN_FOCUS.0, SCREEN_FOCUS.1)
        } else {
            frame_cost(SCREEN_VIGNETTE.0, SCREEN_VIGNETTE.1)
        }
    }

    #[cfg(test)]
    fn cost_of_admitted(&self) -> u64 {
        self.entries
            .iter()
            .filter(|entry| self.is_admitted(&entry.key))
            .map(|entry| self.cost_of(entry))
            .sum()
    }

    fn recompute(&mut self) {
        let previous: Vec<String> = self.admitted.clone();
        let mut candidates: Vec<(usize, usize, u64, &Entry)> = self
            .entries
            .iter()
            .map(|entry| {
                let rank = if self.focus.as_deref() == Some(entry.key.as_str()) {
                    0
                } else if self.visible.is_none()
                    || self
                        .visible
                        .as_ref()
                        .is_some_and(|keys| keys.iter().any(|key| key == &entry.key))
                {
                    1
                } else {
                    2
                };
                let previous_index = previous
                    .iter()
                    .position(|key| key == &entry.key)
                    .unwrap_or(usize::MAX);
                (rank, previous_index, entry.seq, entry)
            })
            .collect();
        candidates.sort_by(|a, b| {
            (a.0, a.1, a.2)
                .cmp(&(b.0, b.1, b.2))
                .then_with(|| a.3.key.cmp(&b.3.key))
        });
        let mut admitted = Vec::new();
        let mut used = 0u64;
        for (rank, _, _, entry) in candidates {
            let cost = self.cost_of(entry);
            // Le focus est toujours admis dans le budget normal : il passe en
            // premier, donc son coût seul tient sous le plafond, et il évince
            // ensuite le reste au besoin.
            if rank == 0 || used.saturating_add(cost) <= self.budget {
                used = used.saturating_add(cost);
                admitted.push(entry.key.clone());
            }
        }
        self.admitted = admitted;
    }
}

/// Distingue la voie locale publiée du budget distant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameClass {
    Remote,
    Local,
}

struct Pending<T> {
    payload: T,
    bytes: u64,
    class: FrameClass,
}

/// Trames en attente, au plus une par clé, comptées sur la taille réelle.
pub struct PendingFrames<T> {
    frames: HashMap<String, Pending<T>>,
    tokens: HashMap<String, u64>,
    next_token: u64,
    remote_bytes: u64,
    local_bytes: u64,
    remote_budget: u64,
    local_budget: u64,
    max_frame: u64,
}

impl<T> Default for PendingFrames<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> PendingFrames<T> {
    pub fn new() -> Self {
        Self::with_budgets(REMOTE_MAILBOX_BUDGET, LOCAL_MAILBOX_BUDGET, MAX_FRAME_BYTES)
    }

    pub fn with_budgets(remote_budget: u64, local_budget: u64, max_frame: u64) -> Self {
        Self {
            frames: HashMap::new(),
            tokens: HashMap::new(),
            next_token: 1,
            remote_bytes: 0,
            local_bytes: 0,
            remote_budget,
            local_budget,
            max_frame,
        }
    }

    /// Ouvre une génération de pompe pour cette clé. L'ancienne génération est
    /// invalidée et sa trame en attente retirée : une ancienne pompe ne peut
    /// plus insérer d'image, même si le SID a été réabonné.
    pub fn begin_stream(&mut self, key: &str) -> u64 {
        self.drop_pending(key);
        let token = self.next_token;
        self.next_token = self.next_token.wrapping_add(1).max(1);
        self.tokens.insert(key.to_owned(), token);
        token
    }

    pub fn current_token(&self, key: &str) -> Option<u64> {
        self.tokens.get(key).copied()
    }

    /// Insère une trame de production seulement si la génération est
    /// courante. Une trame trop grosse ou qui dépasserait le budget est
    /// refusée sans évincer les autres.
    pub fn insert(
        &mut self,
        key: &str,
        token: u64,
        payload: T,
        bytes: u64,
        class: FrameClass,
    ) -> bool {
        if self.tokens.get(key).copied() != Some(token) {
            return false;
        }
        self.insert_inner(key, payload, bytes, class)
    }

    /// Insertion sans génération (fixtures UI, aperçu local) : jamais utilisée
    /// pour une trame distante de production.
    pub fn insert_fixture(&mut self, key: &str, payload: T, bytes: u64, class: FrameClass) -> bool {
        self.insert_inner(key, payload, bytes, class)
    }

    fn insert_inner(&mut self, key: &str, payload: T, bytes: u64, class: FrameClass) -> bool {
        if bytes > self.max_frame {
            return false;
        }
        let previous = self.frames.get(key);
        let previous_bytes = previous.map_or(0, |frame| frame.bytes);
        let previous_class = previous.map(|frame| frame.class);
        let bucket = match class {
            FrameClass::Remote => self.remote_bytes,
            FrameClass::Local => self.local_bytes,
        };
        let without_previous = bucket.saturating_sub(if previous_class == Some(class) {
            previous_bytes
        } else {
            0
        });
        let budget = match class {
            FrameClass::Remote => self.remote_budget,
            FrameClass::Local => self.local_budget,
        };
        if without_previous.saturating_add(bytes) > budget {
            return false;
        }
        if previous_class == Some(class) {
            match class {
                FrameClass::Remote => {
                    self.remote_bytes = self.remote_bytes.saturating_sub(previous_bytes)
                }
                FrameClass::Local => {
                    self.local_bytes = self.local_bytes.saturating_sub(previous_bytes)
                }
            }
        } else if let Some(previous) = previous {
            match previous.class {
                FrameClass::Remote => {
                    self.remote_bytes = self.remote_bytes.saturating_sub(previous.bytes)
                }
                FrameClass::Local => {
                    self.local_bytes = self.local_bytes.saturating_sub(previous.bytes)
                }
            }
        }
        match class {
            FrameClass::Remote => self.remote_bytes = self.remote_bytes.saturating_add(bytes),
            FrameClass::Local => self.local_bytes = self.local_bytes.saturating_add(bytes),
        }
        self.frames.insert(
            key.to_owned(),
            Pending {
                payload,
                bytes,
                class,
            },
        );
        true
    }

    pub fn remove(&mut self, key: &str) -> Option<T> {
        self.tokens.remove(key);
        self.drop_pending(key).map(|frame| frame.payload)
    }

    fn drop_pending(&mut self, key: &str) -> Option<Pending<T>> {
        let frame = self.frames.remove(key)?;
        match frame.class {
            FrameClass::Remote => self.remote_bytes = self.remote_bytes.saturating_sub(frame.bytes),
            FrameClass::Local => self.local_bytes = self.local_bytes.saturating_sub(frame.bytes),
        }
        Some(frame)
    }

    /// Vide les images en attente pour le rendu ; les générations de pompe
    /// restent valides.
    pub fn take(&mut self) -> HashMap<String, T> {
        self.remote_bytes = 0;
        self.local_bytes = 0;
        self.frames
            .drain()
            .map(|(key, frame)| (key, frame.payload))
            .collect()
    }

    pub fn clear(&mut self) {
        self.frames.clear();
        self.tokens.clear();
        self.remote_bytes = 0;
        self.local_bytes = 0;
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.frames.len()
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    #[cfg(test)]
    pub fn remote_bytes(&self) -> u64 {
        self.remote_bytes
    }

    #[cfg(test)]
    pub fn local_bytes(&self) -> u64 {
        self.local_bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screens(keys: &[&str]) -> VideoAdmission {
        let mut admission = VideoAdmission::default();
        for key in keys {
            admission.add_stream(key, false);
        }
        admission
    }

    fn keys(values: &[&str]) -> Vec<String> {
        values.iter().map(|key| (*key).to_owned()).collect()
    }

    #[test]
    fn neuf_cameras_admises_et_catalogue_stable() {
        let names: Vec<String> = (1..=9).map(|index| format!("camera:@u{index}:s")).collect();
        let mut admission = VideoAdmission::default();
        for key in &names {
            admission.add_stream(key, true);
        }
        assert_eq!(admission.admitted_keys().len(), 9);
        assert_eq!(
            admission.admitted_bytes(),
            9 * frame_cost(CAMERA_FRAME.0, CAMERA_FRAME.1)
        );
        let snapshot = admission.snapshot();
        assert_eq!(snapshot.len(), 9);
        assert!(
            snapshot
                .iter()
                .all(|stream| stream.camera && stream.receiving)
        );
        let mut sorted = snapshot.clone();
        sorted.sort_by(|a, b| a.key.cmp(&b.key));
        assert_eq!(snapshot, sorted);
    }

    #[test]
    fn dix_ecrans_plafonnes_puis_focus_readmis_au_budget_exact() {
        let names: Vec<String> = (1..=10).map(|index| format!("share{index}")).collect();
        let mut admission = VideoAdmission::default();
        for key in &names {
            admission.add_stream(key, false);
        }
        assert_eq!(admission.admitted_keys().len(), 8);
        assert!(
            admission.admitted_bytes() + frame_cost(SCREEN_VIGNETTE.0, SCREEN_VIGNETTE.1)
                > REMOTE_BUDGET_BYTES,
            "le neuvième écran ne tient pas : le plafond est bien atteint"
        );
        let snapshot = admission.snapshot();
        assert_eq!(snapshot.len(), 10, "le catalogue garde les flux suspendus");
        assert_eq!(snapshot.iter().filter(|stream| stream.receiving).count(), 8);
        assert!(!admission.is_admitted("share9"));
        assert!(!admission.is_admitted("share10"));

        assert!(admission.set_view(Some("share10"), None));
        assert!(admission.is_admitted("share10"));
        assert_eq!(
            admission.admitted_bytes(),
            frame_cost(SCREEN_FOCUS.0, SCREEN_FOCUS.1)
                + 6 * frame_cost(SCREEN_VIGNETTE.0, SCREEN_VIGNETTE.1)
        );
        assert_eq!(admission.admitted_keys()[0], "share10");

        assert!(admission.set_view(None, None));
        assert_eq!(admission.admitted_keys().len(), 8);
        assert_eq!(
            admission.admitted_bytes(),
            8 * frame_cost(SCREEN_VIGNETTE.0, SCREEN_VIGNETTE.1)
        );
    }

    #[test]
    fn focus_puis_visible_puis_reste_et_focus_toujours_admis() {
        let mut admission = VideoAdmission::with_budget(
            frame_cost(SCREEN_FOCUS.0, SCREEN_FOCUS.1)
                + frame_cost(SCREEN_VIGNETTE.0, SCREEN_VIGNETTE.1),
        );
        for key in ["k1", "k2", "k3"] {
            admission.add_stream(key, false);
        }
        assert_eq!(admission.admitted_keys(), &keys(&["k1", "k2"]));

        // Une demande visible explicite passe avant le reste.
        assert!(admission.set_view(None, Some(&keys(&["k3"]))));
        assert_eq!(admission.admitted_keys(), &keys(&["k3", "k1"]));

        // Le focus passe avant la demande visible et évince le reste.
        assert!(admission.set_view(Some("k2"), Some(&keys(&["k3"]))));
        assert_eq!(admission.admitted_keys(), &keys(&["k2", "k3"]));

        // Même plus petit que son coût, le focus n'est jamais refusé ; il
        // occupe alors tout le budget.
        let mut tiny = VideoAdmission::with_budget(1);
        tiny.add_stream("focus", false);
        tiny.set_view(Some("focus"), None);
        assert_eq!(tiny.admitted_keys(), &keys(&["focus"]));
    }

    #[test]
    fn depart_libere_une_place_sans_churn() {
        let names: Vec<String> = (1..=9).map(|index| format!("share{index}")).collect();
        let mut admission = VideoAdmission::default();
        for key in &names {
            admission.add_stream(key, false);
        }
        assert!(!admission.is_admitted("share9"));

        assert!(admission.remove_stream("share3"));
        assert!(admission.is_admitted("share9"), "le premier en file entre");
        assert_eq!(admission.admitted_keys().len(), 8);

        let before = admission.admitted_keys().to_vec();
        assert!(!admission.set_view(None, None));
        assert_eq!(admission.admitted_keys(), before.as_slice());
    }

    #[test]
    fn file_equitable_et_nouveaux_en_attente() {
        let mut admission =
            VideoAdmission::with_budget(2 * frame_cost(SCREEN_VIGNETTE.0, SCREEN_VIGNETTE.1));
        for key in ["k1", "k2", "k3"] {
            admission.add_stream(key, false);
        }
        assert_eq!(admission.admitted_keys(), &keys(&["k1", "k2"]));

        admission.remove_stream("k1");
        assert_eq!(admission.admitted_keys(), &keys(&["k2", "k3"]));

        admission.add_stream("k4", false);
        assert_eq!(
            admission.admitted_keys(),
            &keys(&["k2", "k3"]),
            "un nouvel arrivant ne double pas la file"
        );
        admission.remove_stream("k2");
        assert_eq!(admission.admitted_keys(), &keys(&["k3", "k4"]));
    }

    #[test]
    fn vue_canonisee_sans_redelencement() {
        let mut admission = screens(&["a", "b", "c"]);
        let duplicated = keys(&["b", "a", "b"]);
        assert!(admission.set_view(None, Some(&duplicated)));
        assert!(!admission.set_view(None, Some(&keys(&["a", "b"]))));
        assert!(!admission.set_view(None, Some(&keys(&["a", "b"]))));
        assert!(admission.set_view(None, Some(&[])));
        assert!(admission.set_view(None, None));
        assert!(!admission.set_view(None, None));
    }

    #[test]
    fn depart_du_focus_ne_le_teleporte_pas() {
        let mut admission = screens(&["a", "b", "c"]);
        admission.set_view(Some("b"), None);
        assert_eq!(admission.focus_key(), Some("b"));
        admission.remove_stream("b");
        assert!(admission.snapshot().iter().all(|stream| stream.key != "b"));
        assert_eq!(admission.focus_key(), Some("b"));
        assert_eq!(
            admission.admitted_keys().len(),
            2,
            "aucun autre flux ne devient focus par accident"
        );
        assert!(!admission.is_admitted("b"));
    }

    #[test]
    fn catalogue_liste_avant_toute_trame() {
        let mut admission = VideoAdmission::default();
        admission.add_stream("camera:@a:s", true);
        admission.add_stream("share", false);
        let snapshot = admission.snapshot();
        assert_eq!(snapshot.len(), 2);
        assert_eq!(snapshot[0].key, "camera:@a:s");
        assert_eq!(snapshot[0].camera, true);
        assert_eq!(snapshot[1].key, "share");
        assert_eq!(snapshot[1].camera, false);
        assert!(snapshot.iter().all(|stream| stream.receiving));
    }

    #[test]
    fn reconnexion_reconstruit_le_catalogue_sans_perdre_l_admission() {
        let names: Vec<String> = (1..=9).map(|index| format!("share{index}")).collect();
        let mut admission = VideoAdmission::default();
        for key in &names {
            admission.add_stream(key, false);
        }
        let before = admission.admitted_keys().to_vec();
        assert!(
            !admission.replace_catalog(
                names
                    .iter()
                    .map(|key| (key.clone(), false))
                    .collect::<Vec<_>>()
            )
        );
        assert_eq!(admission.admitted_keys(), before.as_slice());

        // Le SFU ne publie plus share3 : sa place va au premier en attente.
        let remaining: Vec<(String, bool)> = names
            .iter()
            .filter(|key| key.as_str() != "share3")
            .map(|key| (key.clone(), false))
            .collect();
        assert!(admission.replace_catalog(remaining));
        assert!(admission.is_admitted("share9"));
        assert!(
            admission
                .snapshot()
                .iter()
                .all(|stream| stream.key != "share3")
        );
    }

    #[test]
    fn plan_abonnement_sequence_de_commandes() {
        let mut admission =
            VideoAdmission::with_budget(2 * frame_cost(SCREEN_VIGNETTE.0, SCREEN_VIGNETTE.1));
        for key in ["k1", "k2", "k3"] {
            admission.add_stream(key, false);
        }
        let mut adapter = FakeAdapter::default();
        adapter.apply(&admission.plan(&adapter.current()));
        assert_eq!(adapter.subscribed, keys(&["k1", "k2"]));
        adapter.commands.clear();

        admission.set_view(None, Some(&keys(&["k3"])));
        adapter.apply(&admission.plan(&adapter.current()));
        assert_eq!(
            adapter.commands,
            vec![
                SubscriptionCommand::Unsubscribe {
                    key: "k2".to_owned()
                },
                SubscriptionCommand::Subscribe {
                    key: "k3".to_owned(),
                    focus: false
                },
            ]
        );
        assert_eq!(adapter.subscribed, keys(&["k1", "k3"]));
    }

    #[derive(Default)]
    struct FakeAdapter {
        subscribed: Vec<String>,
        commands: Vec<SubscriptionCommand>,
    }

    impl FakeAdapter {
        fn current(&self) -> Vec<String> {
            self.subscribed.clone()
        }
        fn apply(&mut self, plan: &[SubscriptionCommand]) {
            for command in plan {
                self.commands.push(command.clone());
                match command {
                    SubscriptionCommand::Unsubscribe { key } => {
                        self.subscribed.retain(|active| active != key);
                    }
                    SubscriptionCommand::Subscribe { key, .. } => {
                        self.subscribed.push(key.clone());
                    }
                }
            }
        }
    }

    #[test]
    fn neuf_petites_trames_au_dela_de_l_ancien_plafond_de_huit() {
        let mut mailbox: PendingFrames<u32> = PendingFrames::new();
        for index in 0..9 {
            let key = format!("camera:@u{index}:s");
            let token = mailbox.begin_stream(&key);
            assert!(mailbox.insert(&key, token, index, 320 * 180 * 4, FrameClass::Remote));
        }
        assert_eq!(mailbox.len(), 9);
        assert_eq!(mailbox.remote_bytes(), 9 * 320 * 180 * 4);
    }

    #[test]
    fn remplacement_comptabilise_une_seule_fois() {
        let mut mailbox: PendingFrames<u32> = PendingFrames::new();
        let token = mailbox.begin_stream("k");
        assert!(mailbox.insert("k", token, 1, 4 * 1024 * 1024, FrameClass::Remote));
        assert!(mailbox.insert("k", token, 2, 1024 * 1024, FrameClass::Remote));
        assert_eq!(mailbox.len(), 1);
        assert_eq!(mailbox.remote_bytes(), 1024 * 1024);
        assert_eq!(mailbox.take().get("k"), Some(&2));
        assert_eq!(mailbox.remote_bytes(), 0);
    }

    #[test]
    fn generation_perimee_ou_retiree_rejetee() {
        let mut mailbox: PendingFrames<u32> = PendingFrames::new();
        let old = mailbox.begin_stream("k");
        let new = mailbox.begin_stream("k");
        assert_ne!(old, new);
        assert!(!mailbox.insert("k", old, 1, 1024, FrameClass::Remote));
        assert!(mailbox.insert("k", new, 2, 1024, FrameClass::Remote));
        mailbox.remove("k");
        assert!(!mailbox.insert("k", new, 3, 1024, FrameClass::Remote));
        assert!(mailbox.is_empty());
    }

    #[test]
    fn budget_mailbox_borne_et_trame_absurde_refusee() {
        let frame = 8 * 1024 * 1024u64;
        let mut mailbox: PendingFrames<u32> = PendingFrames::with_budgets(
            REMOTE_MAILBOX_BUDGET,
            LOCAL_MAILBOX_BUDGET,
            MAX_FRAME_BYTES,
        );
        for index in 0..12 {
            let key = format!("k{index}");
            assert!(mailbox.insert_fixture(&key, index, frame, FrameClass::Remote));
        }
        assert_eq!(mailbox.remote_bytes(), REMOTE_MAILBOX_BUDGET);
        assert!(!mailbox.insert_fixture("k12", 12, frame, FrameClass::Remote));
        assert_eq!(mailbox.len(), 12);

        let mut mailbox: PendingFrames<u32> = PendingFrames::new();
        assert!(!mailbox.insert_fixture("huge", 0, MAX_FRAME_BYTES + 1, FrameClass::Remote));
        assert!(mailbox.is_empty());
    }

    #[test]
    fn budget_local_separe_et_non_suspendable_par_le_distant() {
        let mut mailbox: PendingFrames<u32> = PendingFrames::new();
        let token = mailbox.begin_stream("local");
        assert!(mailbox.insert("local", token, 0, LOCAL_MAILBOX_BUDGET, FrameClass::Local));
        assert_eq!(mailbox.local_bytes(), LOCAL_MAILBOX_BUDGET);
        assert!(!mailbox.insert(
            "local",
            token,
            1,
            LOCAL_MAILBOX_BUDGET + 1,
            FrameClass::Local
        ));

        for index in 0..12 {
            let key = format!("remote{index}");
            assert!(mailbox.insert_fixture(&key, index, 8 * 1024 * 1024, FrameClass::Remote));
        }
        assert_eq!(mailbox.remote_bytes(), REMOTE_MAILBOX_BUDGET);
        assert_eq!(mailbox.local_bytes(), LOCAL_MAILBOX_BUDGET);
        assert_eq!(mailbox.current_token("local"), Some(token));
    }
}
