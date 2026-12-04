//! Réunion caméras + partages — parité `useVideoMeeting.ts` / `VideoMeeting.tsx`
//! / `CameraFloating.tsx`.
//!
//! Un seul état (`MeetingState`) décrit ce qui est affiché : mode fermé,
//! fenêtre interne ou PiP système ; sélection `None` = tous les flux publiés et
//! les arrivées suivent ; focus `None` = automatique (un partage d'écran de
//! préférence), `Some("")` = grille explicite, `Some(clé)` = ce flux agrandi.
//!
//! Le catalogue ne contient **jamais** l'aperçu privé : une caméra n'y entre
//! que si sa tentative est réellement publiée (`camera_key_admitted`), avec son
//! identifiant complet et son nom humain résolu comme la bande. Les partages
//! gardent leur clé (identité Matrix), donc les commandes écran existantes
//! (son, pointeur, plein écran) continuent de fonctionner.
//!
//! Aucune fenêtre secondaire n'est créée pour changer le focus, cocher un flux
//! ou en voir arriver un : en mode interne la carte se contente de relire
//! `videos` ; en mode système la même fenêtre PiP est resynchronisée par clé.
use super::*;

/// Taille initiale de la carte interne, comme `CameraFloating.tsx`.
pub(super) const MEETING_SIZE: (f32, f32) = (560., 370.);
const MEETING_MARGIN: f32 = 8.;
const MEETING_MIN: (f32, f32) = (200., 150.);

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(super) enum MeetingMode {
    #[default]
    Closed,
    Internal,
    System,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum MeetingKind {
    Camera,
    Screen,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct MeetingStream {
    pub key: String,
    pub name: String,
    pub kind: MeetingKind,
}

#[derive(Clone, Debug)]
pub(super) struct MeetingState {
    pub mode: MeetingMode,
    /// `None` : tous les flux, y compris ceux qui arrivent ensuite.
    pub selection: Option<Vec<String>>,
    /// `None` automatique, `Some("")` grille, `Some(clé)` flux agrandi.
    pub focus: Option<String>,
    /// Rectangle de la carte interne, en coordonnées fenêtre.
    pub rect: Option<[f32; 4]>,
    pub picking: bool,
    /// Clés réellement ouvertes dans le PiP système par la réunion, pour ne
    /// pas fermer une incrustation ouverte hors réunion.
    pub pip_keys: Vec<String>,
}

impl Default for MeetingState {
    fn default() -> Self {
        Self {
            mode: MeetingMode::Closed,
            selection: None,
            focus: None,
            rect: None,
            picking: false,
            pip_keys: Vec::new(),
        }
    }
}

pub(super) struct MeetingGesture {
    pub origin: Point<Pixels>,
    pub rect: [f32; 4],
    pub resize: bool,
}

/// Flux retenus par la sélection, dans l'ordre du catalogue.
pub(super) fn selected_streams<'a>(
    streams: &'a [MeetingStream],
    selection: Option<&[String]>,
) -> Vec<&'a MeetingStream> {
    streams
        .iter()
        .filter(|stream| {
            selection.is_none_or(|selection| selection.iter().any(|key| key == &stream.key))
        })
        .collect()
}

/// Focus effectif : une clé absente ou vide retombe sur le premier partage,
/// sinon sur le premier flux du catalogue.
pub(super) fn resolved_focus(streams: &[MeetingStream], focus: Option<&str>) -> Option<String> {
    match focus {
        Some("") => None,
        Some(key) if streams.iter().any(|stream| stream.key == key) => Some(key.to_owned()),
        _ => streams
            .iter()
            .find(|stream| stream.kind == MeetingKind::Screen)
            .or_else(|| streams.first())
            .map(|stream| stream.key.clone()),
    }
}

/// Décoche/coche un flux. Refuse de vider la sélection : c'est le garde-fou
/// des cases désactivées de Tauri (`if (!next.length) return`).
pub(super) fn toggle_selection(
    selection: &mut Option<Vec<String>>,
    streams: &[MeetingStream],
    key: &str,
) -> bool {
    if !streams.iter().any(|stream| stream.key == key) {
        return false;
    }
    let mut current: Vec<String> = selected_streams(streams, selection.as_deref())
        .iter()
        .map(|stream| stream.key.clone())
        .collect();
    if current.iter().any(|selected| selected == key) {
        if current.len() <= 1 {
            return false;
        }
        current.retain(|selected| selected != key);
    } else {
        current.push(key.to_owned());
        current = streams
            .iter()
            .filter(|stream| current.iter().any(|selected| selected == &stream.key))
            .map(|stream| stream.key.clone())
            .collect();
    }
    *selection = Some(current);
    true
}

/// « Tous » : gèle la liste courante, ou revient au suivi des arrivées.
pub(super) fn toggle_all(selection: &mut Option<Vec<String>>, streams: &[MeetingStream]) {
    *selection = if selection.is_none() {
        Some(streams.iter().map(|stream| stream.key.clone()).collect())
    } else {
        None
    };
}

/// « Seul » : une clé, agrandie.
pub(super) fn only_selection(selection: &mut Option<Vec<String>>, streams: &[MeetingStream], key: &str) {
    if streams.iter().any(|stream| stream.key == key) {
        *selection = Some(vec![key.to_owned()]);
    }
}

/// Retire les clés disparues ; vrai si la liste a changé.
pub(super) fn prune_selection(selection: &mut Option<Vec<String>>, streams: &[MeetingStream]) -> bool {
    let Some(selected) = selection.as_mut() else {
        return false;
    };
    let before = selected.len();
    selected.retain(|key| streams.iter().any(|stream| &stream.key == key));
    before != selected.len()
}

/// Maintient la carte dans la fenêtre, taille minimale comprise.
pub(super) fn fit_rect(rect: [f32; 4], viewport: (f32, f32)) -> [f32; 4] {
    let max_w = (viewport.0 - MEETING_MARGIN * 2.).max(MEETING_MIN.0);
    let max_h = (viewport.1 - MEETING_MARGIN * 2.).max(MEETING_MIN.1);
    let width = rect[2].clamp(MEETING_MIN.0, max_w);
    let height = rect[3].clamp(MEETING_MIN.1, max_h);
    let x = rect[0].clamp(MEETING_MARGIN, (viewport.0 - width - MEETING_MARGIN).max(MEETING_MARGIN));
    let y = rect[1].clamp(MEETING_MARGIN, (viewport.1 - height - MEETING_MARGIN).max(MEETING_MARGIN));
    [x, y, width, height]
}

/// Rectangle de la carte pour une position de pointeur : même calcul pour les
/// mouvements et pour le relâchement, donc la carte finit sous le pointeur quel
/// que soit le nombre de `on_mouse_move` coalescés par la dernière frame.
pub(super) fn meeting_rect_at(
    gesture: &MeetingGesture,
    position: Point<Pixels>,
    viewport: (f32, f32),
) -> [f32; 4] {
    let dx = f32::from(position.x - gesture.origin.x);
    let dy = f32::from(position.y - gesture.origin.y);
    let mut rect = gesture.rect;
    if gesture.resize {
        rect[2] += dx;
        rect[3] += dy;
    } else {
        rect[0] += dx;
        rect[1] += dy;
    }
    fit_rect(rect, viewport)
}

impl SionApp {
    /// Catalogue vidéo des surfaces, indépendant des pixels : la liste
    /// `voice.video_streams` du moteur fait foi (publications actives, y
    /// compris suspendues par le budget) ; la caméra locale **publiée** est
    /// ajoutée en tête. Un flux sans première image reste donc sélectionnable.
    ///
    /// En aperçu seulement, une fixture qui n'injecte aucun catalogue retombe
    /// sur `videos` : les anciens scénarios L3/L7a gardent leur comportement.
    /// En production cette union n'existe jamais.
    pub(super) fn video_catalog(&self) -> Vec<MeetingStream> {
        let explicit = !self.voice.video_streams.is_empty();
        if explicit || !self.preview_mode {
            let mut cameras = Vec::new();
            let mut screens = Vec::new();
            let mut seen = std::collections::HashSet::new();
            if self.camera_key_admitted(crate::camera::PREVIEW_KEY) {
                seen.insert(crate::camera::PREVIEW_KEY.to_owned());
                cameras.push(MeetingStream {
                    key: crate::camera::PREVIEW_KEY.to_owned(),
                    name: self.camera_display_name(crate::camera::PREVIEW_KEY),
                    kind: MeetingKind::Camera,
                });
            }
            for info in &self.voice.video_streams {
                if !seen.insert(info.key.clone()) {
                    continue;
                }
                if info.camera || info.key.starts_with("camera:") {
                    // Garde L3 : une caméra coupée ne réapparaît pas par le
                    // catalogue du moteur, même si sa publication existe.
                    if self.camera_key_admitted(&info.key) {
                        cameras.push(MeetingStream {
                            key: info.key.clone(),
                            name: self.camera_display_name(&info.key),
                            kind: MeetingKind::Camera,
                        });
                    }
                } else {
                    screens.push(MeetingStream {
                        key: info.key.clone(),
                        name: self.share_name(&info.key),
                        kind: MeetingKind::Screen,
                    });
                }
            }
            return cameras.into_iter().chain(screens).collect();
        }
        // Repli d'aperçu pour les anciennes fixtures : jamais en production.
        let mut cameras = Vec::new();
        let mut screens = Vec::new();
        for key in self.videos.keys() {
            if key.starts_with("camera:") {
                if self.camera_key_admitted(key) {
                    cameras.push(MeetingStream {
                        key: key.clone(),
                        name: self.camera_display_name(key),
                        kind: MeetingKind::Camera,
                    });
                }
            } else {
                screens.push(MeetingStream {
                    key: key.clone(),
                    name: self.share_name(key),
                    kind: MeetingKind::Screen,
                });
            }
        }
        cameras.sort_by_key(|stream| {
            (
                stream.key != crate::camera::PREVIEW_KEY,
                stream.key.clone(),
            )
        });
        screens.sort_by(|a, b| a.key.cmp(&b.key));
        cameras.into_iter().chain(screens).collect()
    }

    /// Ancien point d'entrée, conservé pour le harnais et les appelants L7a.
    pub(super) fn meeting_catalog(&self) -> Vec<MeetingStream> {
        self.video_catalog()
    }

    /// Vrai quand le budget a retiré les pixels de ce flux (le flux, sa
    /// sélection et sa fenêtre restent).
    pub(super) fn stream_suspended(&self, key: &str) -> bool {
        self.suspended_streams.contains(key)
    }

    /// Frame affichable : jamais une image d'un flux non admis par le moteur
    /// (production) ni d'une caméra coupée (garde L3, conservée en aperçu).
    pub(super) fn stream_frame(&self, key: &str) -> Option<Arc<RenderImage>> {
        if key.starts_with("camera:") && !self.camera_key_admitted(key) {
            return None;
        }
        if !self.preview_mode
            && key != crate::camera::PREVIEW_KEY
            && !self.backend.voice.video_frame_allowed(key)
        {
            return None;
        }
        self.videos.get(key).cloned()
    }

    /// Texte du placeholder d'un flux sans pixels, localisé et distinct de la
    /// première image attendue.
    pub(super) fn stream_placeholder(&self, key: &str) -> &'static str {
        if self.stream_suspended(key) {
            t("gpui.ui.video_suspended")
        } else {
            t("gpui.ui.meeting_waiting_frame")
        }
    }

    /// Demande de vue vidéo à pousser au moteur. Priorité du focus : plein
    /// écran, caméra agrandie, focus de réunion, partage actif, puis bande
    /// caméra. Les visibles sont l'union des surfaces réellement peintes, y
    /// compris les flux suspendus (le moteur décide, pas l'UI) et hors
    /// masquage manuel de partage. `Some(vec![])` = aucune demande visible.
    pub(super) fn video_view_demand(
        &self,
    ) -> Option<(String, Option<String>, Option<Vec<String>>)> {
        let room = self.voice.room.clone()?;
        let mut visible: Vec<String> = Vec::new();
        let mut focus: Option<String> = None;
        fn add(visible: &mut Vec<String>, key: &str) {
            if key != crate::camera::PREVIEW_KEY && !visible.iter().any(|seen| seen == key) {
                visible.push(key.to_owned());
            }
        }
        if let Some(key) = self.fullscreen_share.as_deref() {
            add(&mut visible, key);
            focus.get_or_insert_with(|| key.to_owned());
        }
        if focus.is_none() {
            if let Some(key) = self.camera_expanded.as_deref() {
                add(&mut visible, key);
                focus = Some(key.to_owned());
            }
        }
        let meeting_selected = if self.meeting.mode != MeetingMode::Closed {
            self.meeting_selected()
        } else {
            Vec::new()
        };
        if !meeting_selected.is_empty() {
            for stream in &meeting_selected {
                if !self.hidden_shares.contains(&stream.key) {
                    add(&mut visible, &stream.key);
                }
            }
            if focus.is_none() {
                focus = resolved_focus(&meeting_selected, self.meeting.focus.as_deref());
            }
        }
        if let Some(key) = self.pip_focus.as_deref() {
            if self.pips.contains_key(key) {
                add(&mut visible, key);
                focus.get_or_insert_with(|| key.to_owned());
            }
        }
        // Masquage manuel : le partage n'est plus demandé, mais il reste au
        // catalogue et dans les onglets (ce n'est pas une suspension).
        let shares: Vec<String> = self
            .share_keys()
            .into_iter()
            .filter(|key| !self.hidden_shares.contains(key))
            .collect();
        let mosaic = self.preferences.layout.share_mosaic && shares.len() > 1;
        if mosaic {
            for key in &shares {
                add(&mut visible, key);
            }
            // La mosaïque affiche tous les partages, mais le curseur d'onglet
            // désigne celui qui porte le focus de qualité : sans lui, le
            // budget classerait tous les partages derrière les caméras.
            if let Some(key) = shares
                .get(self.share_index.min(shares.len().saturating_sub(1)))
                .cloned()
            {
                focus.get_or_insert(key);
            }
        } else if let Some(key) = shares
            .get(self.share_index.min(shares.len().saturating_sub(1)))
            .cloned()
        {
            add(&mut visible, &key);
            focus.get_or_insert(key);
        }
        for key in self.camera_keys() {
            add(&mut visible, &key);
            focus.get_or_insert(key);
        }
        for key in self.pips.keys() {
            add(&mut visible, key);
        }
        for key in self.popouts.keys() {
            add(&mut visible, key);
        }
        visible.sort();
        Some((room, focus, Some(visible)))
    }

    /// Pousse la demande si elle a changé. Jamais appelée depuis `render` ni
    /// depuis `Frames` : uniquement après une vraie action ou un événement de
    /// session.
    pub(super) fn sync_video_view(&self) {
        let demand = self.video_view_demand();
        let mut sent = self.video_view_sent.borrow_mut();
        if *sent == demand {
            return;
        }
        if let Some((room, focus, visible)) = &demand {
            self.backend
                .voice
                .set_video_view(room, focus.clone(), visible.clone());
            #[cfg(debug_assertions)]
            self.video_view_pushes
                .set(self.video_view_pushes.get().saturating_add(1));
        }
        *sent = demand;
    }

    /// Trace du dernier choix UI (pas du planificateur moteur) pour le
    /// harnais : salon, focus, visibles et nombre d'envois réels.
    #[cfg(debug_assertions)]
    pub(super) fn video_view_trace(&self) -> Value {
        match self.video_view_sent.borrow().as_ref() {
            Some((room, focus, visible)) => json!({
                "room": room,
                "focus": focus,
                "visible": visible,
                "pushes": self.video_view_pushes.get(),
            }),
            None => json!({
                "room": null,
                "focus": null,
                "visible": null,
                "pushes": self.video_view_pushes.get(),
            }),
        }
    }

    /// Flux affichés par la réunion ; `None` suit le catalogue.
    pub(super) fn meeting_selected(&self) -> Vec<MeetingStream> {
        let catalog = self.meeting_catalog();
        selected_streams(&catalog, self.meeting.selection.as_deref())
            .into_iter()
            .cloned()
            .collect()
    }

    /// Vrai quand la réunion affiche déjà ce flux : la bande et le panneau ne
    /// doivent pas le peindre une seconde fois.
    pub(super) fn meeting_owns(&self, key: &str) -> bool {
        self.meeting.mode != MeetingMode::Closed
            && self
                .meeting_selected()
                .iter()
                .any(|stream| stream.key == key)
    }

    fn meeting_selected_keys(&self) -> Vec<String> {
        self.meeting_selected()
            .iter()
            .map(|stream| stream.key.clone())
            .collect()
    }

    /// Ouvre la carte interne, ou la ramène au premier plan logique.
    pub(super) fn meeting_open_internal(
        &mut self,
        focus: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.voice.room.is_none() || self.meeting_catalog().is_empty() {
            return;
        }
        let was_system = self.meeting.mode == MeetingMode::System;
        // `CameraStrip.tsx` referme l'agrandissement dès qu'il détache : la
        // même caméra ne reste pas peinte en grand derrière la carte.
        self.camera_expanded = None;
        if self.meeting.mode == MeetingMode::Closed {
            self.meeting.selection = None;
            self.meeting.focus = focus;
        } else if focus.is_some() {
            self.meeting.focus = focus;
        }
        self.meeting.mode = MeetingMode::Internal;
        self.meeting.picking = false;
        if was_system {
            self.meeting_close_pips(window, cx);
        }
        self.meeting_focus.focus(window, cx);
        self.sync_video_view();
        cx.notify();
    }

    /// Bascule dans la fenêtre PiP système, mêmes flux et même focus.
    pub(super) fn meeting_open_system(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let keys = self.meeting_selected_keys();
        if keys.is_empty() {
            return;
        }
        // Comme `detachSystem` : l'agrandissement se referme en basculant.
        self.camera_expanded = None;
        self.meeting.mode = MeetingMode::System;
        self.meeting.picking = false;
        let focus = resolved_focus(&self.meeting_selected(), self.meeting.focus.as_deref());
        self.act(
            UiAction::PipManyFocus { keys, focus },
            window,
            cx,
        );
        self.meeting.pip_keys = self.meeting_selected_keys();
        self.sync_video_view();
        cx.notify();
    }

    fn meeting_close_pips(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let keys = std::mem::take(&mut self.meeting.pip_keys);
        for key in keys {
            if let Some(handle) = self.pips.remove(&key) {
                let _ = handle.update(cx, |view, window, cx| {
                    if view.remove(&key, window, cx) {
                        window.remove_window();
                    }
                });
            }
        }
        let _ = window;
    }

    pub(super) fn meeting_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let was_system = self.meeting.mode == MeetingMode::System;
        if was_system {
            self.meeting_close_pips(window, cx);
        }
        self.meeting = MeetingState::default();
        self.sync_video_view();
        cx.notify();
    }

    /// Retire les handles dont la fenêtre a été fermée par le système. GPUI
    /// ne notifie pas toujours cette fermeture : on sonde au rendu suivant.
    /// Une clé sortie de `pips` sans handle mort (bouton maison du PiP,
    /// « Retour dans Sion ») quitte aussi `pip_keys` : le mode système ne
    /// survit pas à sa fenêtre. Plus aucune fenêtre alors que la réunion est
    /// en mode système referme la réunion, comme `VideoMeeting.tsx`
    /// (`closeVideoMeeting` quand `pip.sources` est vide) ; les caméras
    /// reviennent à la bande. Renvoie vrai quand la réunion doit se fermer.
    fn meeting_prune_dead_pips(&mut self, cx: &mut Context<Self>) -> bool {
        let dead: Vec<String> = self
            .pips
            .iter()
            .filter(|(_, handle)| handle.update(cx, |_, _, _| {}).is_err())
            .map(|(key, _)| key.clone())
            .collect();
        for key in dead {
            self.pips.remove(&key);
        }
        // Une clé déjà retirée de `pips` par un autre chemin n'a plus de
        // fenêtre : la garder laisserait `pip_keys` non vide sans PiP.
        self.meeting
            .pip_keys
            .retain(|key| self.pips.contains_key(key));
        self.meeting.mode == MeetingMode::System && self.meeting.pip_keys.is_empty()
    }

    /// Reconcile la sélection avec les flux réellement vivants : une clé
    /// disparue quitte la liste, une liste vidée par les départs referme la
    /// réunion, et un focus orphelin redevient automatique.
    pub(super) fn meeting_sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.meeting.mode == MeetingMode::Closed {
            return;
        }
        // Une fenêtre PiP disparue sans handle mort referme la réunion : la
        // fermeture a besoin de la fenêtre, d'où le drapeau rendu ici.
        if self.meeting_prune_dead_pips(cx) {
            self.meeting_close(window, cx);
            return;
        }
        let catalog = self.meeting_catalog();
        let mut changed = prune_selection(&mut self.meeting.selection, &catalog);
        if self
            .meeting
            .selection
            .as_ref()
            .is_some_and(|selection| selection.is_empty())
        {
            self.meeting_close(window, cx);
            return;
        }
        let selected = selected_streams(&catalog, self.meeting.selection.as_deref());
        if selected.is_empty() {
            self.meeting_close(window, cx);
            return;
        }
        // En mode système, une arrivée (sélection `None`) ou un retrait doit
        // resynchroniser la même fenêtre, sans attendre un geste.
        if self.meeting.mode == MeetingMode::System {
            let keys: Vec<String> = selected.iter().map(|stream| stream.key.clone()).collect();
            if keys != self.meeting.pip_keys {
                self.meeting_resync(window, cx);
                return;
            }
        }
        if let Some(focus) = self.meeting.focus.as_deref() {
            if !focus.is_empty() && !selected.iter().any(|stream| stream.key == focus) {
                self.meeting.focus = None;
                changed = true;
            }
        }
        if changed {
            self.meeting_resync(window, cx);
        }
    }

    /// Réapplique la sélection au mode courant. En système, la même fenêtre
    /// est resynchronisée par clé : aucun nouveau handle pour un focus ou une
    /// arrivée.
    pub(super) fn meeting_resync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.meeting.mode == MeetingMode::System {
            let keys = self.meeting_selected_keys();
            if keys.is_empty() {
                self.meeting_close(window, cx);
                return;
            }
            let focus = resolved_focus(&self.meeting_selected(), self.meeting.focus.as_deref());
            self.act(UiAction::PipManyFocus { keys, focus }, window, cx);
            self.meeting.pip_keys = self.meeting_selected_keys();
        }
        self.sync_video_view();
        cx.notify();
    }

    // ── Rendu ─────────────────────────────────────────────────────────────

    fn meeting_tile(&self, stream: &MeetingStream, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = self.palette;
        let frame = self.stream_frame(&stream.key);
        let name = stream.name.clone();
        let tip = name.clone();
        let key = stream.key.clone();
        let hidden = self.hidden_shares.contains(&stream.key);
        let placeholder = self.stream_placeholder(&stream.key);
        let icon = match stream.kind {
            MeetingKind::Camera => IconName::CameraOn,
            MeetingKind::Screen => IconName::Screen,
        };
        let mut media = div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgb(0x05060a));
        media = match frame {
            Some(frame) => media.child(
                img(frame)
                    .w_full()
                    .h_full()
                    .object_fit(ObjectFit::Contain),
            ),
            None => media.child(
                div()
                    .id(SharedString::from(format!("meeting-placeholder-{key}")))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(4.))
                    .text_size(px(11.))
                    .text_color(p.muted)
                    .when(self.preview_mode, |column| {
                        column.child(self.record_bounds(&format!("meeting-placeholder-{key}")))
                    })
                    .when(hidden, |column| {
                        column.child(Icon::new(IconName::EyeOff).size(px(18.)))
                    })
                    .child(if hidden {
                        t("gpui.ui.share_video_hidden")
                    } else {
                        placeholder
                    }),
            ),
        };
        div()
            .id(SharedString::from(format!("meeting-tile-{key}")))
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .rounded(px(6.))
            .overflow_hidden()
            .bg(rgb(0x05060a))
            .child(media)
            .when(self.preview_mode, |tile| {
                tile.child(self.record_bounds(&format!("meeting-tile-{key}")))
            })
            .child(
                div()
                    .id(SharedString::from(format!("meeting-focus-{key}")))
                    .absolute()
                    .left_0()
                    .bottom_0()
                    .max_w_full()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .px(px(6.))
                    .py(px(3.))
                    .rounded_t(px(0.))
                    .rounded_b(px(0.))
                    .bg(rgba(0x000000c0))
                    .text_size(px(11.))
                    .text_color(rgb(0xffffff))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgba(0x000000e0)))
                    .on_click({
                        let focus_key = key.clone();
                        cx.listener(move |this, _, window, cx| {
                            this.act(
                                UiAction::MeetingFocus(focus_key.clone()),
                                window,
                                cx,
                            );
                        })
                    })
                    .child(self.record_bounds(&format!("meeting-focus-{key}")))
                    .child(Icon::new(icon).size(px(12.)))
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(name),
                    )
                    .tooltip(move |window, cx| {
                        gpui_component::tooltip::Tooltip::new(t_args(
                            "meeting.focus",
                            &[("name", tip.clone())],
                        ))
                        .build(window, cx)
                    }),
            )
    }

    fn meeting_gallery(
        &self,
        selected: &[MeetingStream],
        width: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let featured = resolved_focus(selected, self.meeting.focus.as_deref());
        let Some(featured_key) = featured else {
            return self.meeting_grid(selected, cx);
        };
        let main = selected.iter().find(|stream| stream.key == featured_key);
        let others: Vec<&MeetingStream> = selected
            .iter()
            .filter(|stream| stream.key != featured_key)
            .collect();
        let Some(main) = main else {
            return self.meeting_grid(selected, cx);
        };
        let mut gallery = div().size_full().flex().gap(px(4.));
        if width < 360. && !others.is_empty() {
            gallery = gallery.flex_col().child(div().flex_1().min_h_0().child(self.meeting_tile(main, cx)));
            let mut rail = div().flex_shrink_0().h(px(96.)).flex().gap(px(4.));
            for stream in others {
                rail = rail.child(self.meeting_tile(stream, cx));
            }
            return gallery.child(rail);
        }
        gallery = gallery.child(
            div()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .h_full()
                .child(self.meeting_tile(main, cx)),
        );
        if !others.is_empty() {
            let mut rail = div()
                .flex_shrink_0()
                .w(px((width * 0.28).clamp(72., 160.)))
                .h_full()
                .flex()
                .flex_col()
                .gap(px(4.));
            for stream in others {
                rail = rail.child(self.meeting_tile(stream, cx));
            }
            gallery = gallery.child(rail);
        }
        gallery
    }

    fn meeting_grid(&self, selected: &[MeetingStream], cx: &mut Context<Self>) -> Div {
        let count = selected.len().max(1);
        let columns = (count as f32).sqrt().ceil() as usize;
        let mut grid = div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(4.))
            .p(px(0.));
        let mut rows: Vec<Div> = Vec::new();
        for chunk in selected.chunks(columns.max(1)) {
            let mut row = div().flex_1().min_h_0().flex().gap(px(4.));
            for stream in chunk {
                row = row.child(self.meeting_tile(stream, cx));
            }
            // Garde les colonnes égales quand la dernière rangée est partielle.
            for _ in chunk.len()..columns.max(1) {
                row = row.child(div().flex_1().min_w_0());
            }
            rows.push(row);
        }
        for row in rows {
            grid = grid.child(row);
        }
        grid
    }

    fn meeting_picker(&self, catalog: &[MeetingStream], selected: &[MeetingStream], cx: &mut Context<Self>) -> Stateful<Div> {
        let p = self.palette;
        let selected_keys: Vec<&str> = selected.iter().map(|stream| stream.key.as_str()).collect();
        let only_one = selected.len() <= 1;
        let mut list = div()
            .id("meeting-picker")
            .absolute()
            .top(px(40.))
            .right(px(0.))
            .w(px(320.))
            .max_w_full()
            .max_h(px(280.))
            .overflow_y_scroll()
            .p(px(6.))
            .rounded(px(8.))
            .border_1()
            .border_color(p.outline_variant)
            .bg(p.card)
            .shadow_lg()
            .text_size(px(12.))
            .child(self.record_scroll_bounds("meeting-picker", (6., 6.)))
            .child(
                div()
                    .id("meeting-picker-all")
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(6.))
                    .py(px(6.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .hover(|style| style.bg(p.high))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.act(UiAction::MeetingAll, window, cx);
                    }))
                    .child(self.meeting_checkbox(self.meeting.selection.is_none()))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(t("meeting.all")),
                    )
                    .child(self.record_bounds("meeting-picker-all")),
            );
        for stream in catalog {
            let key = stream.key.clone();
            let toggle_key = key.clone();
            let only_key = key.clone();
            let bounds_key = key.clone();
            let checked = selected_keys.contains(&stream.key.as_str());
            let disabled = only_one && checked;
            let row = div()
                .id(SharedString::from(format!("meeting-pick-{key}")))
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(6.))
                .py(px(5.))
                .rounded(px(6.))
                .when(!disabled, |row| row.cursor_pointer())
                .when(!disabled, |row| row.hover(|style| style.bg(p.high)))
                .opacity(if disabled { 0.55 } else { 1. })
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.act(UiAction::MeetingToggle(toggle_key.clone()), window, cx);
                }))
                .child(self.meeting_checkbox(checked))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(format!(
                            "{} · {}",
                            stream.name,
                            t(match stream.kind {
                                MeetingKind::Camera => "meeting.camera",
                                MeetingKind::Screen => "meeting.screen",
                            })
                        )),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("meeting-only-{key}")))
                        .flex_shrink_0()
                        .px(px(6.))
                        .py(px(2.))
                        .rounded(px(5.))
                        .bg(p.high)
                        .text_size(px(11.))
                        .cursor_pointer()
                        .hover(|style| style.bg(p.outline_variant))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.act(UiAction::MeetingOnly(only_key.clone()), window, cx);
                        }))
                        .child(self.record_bounds(&format!("meeting-only-{key}")))
                        .child(t("meeting.only")),
                )
                .when(self.preview_mode, |row| {
                    row.child(self.record_bounds(&format!("meeting-pick-{bounds_key}")))
                });
            list = list.child(row);
        }
        list
    }

    fn meeting_checkbox(&self, checked: bool) -> Div {
        let p = self.palette;
        div()
            .flex_shrink_0()
            .size(px(14.))
            .rounded(px(3.))
            .border_1()
            .border_color(if checked { p.accent } else { p.outline_variant })
            .bg(if checked { p.accent } else { p.surface })
            .flex()
            .items_center()
            .justify_center()
            .text_color(p.on_accent)
            .when(checked, |box_| box_.child(Icon::new(IconName::Check).size(px(11.))))
    }

    fn meeting_control_button(
        &self,
        id: &'static str,
        icon: IconName,
        action: UiAction,
        tip: &'static str,
        active: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let mut button = self
            .bare_control(id, action, cx)
            .size(px(28.))
            .p_0()
            .rounded(px(7.))
            .text_color(if active { p.accent } else { p.muted })
            .hover(|style| style.text_color(p.accent))
            .child(Icon::new(icon).size(px(16.)))
            .tooltip(move |window, cx| {
                gpui_component::tooltip::Tooltip::new(t(tip)).build(window, cx)
            });
        if self.preview_mode {
            button = button.relative().child(self.record_bounds(id));
        }
        button
    }

    /// Carte interne (`CameraFloating`) : en-tête déplaçable à la souris et au
    /// clavier, sélecteur dans son espace, poignée de redimensionnement.
    pub(super) fn render_meeting_internal(
        &mut self,
        viewport: (f32, f32),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.meeting.mode != MeetingMode::Internal {
            return div().into_any_element();
        }
        let catalog = self.meeting_catalog();
        let selected: Vec<MeetingStream> =
            selected_streams(&catalog, self.meeting.selection.as_deref())
                .into_iter()
                .cloned()
                .collect();
        if selected.is_empty() {
            return div().into_any_element();
        }
        let p = self.palette;
        let rect = fit_rect(
            self.meeting
                .rect
                .unwrap_or([viewport.0 - MEETING_SIZE.0 - 16., viewport.1 - MEETING_SIZE.1 - 16., MEETING_SIZE.0, MEETING_SIZE.1]),
            viewport,
        );
        #[cfg(debug_assertions)]
        frame_trace::log(
            "CARD",
            &format!("{:.1} {:.1} {:.1} {:.1}", rect[0], rect[1], rect[2], rect[3]),
        );
        let gallery = self.meeting_gallery(&selected, rect[2], cx);
        let picker = if self.meeting.picking {
            self.meeting_picker(&catalog, &selected, cx).into_any_element()
        } else {
            div().into_any_element()
        };
        let count = selected.len();
        let total = catalog.len();
        let grid_active = self.meeting.focus.as_deref() == Some("");
        let drag = div()
            .id("meeting-drag")
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(6.))
            .cursor(CursorStyle::OpenHand)
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(p.text)
            .tab_stop(true)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    this.meeting_focus.focus(window, cx);
                    this.meeting_gesture = Some(MeetingGesture {
                        origin: event.position,
                        rect,
                        resize: false,
                    });
                    #[cfg(debug_assertions)]
                    frame_trace::log(
                        "PRESS",
                        &format!(
                            "{:.1} {:.1} {:.1} {:.1}",
                            f32::from(event.position.x),
                            f32::from(event.position.y),
                            rect[0],
                            rect[1]
                        ),
                    );
                    cx.stop_propagation();
                }),
            )
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                let delta = match event.keystroke.key.as_str() {
                    "left" => (-10., 0.),
                    "right" => (10., 0.),
                    "up" => (0., -10.),
                    "down" => (0., 10.),
                    _ => return,
                };
                let shrink = event.keystroke.modifiers.shift;
                let viewport = window.viewport_size();
                let rect = fit_rect(
                    this.meeting.rect.unwrap_or_else(|| {
                        let w = f32::from(viewport.width);
                        let h = f32::from(viewport.height);
                        [w - MEETING_SIZE.0 - 16., h - MEETING_SIZE.1 - 16., MEETING_SIZE.0, MEETING_SIZE.1]
                    }),
                    (f32::from(viewport.width), f32::from(viewport.height)),
                );
                let mut next = rect;
                if shrink {
                    next[2] += delta.0;
                    next[3] += delta.1;
                } else {
                    next[0] += delta.0;
                    next[1] += delta.1;
                }
                this.meeting.rect = Some(fit_rect(
                    next,
                    (f32::from(viewport.width), f32::from(viewport.height)),
                ));
                cx.notify();
            }))
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(t("meeting.title")),
            )
            .tooltip(|window, cx| {
                gpui_component::tooltip::Tooltip::new(t("camera.movePip")).build(window, cx)
            });
        let mut buttons = div().flex_shrink_0().flex().items_center().gap(px(2.));
        buttons = buttons
            .child(self.meeting_control_button(
                "meeting-grid",
                IconName::Mosaic,
                UiAction::MeetingFocus(String::new()),
                "meeting.grid",
                grid_active,
                cx,
            ))
            .child(
                self.bare_control(
                    "meeting-choose",
                    UiAction::MeetingPick,
                    cx,
                )
                .h(px(26.))
                .px(px(7.))
                .rounded(px(7.))
                .text_size(px(11.))
                .text_color(if self.meeting.picking { p.accent } else { p.muted })
                .hover(|style| style.text_color(p.accent))
                .child(format!("{count}/{total}"))
                .when(self.preview_mode, |button| {
                    button.relative().child(self.record_bounds("meeting-choose"))
                })
                .tooltip(|window, cx| {
                    gpui_component::tooltip::Tooltip::new(t("meeting.choose")).build(window, cx)
                }),
            )
            .child(self.meeting_control_button(
                "meeting-system",
                IconName::NativePip,
                UiAction::MeetingSystem,
                "camera.systemPip",
                false,
                cx,
            ))
            .child(self.meeting_control_button(
                "meeting-close",
                IconName::X,
                UiAction::MeetingClose,
                "camera.dockBack",
                false,
                cx,
            ));
        let resize = div()
            .id("meeting-resize")
            .absolute()
            .right(px(0.))
            .bottom(px(0.))
            .size(px(16.))
            .flex()
            .items_end()
            .justify_end()
            .p(px(3.))
            .cursor(CursorStyle::ResizeUpLeftDownRight)
            .text_color(p.muted)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    this.meeting_focus.focus(window, cx);
                    this.meeting_gesture = Some(MeetingGesture {
                        origin: event.position,
                        rect,
                        resize: true,
                    });
                    cx.stop_propagation();
                }),
            )
            .child(Icon::new(IconName::Expand).size(px(10.)))
            .tooltip(|window, cx| {
                gpui_component::tooltip::Tooltip::new(t("camera.resizePip")).build(window, cx)
            });
        div()
            .id("meeting-card")
            // La carte est peinte au-dessus du fil mais ses enfants (vidéo,
            // marge) n'ont aucun gestionnaire : sans ces deux gardes, le clic
            // atteindrait le lien du message dessous et la molette ferait
            // défiler le chat (`CameraFloating.tsx` est un élément DOM qui
            // capte tout).
            .occlude()
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .absolute()
            .left(px(rect[0]))
            .top(px(rect[1]))
            .w(px(rect[2]))
            .h(px(rect[3]))
            .flex()
            .flex_col()
            .rounded(px(12.))
            .border_1()
            .border_color(p.border)
            .bg(p.card)
            .shadow_lg()
            .overflow_hidden()
            .track_focus(&self.meeting_focus)
            .child(self.record_bounds("meeting-card"))
            .child(
                div()
                    .flex_shrink_0()
                    .h(px(40.))
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .px(px(10.))
                    .border_b_1()
                    .border_color(p.border)
                    .child(drag)
                    .child(buttons),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .p(px(4.))
                    .child(gallery)
                    .child(picker),
            )
            .child(resize)
            .into_any_element()
    }

    /// Contrôleur compact en mode système (`sion-meeting-controller`) : rappel
    /// des flux, grille, sélecteur, retour dans Sion et fermeture.
    pub(super) fn render_meeting_controller(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.meeting.mode != MeetingMode::System {
            return div().into_any_element();
        }
        let catalog = self.meeting_catalog();
        let selected: Vec<MeetingStream> =
            selected_streams(&catalog, self.meeting.selection.as_deref())
                .into_iter()
                .cloned()
                .collect();
        if selected.is_empty() {
            return div().into_any_element();
        }
        let p = self.palette;
        let count = selected.len();
        let total = catalog.len();
        let picker = if self.meeting.picking {
            self.meeting_picker(&catalog, &selected, cx).into_any_element()
        } else {
            div().into_any_element()
        };
        let bar = div()
            .id("meeting-controller")
            // Même garde que la carte : la barre flotte au-dessus du fil et
            // ne doit ni cliquer ni faire défiler derrière elle.
            .occlude()
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .relative()
            .w_full()
            .max_w(px(560.))
            .flex()
            .items_center()
            .gap(px(4.))
            .px(px(10.))
            .py(px(5.))
            .rounded(px(12.))
            .border_1()
            .border_color(p.border)
            .bg(p.card)
            .shadow_lg()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t("meeting.title")),
            )
            .child(self.meeting_control_button(
                "meeting-grid",
                IconName::Mosaic,
                UiAction::MeetingFocus(String::new()),
                "meeting.grid",
                self.meeting.focus.as_deref() == Some(""),
                cx,
            ))
            .child(
                self.bare_control("meeting-choose", UiAction::MeetingPick, cx)
                    .h(px(26.))
                    .px(px(7.))
                    .rounded(px(7.))
                    .text_size(px(11.))
                    .text_color(if self.meeting.picking { p.accent } else { p.muted })
                    .hover(|style| style.text_color(p.accent))
                    .child(format!("{count}/{total}"))
                    .when(self.preview_mode, |button| {
                        button.relative().child(self.record_bounds("meeting-choose"))
                    })
                    .tooltip(|window, cx| {
                        gpui_component::tooltip::Tooltip::new(t("meeting.choose"))
                            .build(window, cx)
                    }),
            )
            .child(self.meeting_control_button(
                "meeting-in-app",
                IconName::Float,
                UiAction::MeetingInternal,
                "meeting.inApp",
                false,
                cx,
            ))
            .child(self.meeting_control_button(
                "meeting-close",
                IconName::X,
                UiAction::MeetingClose,
                "camera.dockBack",
                false,
                cx,
            ))
            .child(picker);
        div()
            .absolute()
            .left(px(16.))
            .right(px(16.))
            .bottom(px(76.))
            .flex()
            .justify_end()
            .child(bar)
            .into_any_element()
    }
}

impl SionApp {
    pub(super) fn move_meeting(&mut self, event: &MouseMoveEvent, window: &Window, cx: &mut Context<Self>) {
        let Some(gesture) = &self.meeting_gesture else {
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            self.meeting_gesture = None;
            return;
        }
        let viewport = window.viewport_size();
        let rect = meeting_rect_at(
            gesture,
            event.position,
            (f32::from(viewport.width), f32::from(viewport.height)),
        );
        self.apply_meeting_rect(rect, event.position, cx);
    }

    /// Termine le geste sur la position réelle du relâchement : les mouvements
    /// absorbés dans la dernière frame ne doivent pas laisser la carte en
    /// retrait du pointeur.
    pub(super) fn release_meeting(
        &mut self,
        position: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(gesture) = self.meeting_gesture.take() else {
            return;
        };
        let viewport = window.viewport_size();
        let rect = meeting_rect_at(
            &gesture,
            position,
            (f32::from(viewport.width), f32::from(viewport.height)),
        );
        self.apply_meeting_rect(rect, position, cx);
    }

    fn apply_meeting_rect(&mut self, rect: [f32; 4], position: Point<Pixels>, cx: &mut Context<Self>) {
        #[cfg(not(debug_assertions))]
        let _ = position;
        #[cfg(debug_assertions)]
        frame_trace::log(
            "MOVE",
            &format!(
                "{:.1} {:.1} {:.1} {:.1}",
                f32::from(position.x),
                f32::from(position.y),
                rect[0],
                rect[1]
            ),
        );
        if self.meeting.rect == Some(rect) {
            return;
        }
        self.meeting.rect = Some(rect);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{
        MeetingGesture, MeetingKind, MeetingStream, meeting_rect_at, only_selection, prune_selection,
        resolved_focus, selected_streams, toggle_all, toggle_selection,
    };

    fn stream(key: &str, kind: MeetingKind) -> MeetingStream {
        MeetingStream {
            key: key.into(),
            name: key.into(),
            kind,
        }
    }

    fn catalog() -> Vec<MeetingStream> {
        vec![
            stream("camera:@a:x", MeetingKind::Camera),
            stream("@b:x", MeetingKind::Screen),
            stream("camera:@c:x", MeetingKind::Camera),
        ]
    }

    #[test]
    fn une_selection_none_suit_les_arrivees_et_une_liste_explicite_non() {
        let mut streams = catalog();
        let mut selection = None;
        assert_eq!(selected_streams(&streams, selection.as_deref()).len(), 3);
        streams.push(stream("@d:x", MeetingKind::Screen));
        assert_eq!(selected_streams(&streams, selection.as_deref()).len(), 4);
        toggle_selection(&mut selection, &streams, "camera:@c:x");
        assert!(selection.is_some());
        streams.push(stream("@e:x", MeetingKind::Screen));
        let selected = selected_streams(&streams, selection.as_deref());
        assert_eq!(
            selected.len(),
            3,
            "une sélection explicite ignore les arrivées et garde ses clés"
        );
        assert!(selected.iter().any(|s| s.key == "@b:x"));
        assert!(selected.iter().any(|s| s.key == "@d:x"));
        assert!(!selected.iter().any(|s| s.key == "camera:@c:x"));
    }

    #[test]
    fn decocher_le_dernier_flux_est_refuse() {
        let streams = catalog();
        let mut selection = None;
        only_selection(&mut selection, &streams, "@b:x");
        assert!(!toggle_selection(&mut selection, &streams, "@b:x"));
        assert_eq!(selection.as_deref(), Some(&["@b:x".to_owned()][..]));
        only_selection(&mut selection, &streams, "@absent:x");
        assert_eq!(
            selection.as_deref(),
            Some(&["@b:x".to_owned()][..]),
            "une clé inconnue ne change rien"
        );
    }

    #[test]
    fn tous_gele_la_liste_puis_revient_au_suivi() {
        let streams = catalog();
        let mut selection = None;
        toggle_all(&mut selection, &streams);
        assert_eq!(selection.as_ref().map(Vec::len), Some(3));
        toggle_all(&mut selection, &streams);
        assert!(selection.is_none());
    }

    #[test]
    fn le_focus_automatique_prefere_un_partage_et_la_grille_est_explicite() {
        let streams = catalog();
        assert_eq!(
            resolved_focus(&streams, None).as_deref(),
            Some("@b:x"),
            "sans focus, un partage d'écran passe devant les caméras"
        );
        assert_eq!(resolved_focus(&streams, Some("camera:@c:x")).as_deref(), Some("camera:@c:x"));
        assert_eq!(resolved_focus(&streams, Some("")), None, "grille explicite");
    }

    #[test]
    fn sans_partage_le_focus_automatique_prend_la_premiere_camera() {
        let streams = vec![
            stream("camera:@a:x", MeetingKind::Camera),
            stream("camera:@c:x", MeetingKind::Camera),
        ];
        assert_eq!(resolved_focus(&streams, None).as_deref(), Some("camera:@a:x"));
    }

    #[test]
    fn un_depart_retire_la_cle_et_vide_la_liste_quand_tout_est_parti() {
        let mut streams = catalog();
        let mut selection = Some(vec!["@b:x".to_owned(), "camera:@c:x".to_owned()]);
        streams.retain(|s| s.key != "camera:@c:x");
        assert!(prune_selection(&mut selection, &streams));
        assert_eq!(selection.as_deref(), Some(&["@b:x".to_owned()][..]));
        streams.retain(|s| s.key != "@b:x");
        assert!(prune_selection(&mut selection, &streams));
        assert_eq!(selection.as_ref().map(Vec::len), Some(0));
    }

    #[test]
    fn un_flux_muet_ne_revient_pas_par_la_selection() {
        // Le catalogue ne contient que les clés réellement admises : une frame
        // d'une caméra muette n'entre pas, donc aucune image obsolète.
        let mut selection = Some(vec!["@b:x".to_owned()]);
        let streams = vec![stream("camera:@a:x", MeetingKind::Camera)];
        assert!(prune_selection(&mut selection, &streams));
        assert!(selection.as_ref().is_some_and(Vec::is_empty));
    }

    #[test]
    fn le_glisser_finit_sur_la_position_relachee() {
        // Le geste mémorise le rect de départ et l'origine du pointeur : la
        // position de relâchement doit donner exactement départ + delta, même
        // si aucun `on_mouse_move` n'a été livré pour la dernière portion.
        let gesture = MeetingGesture {
            origin: gpui::point(gpui::px(200.), gpui::px(200.)),
            rect: [100., 100., 560., 370.],
            resize: false,
        };
        let mid = meeting_rect_at(&gesture, gpui::point(gpui::px(240.), gpui::px(230.)), (1200., 900.));
        assert_eq!(mid, [140., 130., 560., 370.]);
        let end = meeting_rect_at(&gesture, gpui::point(gpui::px(300.), gpui::px(290.)), (1200., 900.));
        assert_eq!(end, [200., 190., 560., 370.]);
        // Même formule en redimensionnement : le delta va à la taille, pas à
        // la position.
        let resize = MeetingGesture {
            origin: gpui::point(gpui::px(500.), gpui::px(500.)),
            rect: [100., 100., 560., 370.],
            resize: true,
        };
        let grown = meeting_rect_at(&resize, gpui::point(gpui::px(540.), gpui::px(530.)), (1200., 900.));
        assert_eq!(grown, [100., 100., 600., 400.]);
        // Et le débordement reste ramené dans la fenêtre par `fit_rect`.
        let clamped = meeting_rect_at(&gesture, gpui::point(gpui::px(2000.), gpui::px(2000.)), (1200., 900.));
        assert_eq!(clamped, [1200. - 568., 900. - 378., 560., 370.]);
    }

    #[test]
    fn le_rectangle_reste_dans_la_fenetre_et_garde_une_taille_utile() {
        let fitted = super::fit_rect([900., 700., 560., 370.], (1000., 800.));
        assert_eq!(fitted[2], 560.);
        assert_eq!(fitted[3], 370.);
        assert!(fitted[0] <= 1000. - 560. - 8.);
        assert!(fitted[1] <= 800. - 370. - 8.);
        let tiny = super::fit_rect([0., 0., 40., 30.], (1000., 800.));
        assert_eq!(tiny[2], 200.);
        assert_eq!(tiny[3], 150.);
    }
}
