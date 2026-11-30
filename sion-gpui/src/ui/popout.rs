use super::*;

/// Taille de l'incrustation agrandie (double-clic), comme le PiP Tauri.
pub(super) const PIP_LARGE: (f32, f32) = (768., 432.);
/// Taille normale d'une incrustation à une seule tuile.
pub(super) const PIP_NORMAL: (f32, f32) = (480., 270.);
/// Cadence maximale d'envoi du pointeur depuis l'incrustation (30 par
/// seconde, comme le PiP Tauri).
const CURSOR_TX_INTERVAL: Duration = Duration::from_millis(33);
/// Sans mouvement pendant cinq secondes, le pointeur distant est masqué.
const CURSOR_IDLE: Duration = Duration::from_secs(5);

/// Une fenêtre secondaire sert deux usages : l'incrustation système (PiP,
/// avec boutons et souris partagée) ou la fenêtre détachée, qui ne garde que
/// le plein écran.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PopoutKind {
    Pip,
    #[cfg(all(debug_assertions, feature = "native-voice"))]
    Detached,
}

/// Un flux affiché dans une fenêtre secondaire.
#[derive(Clone)]
pub(super) struct PopoutTile {
    pub key: String,
    pub name: String,
    pub frame: Option<Arc<RenderImage>>,
    /// Flux suspendu par le budget : la tuile reste, sans pixels.
    pub suspended: bool,
    /// Rectangle de la tuile dans la fenêtre, rempli par un `canvas` au
    /// rendu : un canvas non absolu mesure 0×0 et le pointeur ne partirait
    /// jamais. Une cellule par tuile, partagée entre rendu et souris.
    pub bounds: Rc<RefCell<Option<Bounds<Pixels>>>>,
}

/// Accès au moteur voix depuis une fenêtre secondaire. Des closures plutôt
/// qu'un `Arc<VoiceService>` : `popout` reste compilable sans la feature
/// `native-voice`, même si l'incrustation n'existe alors pas.
#[derive(Clone)]
pub(super) struct PipCursor {
    pub publish: Arc<dyn Fn(String, String, f32, f32) + Send + Sync>,
    pub hide: Arc<dyn Fn(String) + Send + Sync>,
}

/// Fenêtre détachée ou incrustation système. Une seule tuile en vue simple ;
/// en mosaïque, l'incrustation reprend tous les partages de la grille.
pub(super) struct VideoPopout {
    tiles: Vec<PopoutTile>,
    kind: PopoutKind,
    /// Application propriétaire, pour lire le son et retirer les clés de
    /// `pips` au retour.
    app: Option<WeakEntity<SionApp>>,
    /// Fenêtre principale, remise au premier plan par le bouton maison.
    main_window: Option<AnyWindowHandle>,
    cursor: Option<PipCursor>,
    /// Nom publié avec le pointeur : pseudo, sinon identifiant.
    cursor_name: String,
    /// Flux focalisé : porte le son et la souris de l'incrustation.
    focus: Option<String>,
    /// Son du flux focalisé, recopié depuis l'application : un rendu ne peut
    /// pas lire `SionApp` (la fenêtre s'ouvre pendant que l'application est
    /// encore empruntée). Rafraîchi à l'ouverture, à la bascule, au changement
    /// de focus et à chaque trame reçue.
    muted: bool,
    cursor_enabled: bool,
    last_cursor_tx: Option<Instant>,
    cursor_shown: bool,
    /// Dernier point publié, ou « hide » : diagnostic du harnais.
    last_cursor: Option<String>,
    cursor_generation: u64,
    cursor_timeout_armed: bool,
    /// Double-clic : taille agrandie et taille normale à restaurer.
    large: bool,
    normal_size: Size<Pixels>,
}

impl VideoPopout {
    /// Fenêtre détachée : le seul bouton plein écran, comportement inchangé.
    #[cfg(all(debug_assertions, feature = "native-voice"))]
    pub(super) fn new(tiles: Vec<PopoutTile>) -> Self {
        let focus = default_focus(tiles.iter().map(|tile| &tile.key));
        Self {
            tiles,
            kind: PopoutKind::Detached,
            app: None,
            main_window: None,
            cursor: None,
            cursor_name: String::new(),
            focus,
            muted: false,
            cursor_enabled: false,
            last_cursor_tx: None,
            cursor_shown: false,
            last_cursor: None,
            cursor_generation: 0,
            cursor_timeout_armed: false,
            large: false,
            normal_size: size(px(PIP_NORMAL.0), px(PIP_NORMAL.1)),
        }
    }

    /// Incrustation système : mêmes commandes que le PiP natif de Tauri.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new_pip(
        tiles: Vec<PopoutTile>,
        focus: Option<String>,
        app: WeakEntity<SionApp>,
        main_window: AnyWindowHandle,
        cursor: PipCursor,
        cursor_name: String,
        muted: bool,
        large: bool,
        normal_size: Size<Pixels>,
    ) -> Self {
        let focus = focus
            .filter(|key| tiles.iter().any(|tile| &tile.key == key))
            .or_else(|| default_focus(tiles.iter().map(|tile| &tile.key)));
        Self {
            tiles,
            kind: PopoutKind::Pip,
            app: Some(app),
            main_window: Some(main_window),
            cursor: Some(cursor),
            cursor_name,
            focus,
            muted,
            cursor_enabled: false,
            last_cursor_tx: None,
            cursor_shown: false,
            last_cursor: None,
            cursor_generation: 0,
            cursor_timeout_armed: false,
            large,
            normal_size,
        }
    }

    /// Première image, pour les diagnostics.
    #[cfg(all(debug_assertions, feature = "native-voice"))]
    pub(super) fn frame(&self) -> Option<&Arc<RenderImage>> {
        self.tiles.iter().find_map(|tile| tile.frame.as_ref())
    }

    pub(super) fn set_frame(
        &mut self,
        key: &str,
        frame: Arc<RenderImage>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tile) = self.tiles.iter_mut().find(|tile| tile.key == key) else {
            return;
        };
        if let Some(old) = tile.frame.replace(frame) {
            // Each window owns a separate atlas. Dropping the main window's
            // copy does not release frames painted in this secondary window.
            let _ = window.drop_image(old);
        }
        tile.suspended = false;
        cx.notify();
    }

    /// Resynchronise la même fenêtre avec une nouvelle liste de flux : un
    /// flux ajouté apparaît, un flux retiré est oublié et son image libérée,
    /// le focus explicite est conservé s'il existe encore. Aucune seconde
    /// fenêtre n'est ouverte pour un changement de focus ou une arrivée.
    pub(super) fn sync_tiles(
        &mut self,
        tiles: Vec<PopoutTile>,
        focus: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.kind != PopoutKind::Pip || tiles.is_empty() {
            return;
        }
        let keys: Vec<String> = tiles.iter().map(|tile| tile.key.clone()).collect();
        let previous: Vec<PopoutTile> = std::mem::take(&mut self.tiles);
        let mut next = Vec::with_capacity(tiles.len());
        for mut tile in tiles {
            if let Some(old) = previous.iter().find(|old| old.key == tile.key) {
                // L'image réellement peinte dans cette fenêtre reste la
                // référence : `set_frame` la remplace à la prochaine trame.
                // Un flux désormais suspendu perd son image dans cet atlas.
                if tile.suspended {
                    if let Some(frame) = old.frame.clone() {
                        let _ = window.drop_image(frame);
                    }
                    tile.frame = None;
                } else {
                    tile.frame = old.frame.clone();
                }
                tile.bounds = old.bounds.clone();
            }
            next.push(tile);
        }
        for old in previous {
            if !keys.iter().any(|key| key == &old.key) {
                if let Some(frame) = old.frame {
                    let _ = window.drop_image(frame);
                }
            }
        }
        self.tiles = next;
        let wanted = focus.filter(|key| keys.iter().any(|wanted| wanted == key));
        let next_focus = wanted.or_else(|| default_focus(keys.iter()));
        if self.focus != next_focus {
            self.hide_cursor();
            self.cursor_enabled = false;
            self.cursor_generation = self.cursor_generation.wrapping_add(1);
            if let Some(key) = next_focus.clone() {
                self.refresh_muted_later(&key, cx);
            }
        }
        self.focus = next_focus;
        cx.notify();
    }

    /// Retire un flux terminé ; vrai quand la fenêtre n'a plus rien à
    /// montrer et doit se fermer.
    pub(super) fn remove(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.tiles.retain_mut(|tile| {
            if tile.key != key {
                return true;
            }
            if let Some(old) = tile.frame.take() {
                let _ = window.drop_image(old);
            }
            false
        });
        self.pip_stream_removed(key, cx);
        if self.tiles.is_empty() {
            // Dernier flux : la fenêtre va se fermer, garder sa géométrie.
            self.save_geometry(window, cx);
        }
        cx.notify();
        self.tiles.is_empty()
    }

    /// Le flux focalisé disparaît : revenir au premier partage d'écran et
    /// couper la souris, comme `configure` côté Tauri.
    fn pip_stream_removed(&mut self, key: &str, cx: &mut Context<Self>) {
        if self.kind != PopoutKind::Pip || self.focus.as_deref() != Some(key) {
            return;
        }
        self.hide_cursor();
        self.cursor_enabled = false;
        self.focus = default_focus(self.tiles.iter().map(|tile| &tile.key));
        cx.notify();
    }

    // ── Commandes de l'incrustation ────────────────────────────────────────

    /// Recopie l'état du son pour le flux focalisé (une trame vient
    /// d'arriver, ou le focus change).
    pub(super) fn set_share_muted(&mut self, key: &str, muted: bool, cx: &mut Context<Self>) {
        if self.focus.as_deref() == Some(key) && self.muted != muted {
            self.muted = muted;
            cx.notify();
        }
    }

    /// Après un changement de focus, relit le son du nouveau flux une fois
    /// l'application libre (le clic peut venir du harnais qui la tient).
    fn refresh_muted_later(&self, key: &str, cx: &mut Context<Self>) {
        let (Some(app), view) = (self.app.clone(), cx.weak_entity()) else {
            return;
        };
        let key = key.to_owned();
        cx.defer(move |cx| {
            if let Ok(muted) = app.read_with(cx, |app, _| app.share_audio(&key).0) {
                let _ = view.update(cx, |this, cx| this.set_share_muted(&key, muted, cx));
            }
        });
    }

    /// Même bascule que le bouton de la tuile du panneau. L'état local est
    /// mis à jour tout de suite ; l'écriture dans l'application est différée
    /// pour ne jamais l'emprunter pendant qu'elle est déjà mise à jour (cas
    /// du harnais, qui tient `SionApp` pendant toute la commande).
    pub(super) fn toggle_share_mute(&mut self, cx: &mut Context<Self>) {
        let (Some(key), Some(app)) = (self.focus.clone(), self.app.clone()) else {
            return;
        };
        let wanted = !self.muted;
        self.muted = wanted;
        cx.defer(move |cx| {
            let _ = app.update(cx, |app, cx| app.set_share_mute(&key, wanted, cx));
        });
        cx.notify();
    }

    /// Bascule « ma souris est partagée ». Toujours coupée au départ et à
    /// chaque changement de flux, comme le PiP Tauri.
    pub(super) fn toggle_cursor(&mut self, cx: &mut Context<Self>) {
        if self.cursor_enabled {
            self.cursor_enabled = false;
            self.hide_cursor();
        } else {
            self.cursor_enabled = true;
            self.last_cursor_tx = None;
            self.cursor_generation = self.cursor_generation.wrapping_add(1);
            self.arm_cursor_timeout(cx);
        }
        cx.notify();
    }

    /// Mouvement de souris dans la fenêtre : convertit la position de la
    /// tuile en coordonnées normalisées sur la zone image.
    fn cursor_over_tile(&mut self, key: &str, position: Point<Pixels>, cx: &mut Context<Self>) {
        if !self.cursor_enabled || self.kind != PopoutKind::Pip {
            return;
        }
        let Some(tile) = self.tiles.iter().find(|tile| tile.key == key) else {
            return;
        };
        let Some(bounds) = *tile.bounds.borrow() else {
            return;
        };
        let local = (
            f32::from(position.x - bounds.origin.x),
            f32::from(position.y - bounds.origin.y),
        );
        self.publish_tile_cursor(key, local, cx);
    }

    /// Cœur partagé entre le vrai mouvement et le harnais (`pip-move`).
    fn publish_tile_cursor(&mut self, key: &str, local: (f32, f32), cx: &mut Context<Self>) {
        let Some(focus) = self.focus.clone() else {
            return;
        };
        if self.kind != PopoutKind::Pip
            || !self.cursor_enabled
            || focus != key
            || !supports_share_controls(Some(&focus))
        {
            return;
        }
        // Lire la géométrie de la tuile avant toute mutation : l'emprunt de
        // `self.tiles` doit se terminer avant d'armer le minuteur.
        let (size, frame) = {
            let Some(tile) = self.tiles.iter().find(|tile| tile.key == key) else {
                return;
            };
            let Some(bounds) = *tile.bounds.borrow() else {
                return;
            };
            let size = (f32::from(bounds.size.width), f32::from(bounds.size.height));
            let frame = tile
                .frame
                .as_ref()
                .map(|frame| {
                    let frame = frame.size(0);
                    (frame.width.0 as f32, frame.height.0 as f32)
                })
                .unwrap_or((0., 0.));
            (size, frame)
        };
        let now = Instant::now();
        if let Some(last) = self.last_cursor_tx {
            if now.duration_since(last) < CURSOR_TX_INTERVAL {
                return;
            }
        }
        self.last_cursor_tx = Some(now);
        self.cursor_generation = self.cursor_generation.wrapping_add(1);
        self.arm_cursor_timeout(cx);
        let Some((x, y)) = normalise_content_point(local, size, frame) else {
            // Barres noires : pas de pointeur distant, mais un `hide` une
            // seule fois pour ne pas laisser de flèche fantôme.
            self.hide_cursor();
            return;
        };
        if let Some(cursor) = self.cursor.clone() {
            (cursor.publish)(focus, self.cursor_name.clone(), x, y);
        }
        self.cursor_shown = true;
        self.last_cursor = Some(format!("{x:.3},{y:.3}"));
    }

    /// Masque le pointeur distant une seule fois tant qu'il est visible.
    fn hide_cursor(&mut self) {
        if !self.cursor_shown {
            return;
        }
        self.cursor_shown = false;
        self.cursor_generation = self.cursor_generation.wrapping_add(1);
        if let (Some(key), Some(cursor)) = (self.focus.clone(), self.cursor.clone()) {
            (cursor.hide)(key);
        }
        self.last_cursor = Some("hide".into());
    }

    fn cursor_left_tile(&mut self) {
        if self.kind == PopoutKind::Pip {
            self.hide_cursor();
        }
    }

    /// Arme le masquage après cinq secondes sans mouvement. Un compteur de
    /// génération évite qu'un ancien réveil masque un pointeur récent.
    fn arm_cursor_timeout(&mut self, cx: &mut Context<Self>) {
        if self.cursor_timeout_armed || !self.cursor_enabled {
            return;
        }
        self.cursor_timeout_armed = true;
        let generation = self.cursor_generation;
        cx.spawn(async move |view, cx| {
            cx.background_executor().timer(CURSOR_IDLE).await;
            let _ = view.update(cx, |this, cx| this.cursor_idle(generation, cx));
        })
        .detach();
    }

    fn cursor_idle(&mut self, generation: u64, cx: &mut Context<Self>) {
        self.cursor_timeout_armed = false;
        if !self.cursor_enabled {
            return;
        }
        if generation == self.cursor_generation {
            self.hide_cursor();
        } else {
            self.arm_cursor_timeout(cx);
        }
    }

    /// Double-clic sur une tuile : en mosaïque, focalise la tuile visée ;
    /// sinon agrandit ou rétablit l'incrustation.
    pub(super) fn tile_double_click(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.kind != PopoutKind::Pip {
            return;
        }
        self.hide_cursor();
        if self.tiles.len() > 1 && self.focus.as_deref() != Some(key) {
            self.focus = Some(key.to_owned());
            self.cursor_enabled = false;
            self.cursor_generation = self.cursor_generation.wrapping_add(1);
            self.refresh_muted_later(key, cx);
            // Le budget doit connaître ce choix : un flux suspendu sélectionné
            // dans le PiP est réadmis par le plan, sans boucle de rendu (la
            // demande n'est poussée qu'ici, sur un vrai changement de focus).
            if let Some(app) = self.app.clone() {
                let key = key.to_owned();
                cx.defer(move |cx| {
                    let _ = app.update(cx, |app, cx| {
                        app.pip_focus = Some(key);
                        app.sync_video_view();
                        cx.notify();
                    });
                });
            }
            cx.notify();
            return;
        }
        self.toggle_large(window, cx);
    }

    fn toggle_large(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.large {
            let current = window.viewport_size();
            if f32::from(current.width) > 1. && f32::from(current.height) > 1. {
                self.normal_size = current;
            }
            self.large = true;
            window.resize(size(px(PIP_LARGE.0), px(PIP_LARGE.1)));
        } else {
            self.large = false;
            window.resize(self.normal_size);
        }
        self.hide_cursor();
        self.save_geometry(window, cx);
        cx.notify();
    }

    /// Bouton maison : la fenêtre principale reprend le premier plan, le PiP
    /// se ferme et ses clés quittent `pips` pour que les tuiles reviennent.
    /// Tout ce qui touche l'application est différé : le harnais exécute
    /// cette méthode pendant qu'il tient déjà `SionApp`.
    pub(super) fn back_to_sion(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.hide_cursor();
        self.save_geometry(window, cx);
        let keys: Vec<String> = self.tiles.iter().map(|tile| tile.key.clone()).collect();
        let (app, main_window) = (self.app.clone(), self.main_window);
        cx.defer(move |cx| {
            if let Some(app) = app {
                let _ = app.update(cx, |app, cx| {
                    for key in &keys {
                        app.pips.remove(key);
                    }
                    app.sync_video_view();
                    cx.notify();
                });
            }
            if let Some(main) = main_window {
                let _ = main.update(cx, |_, window, _| window.activate_window());
            }
        });
        window.remove_window();
    }

    pub(super) fn save_geometry(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(app) = self.app.clone() else {
            return;
        };
        let bounds = window.bounds();
        let origin = [f32::from(bounds.origin.x), f32::from(bounds.origin.y)];
        let normal = if self.large {
            self.normal_size
        } else {
            window.viewport_size()
        };
        let normal = [f32::from(normal.width), f32::from(normal.height)];
        let large = self.large;
        // Différé : appelé aussi depuis le routage des trames, où
        // l'application est déjà empruntée par `receive_voice`.
        cx.defer(move |cx| {
            let _ = app.update(cx, |app, _| {
                app.remember_pip_geometry(origin, normal, large)
            });
        });
    }

    /// Diagnostic pour le harnais : état des commandes et dernier pointeur.
    /// N'utilise que l'état recopié : le rapport est produit pendant que
    /// l'application hôte est empruntée par le gestionnaire de commande.
    #[cfg(all(debug_assertions, feature = "native-voice"))]
    pub(super) fn pip_status(&self, window: &Window, _cx: &mut Context<Self>) -> Value {
        let size = window.viewport_size();
        let tiles: Vec<Value> = self
            .tiles
            .iter()
            .map(|tile| {
                json!({
                    "key": tile.key,
                    "has_frame": tile.frame.is_some(),
                    "suspended": tile.suspended,
                })
            })
            .collect();
        json!({
            "cursor_enabled": self.cursor_enabled,
            "muted": self.muted,
            "focus": self.focus,
            "share_controls": self.focus.is_some() && supports_share_controls(self.focus.as_deref()),
            "large": self.large,
            "tiles": tiles,
            "window": [u32::from(size.width), u32::from(size.height)],
            "last_cursor": self.last_cursor,
        })
    }

    // ── Entrées du harnais (mêmes méthodes que les clics) ─────────────────

    #[cfg(all(debug_assertions, feature = "native-voice"))]
    pub(super) fn preview_toggle_mute(&mut self, cx: &mut Context<Self>) {
        self.toggle_share_mute(cx);
    }

    #[cfg(all(debug_assertions, feature = "native-voice"))]
    pub(super) fn preview_toggle_cursor(&mut self, cx: &mut Context<Self>) {
        self.toggle_cursor(cx);
    }

    /// `x`/`y` normalisés dans la tuile, comme un mouvement réel.
    #[cfg(all(debug_assertions, feature = "native-voice"))]
    pub(super) fn preview_move(
        &mut self,
        key: &str,
        x: f32,
        y: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let bounds = self
            .tiles
            .iter()
            .find(|tile| tile.key == key)
            .and_then(|tile| *tile.bounds.borrow());
        let (w, h) = match bounds {
            Some(bounds) => (f32::from(bounds.size.width), f32::from(bounds.size.height)),
            // Premier rendu pas encore passé : la fenêtre fait foi pour une
            // incrustation à une tuile.
            None => {
                let viewport = window.viewport_size();
                (f32::from(viewport.width), f32::from(viewport.height))
            }
        };
        self.publish_tile_cursor(key, (x.clamp(0., 1.) * w, y.clamp(0., 1.) * h), cx);
    }

    #[cfg(all(debug_assertions, feature = "native-voice"))]
    pub(super) fn preview_double_click(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.tile_double_click(key, window, cx);
    }

    #[cfg(all(debug_assertions, feature = "native-voice"))]
    pub(super) fn preview_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.back_to_sion(window, cx);
    }

    /// Le budget a suspendu ce flux : on détruit l'image de CET atlas, mais
    /// la tuile, le focus et la sélection restent. Le placeholder prend la
    /// place de la dernière image au rendu suivant.
    pub(super) fn clear_frame(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tile) = self.tiles.iter_mut().find(|tile| tile.key == key) else {
            return;
        };
        tile.suspended = true;
        if let Some(old) = tile.frame.take() {
            let _ = window.drop_image(old);
        }
        cx.notify();
    }

    fn is_pip(&self) -> bool {
        self.kind == PopoutKind::Pip
    }

    // ── Rendu ─────────────────────────────────────────────────────────────

    /// Tuiles en grille : deux par rangée, comme la mosaïque du panneau.
    fn tiles_grid(&mut self, cx: &mut Context<Self>) -> Div {
        let multiple = self.tiles.len() > 1;
        let tile = |tile: &PopoutTile, cx: &mut Context<Self>| {
            let key = tile.key.clone();
            let cell = tile.bounds.clone();
            let element = div()
                .relative()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .h_full()
                .overflow_hidden()
                .when(multiple, |d| d.rounded(px(6.)))
                .bg(rgb(0x08090d))
                .flex()
                .items_center()
                .justify_center()
                // Le canvas doit être absolu : sinon il mesure 0×0 et le
                // pointeur ne peut pas être normalisé sur la zone image.
                .child(
                    canvas(
                        move |bounds, _, _| {
                            *cell.borrow_mut() = Some(bounds);
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
                .children(tile.frame.as_ref().map(|frame| {
                    img(frame.clone())
                        .size_full()
                        .object_fit(ObjectFit::ScaleDown)
                }))
                // Flux sans pixels (première image attendue ou suspension de
                // budget) : la tuile reste, avec un texte localisé.
                .when(tile.frame.is_none(), |d| {
                    d.child(
                        div()
                            .id(SharedString::from(format!("popout-placeholder-{key}")))
                            .flex()
                            .items_center()
                            .justify_center()
                            .px(px(8.))
                            .text_size(px(11.))
                            .text_color(rgb(0xbfc4cc))
                            .child(if tile.suspended {
                                t("gpui.ui.video_suspended")
                            } else {
                                t("gpui.ui.meeting_waiting_frame")
                            }),
                    )
                })
                // En grille, le nom distingue les partages.
                .when(multiple, |d| {
                    d.child(
                        div()
                            .absolute()
                            .bottom_1()
                            .left_1()
                            .px(px(6.))
                            .py(px(1.))
                            .rounded(px(4.))
                            .bg(rgba(0x000000aa))
                            .text_color(rgb(0xffffff))
                            .text_size(px(10.))
                            .child(tile.name.clone()),
                    )
                })
                .id(SharedString::from(format!("popout-tile-{key}")))
                .on_hover(cx.listener(|this, hovered: &bool, _, _| {
                    if !*hovered {
                        this.cursor_left_tile();
                    }
                }))
                .on_mouse_move(cx.listener({
                    let key = key.clone();
                    move |this, event: &MouseMoveEvent, _, cx| {
                        this.cursor_over_tile(&key, event.position, cx);
                    }
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        // Double-clic : agrandir, ou focaliser une tuile.
                        if event.click_count == 2 {
                            this.tile_double_click(&key, window, cx);
                        }
                    }),
                );
            element
        };
        let mut grid = div()
            .size_full()
            .flex()
            .flex_col()
            .when(multiple, |d| d.gap(px(4.)).p(px(4.)));
        for pair in self.tiles.chunks(2) {
            let mut row = div().flex_1().min_h_0().w_full().flex().gap(px(4.));
            for item in pair {
                row = row.child(tile(item, cx));
            }
            grid = grid.child(row);
        }
        grid
    }

    /// Fenêtre détachée : image et bouton plein écran, rien d'autre.
    fn render_window(&mut self, window: &Window, cx: &mut Context<Self>) -> Div {
        div()
            .size_full()
            .relative()
            .bg(rgb(0x08090d))
            .child(self.tiles_grid(cx))
            // Depuis la fenêtre aussi : même bascule plein écran qu'en
            // tuile, mais appliquée à cette fenêtre.
            .child(
                // Sur fond noir, une icône noire ne se voit pas : la pastille
                // et la couleur blanche sont ce qui rend le bouton lisible.
                div()
                    .id("popout-fullscreen")
                    .absolute()
                    .top_2()
                    .right_2()
                    .p(px(5.))
                    .rounded(px(8.))
                    .bg(rgba(0x000000aa))
                    .text_color(rgb(0xffffff))
                    .opacity(0.75)
                    .hover(|style| style.opacity(1.))
                    .child(Icon::new(IconName::Maximize).size(px(16.)))
                    .on_mouse_down(MouseButton::Left, move |_, window, _| {
                        window.toggle_fullscreen();
                    }),
            )
            .when(window.is_fullscreen(), |d| {
                d.child(
                    div()
                        .absolute()
                        .bottom_1()
                        .left_1()
                        .text_size(px(10.))
                        .text_color(rgb(0xffffff))
                        .child(t("gpui.ui.press_escape_to_exit")),
                )
            })
    }

    /// Incrustation système : pastille de commandes en haut à droite, une
    /// seule rangée, et la souris publiée sur la tuile focalisée.
    fn render_pip(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let controls = self.pip_controls(window, cx);
        div()
            .size_full()
            .relative()
            .bg(rgb(0x08090d))
            .child(self.tiles_grid(cx))
            .child(controls)
            .when(window.is_fullscreen(), |d| {
                d.child(
                    div()
                        .absolute()
                        .bottom_1()
                        .left_1()
                        .text_size(px(10.))
                        .text_color(rgb(0xffffff))
                        .child(t("gpui.ui.press_escape_to_exit")),
                )
            })
    }

    fn pip_controls(&mut self, window: &Window, cx: &mut Context<Self>) -> Div {
        let muted = self.muted;
        let cursor_enabled = self.cursor_enabled;
        let share_controls = self.focus.is_some() && supports_share_controls(self.focus.as_deref());
        let fullscreen = window.is_fullscreen();
        // Style de la pastille de tuile : fond noir translucide, coins
        // arrondis, icônes blanches de 16 px dans des cibles de 24 px.
        let bouton = |id: &'static str, icon: IconName, actif: bool, tip: &'static str| {
            div()
                .id(id)
                .size(px(24.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.))
                .cursor_pointer()
                .when(actif, |d| d.bg(rgba(0xffffff33)))
                .hover(|style| style.bg(rgba(0xffffff22)))
                .child(Icon::new(icon).size(px(16.)))
                .tooltip(move |window, cx| {
                    gpui_component::tooltip::Tooltip::new(t(tip)).build(window, cx)
                })
        };
        let mut pill = div()
            .absolute()
            .top_2()
            .right_2()
            .flex()
            .items_center()
            .gap(px(4.))
            .p(px(4.))
            .rounded(px(10.))
            .bg(rgba(0x000000aa))
            .text_color(rgb(0xffffff));
        if share_controls {
            pill = pill
                .child(
                    bouton(
                        "pip-mute",
                        if muted {
                            IconName::VolumeOff
                        } else {
                            IconName::Volume2
                        },
                        muted,
                        if muted {
                            "gpui.ui.unmute_share_audio"
                        } else {
                            "gpui.ui.mute_share_audio"
                        },
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| this.toggle_share_mute(cx)),
                    ),
                )
                .child(
                    bouton(
                        "pip-cursor",
                        if cursor_enabled {
                            IconName::Mouse
                        } else {
                            IconName::MouseOff
                        },
                        cursor_enabled,
                        if cursor_enabled {
                            "gpui.ui.my_cursor_shown"
                        } else {
                            "gpui.ui.my_cursor_hidden"
                        },
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| this.toggle_cursor(cx)),
                    ),
                )
                .child(div().w(px(1.)).h(px(16.)).bg(rgba(0xffffff33)));
        }
        pill = pill
            .child(
                bouton("pip-back", IconName::House, false, "gpui.ui.back_to_sion").on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| this.back_to_sion(window, cx)),
                ),
            )
            .child(
                bouton(
                    "pip-fullscreen",
                    IconName::Maximize,
                    fullscreen,
                    "gpui.ui.fullscreen",
                )
                .on_mouse_down(MouseButton::Left, move |_, window, _| {
                    window.toggle_fullscreen();
                }),
            );
        pill
    }
}

impl Render for VideoPopout {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.is_pip() {
            self.render_pip(window, cx).into_any_element()
        } else {
            self.render_window(window, cx).into_any_element()
        }
    }
}

/// Aucun flux focalisé au départ : le premier partage d'écran, sinon la
/// première tuile. Une caméra ne peut pas porter le son ni la souris du
/// partage, d'où sa priorité basse.
pub(super) fn default_focus<'a>(keys: impl Iterator<Item = &'a String>) -> Option<String> {
    let mut first = None;
    for key in keys {
        if first.is_none() {
            first = Some(key.clone());
        }
        if !key.starts_with("camera:") {
            return Some(key.clone());
        }
    }
    first
}

/// Une caméra n'a ni son de partage ni pointeur publié.
fn supports_share_controls(key: Option<&str>) -> bool {
    !key.is_some_and(|key| key.starts_with("camera:"))
}

/// Convertit un point de la tuile (pixels) en coordonnées normalisées sur la
/// zone image visible. `ScaleDown` n'agrandit pas : l'échelle est plafonnée à
/// 1, et les bandes noires (letterbox) ne produisent aucun pointeur.
fn normalise_content_point(
    point_in_tile: (f32, f32),
    tile: (f32, f32),
    frame: (f32, f32),
) -> Option<(f32, f32)> {
    let (tile_w, tile_h) = tile;
    let (frame_w, frame_h) = frame;
    if tile_w <= 0. || tile_h <= 0. || frame_w <= 0. || frame_h <= 0. {
        return None;
    }
    let scale = (tile_w / frame_w).min(tile_h / frame_h).min(1.0);
    let width = frame_w * scale;
    let height = frame_h * scale;
    let left = (tile_w - width) / 2.0;
    let top = (tile_h - height) / 2.0;
    if point_in_tile.0 < left
        || point_in_tile.0 >= left + width
        || point_in_tile.1 < top
        || point_in_tile.1 >= top + height
    {
        return None;
    }
    Some((
        ((point_in_tile.0 - left) / width).clamp(0.0, 1.0),
        ((point_in_tile.1 - top) / height).clamp(0.0, 1.0),
    ))
}

/// Ramène une position restaurée au coin d'écran le plus proche (seuil de
/// 48 px, comme `snap_pos_to_corner` du PiP Tauri). Le compositeur reste
/// maître du placement : sous Wayland la position peut être ignorée.
pub(super) fn snap_to_corner(
    origin: Point<Pixels>,
    size: Size<Pixels>,
    display_bounds: Bounds<Pixels>,
) -> Point<Pixels> {
    const CORNER_NEAR: f32 = 48.;
    let left = f32::from(display_bounds.origin.x);
    let top = f32::from(display_bounds.origin.y);
    let right = f32::from(display_bounds.origin.x + display_bounds.size.width - size.width);
    let bottom = f32::from(display_bounds.origin.y + display_bounds.size.height - size.height);
    let x = f32::from(origin.x);
    let y = f32::from(origin.y);
    let near_x = if (x - left).abs() <= CORNER_NEAR {
        left
    } else if (x - right).abs() <= CORNER_NEAR {
        right
    } else {
        x
    };
    let near_y = if (y - top).abs() <= CORNER_NEAR {
        top
    } else if (y - bottom).abs() <= CORNER_NEAR {
        bottom
    } else {
        y
    };
    point(px(near_x), px(near_y))
}

#[cfg(test)]
mod tests {
    use super::{default_focus, normalise_content_point, snap_to_corner, supports_share_controls};
    use gpui::{Bounds, Point, point, px, size};

    fn proche(a: Point<gpui::Pixels>, b: Point<gpui::Pixels>) -> bool {
        (f32::from(a.x) - f32::from(b.x)).abs() < 0.01
            && (f32::from(a.y) - f32::from(b.y)).abs() < 0.01
    }

    #[test]
    fn pointeur_centre_et_letterbox_ignores() {
        // 16:9 dans 16:9 : le centre tombe au centre.
        let (x, y) = normalise_content_point((240., 135.), (480., 270.), (1920., 1080.)).unwrap();
        assert!((x - 0.5).abs() < 1e-4 && (y - 0.5).abs() < 1e-4);

        // Source 4:1 dans une tuile carrée : bandes noires en haut et en bas.
        assert_eq!(
            normalise_content_point((200., 200.), (400., 400.), (800., 200.)),
            Some((0.5, 0.5))
        );
        assert_eq!(
            normalise_content_point((200., 40.), (400., 400.), (800., 200.)),
            None
        );

        // Source haute dans une tuile large : bandes noires à gauche et à droite.
        assert_eq!(
            normalise_content_point((200., 100.), (400., 200.), (200., 400.)),
            Some((0.5, 0.5))
        );
        assert_eq!(
            normalise_content_point((40., 100.), (400., 200.), (200., 400.)),
            None
        );

        // Aucune coordonnée hors [0, 1] : un point sur le bord reste borné.
        assert_eq!(
            normalise_content_point((0., 0.), (480., 270.), (1920., 1080.)),
            Some((0., 0.))
        );
    }

    #[test]
    fn pointeur_ne_grandit_jamais_une_petite_source() {
        // Source 100×100 dans une tuile 1000×1000 : `ScaleDown` la centre sans
        // l'agrandir, donc les coins de la tuile sont hors image.
        assert_eq!(
            normalise_content_point((0., 0.), (1000., 1000.), (100., 100.)),
            None
        );
        assert_eq!(
            normalise_content_point((500., 500.), (1000., 1000.), (100., 100.)),
            Some((0.5, 0.5))
        );
        let (x, _) = normalise_content_point((475., 500.), (1000., 1000.), (100., 100.)).unwrap();
        assert!((x - 0.25).abs() < 1e-4);
    }

    #[test]
    fn geometrie_restauree_accroche_aux_quatre_coins() {
        let ecran = Bounds::new(point(px(0.), px(0.)), size(px(1920.), px(1080.)));
        let taille = size(px(480.), px(270.));
        let coin = point(px(1920. - 480.), px(1080. - 270.));
        // Près de chaque coin : la position colle au coin.
        assert!(proche(
            snap_to_corner(point(px(10.), px(20.)), taille, ecran),
            point(px(0.), px(0.))
        ));
        assert!(proche(
            snap_to_corner(point(px(1450.), px(10.)), taille, ecran),
            point(px(1440.), px(0.))
        ));
        assert!(proche(
            snap_to_corner(point(px(20.), px(800.)), taille, ecran),
            point(px(0.), px(810.))
        ));
        assert!(proche(
            snap_to_corner(point(px(1435.), px(805.)), taille, ecran),
            coin
        ));
        // Loin des coins : position conservée.
        assert!(proche(
            snap_to_corner(point(px(500.), px(300.)), taille, ecran),
            point(px(500.), px(300.))
        ));
        // Écran à origine négative (moniteur à gauche du principal).
        let gauche = Bounds::new(point(px(-1920.), px(0.)), size(px(1920.), px(1080.)));
        assert!(proche(
            snap_to_corner(point(px(-1910.), px(800.)), taille, gauche),
            point(px(-1920.), px(810.))
        ));
    }

    #[test]
    fn focus_par_defaut_ignore_les_cameras() {
        let cles: Vec<String> = ["camera:@alice:sion", "@alice:sion"]
            .iter()
            .map(|key| key.to_string())
            .collect();
        assert_eq!(default_focus(cles.iter()).as_deref(), Some("@alice:sion"));

        let cameras: Vec<String> = ["camera:@alice:sion", "camera:@bob:sion"]
            .iter()
            .map(|key| key.to_string())
            .collect();
        assert_eq!(
            default_focus(cameras.iter()).as_deref(),
            Some("camera:@alice:sion")
        );
        assert_eq!(default_focus(std::iter::empty::<&String>()), None);
    }

    #[test]
    fn son_et_souris_masques_pour_une_camera() {
        assert!(!supports_share_controls(Some("camera:@alice:sion")));
        assert!(!supports_share_controls(Some("camera:local-preview")));
        assert!(supports_share_controls(Some("@alice:sion")));
        assert!(supports_share_controls(None));
    }
}
