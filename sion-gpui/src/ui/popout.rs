use super::*;

/// Size of the enlarged overlay (double click).
pub(super) const PIP_LARGE: (f32, f32) = (768., 432.);
/// Normal size of an overlay with a single tile.
pub(super) const PIP_NORMAL: (f32, f32) = (480., 270.);
/// Highest sending rate of the pointer from the overlay (30 per second).
const CURSOR_TX_INTERVAL: Duration = Duration::from_millis(33);
/// Without a move for five seconds, the remote pointer is hidden.
const CURSOR_IDLE: Duration = Duration::from_secs(5);

/// A secondary window serves two uses: the system overlay (PiP, with buttons
/// and shared mouse) or the detached window, which only keeps the full screen.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PopoutKind {
    Pip,
    #[cfg(debug_assertions)]
    Detached,
}

/// A stream displayed in a secondary window.
#[derive(Clone)]
pub(super) struct PopoutTile {
    pub key: String,
    pub name: String,
    pub frame: Option<Arc<RenderImage>>,
    /// Stream suspended by the budget: the tile stays, without pixels.
    pub suspended: bool,
    /// Rectangle of the tile in the window, filled by a `canvas` at render: a
    /// non-absolute canvas measures 0×0 and the pointer would never leave. One
    /// cell per tile, shared between render and mouse.
    pub bounds: Rc<RefCell<Option<Bounds<Pixels>>>>,
}

/// Access to the voice engine from a secondary window. Closures rather than an
/// `Arc<VoiceService>`: `popout` still compiles without the `native-voice`
/// feature, even if the overlay does not exist then.
#[derive(Clone)]
pub(super) struct PipCursor {
    pub publish: Arc<dyn Fn(String, String, f32, f32) + Send + Sync>,
    pub hide: Arc<dyn Fn(String) + Send + Sync>,
}

/// Detached window or system overlay. A single tile in simple view; in mosaic,
/// the overlay takes all the shares of the grid.
pub(super) struct VideoPopout {
    tiles: Vec<PopoutTile>,
    kind: PopoutKind,
    /// Owning application, to read the sound and remove the keys from `pips` on
    /// return.
    app: Option<WeakEntity<SionApp>>,
    /// Main window, brought back to the front by the home button.
    main_window: Option<AnyWindowHandle>,
    cursor: Option<PipCursor>,
    /// Name published with the pointer: displayed name, otherwise identifier.
    cursor_name: String,
    /// Focused stream: carries the sound and the mouse of the overlay.
    focus: Option<String>,
    /// Sound of the focused stream, copied from the application: a render
    /// cannot read `SionApp` (the window opens while the application is still
    /// borrowed). Refreshed at the opening, at the toggle, when the focus
    /// changes and at each received frame.
    muted: bool,
    cursor_enabled: bool,
    last_cursor_tx: Option<Instant>,
    cursor_shown: bool,
    /// Last published point, or "hide": diagnostic of the harness.
    last_cursor: Option<String>,
    cursor_generation: u64,
    cursor_timeout_armed: bool,
    /// Double click: enlarged size, and normal size to restore.
    large: bool,
    normal_size: Size<Pixels>,
}

impl VideoPopout {
    /// Detached window: only the full screen button.
    #[cfg(debug_assertions)]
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

    /// System overlay, with its controls.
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

    /// First picture, for the diagnostics.
    #[cfg(debug_assertions)]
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

    /// Synchronises the same window again with a new list of streams: an added
    /// stream appears, a removed one is forgotten and its picture freed, the
    /// explicit focus is kept when it still exists. No second window opens for
    /// a change of focus or an arrival.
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
                // The picture really painted in this window stays the
                // reference: `set_frame` replaces it at the next frame. A
                // stream now suspended loses its picture in this atlas.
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
            if !keys.iter().any(|key| key == &old.key)
                && let Some(frame) = old.frame {
                    let _ = window.drop_image(frame);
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

    /// Removes an ended stream; true when the window has nothing left to show
    /// and must close.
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
            // Last stream: the window is about to close, keep its geometry.
            self.save_geometry(window, cx);
        }
        cx.notify();
        self.tiles.is_empty()
    }

    /// The focused stream disappears: go back to the first screen share and
    /// turn the mouse off.
    fn pip_stream_removed(&mut self, key: &str, cx: &mut Context<Self>) {
        if self.kind != PopoutKind::Pip || self.focus.as_deref() != Some(key) {
            return;
        }
        self.hide_cursor();
        self.cursor_enabled = false;
        self.focus = default_focus(self.tiles.iter().map(|tile| &tile.key));
        cx.notify();
    }

    // --- Controls of the overlay ---

    /// Copies the state of the sound for the focused stream (a frame has just
    /// arrived, or the focus changes).
    pub(super) fn set_share_muted(&mut self, key: &str, muted: bool, cx: &mut Context<Self>) {
        if self.focus.as_deref() == Some(key) && self.muted != muted {
            self.muted = muted;
            cx.notify();
        }
    }

    /// After a change of focus, reads the sound of the new stream again once
    /// the application is free (the click may come from the harness that holds
    /// it).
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

    /// Same toggle as the button of the tile of the panel. The local state is
    /// updated at once; writing to the application is deferred so as never to
    /// borrow it while it is already being updated (case of the harness, which
    /// holds `SionApp` during the whole command).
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

    /// Toggles "my mouse is shared". Always off at the start and at each change
    /// of stream.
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

    /// Mouse move in the window: converts the position in the tile into
    /// coordinates normalised on the picture area.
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

    /// Heart shared between the real move and the harness (`pip-move`).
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
        // Read the geometry of the tile before any mutation: the borrow of
        // `self.tiles` must end before the timer is armed.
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
        if let Some(last) = self.last_cursor_tx
            && now.duration_since(last) < CURSOR_TX_INTERVAL {
                return;
            }
        self.last_cursor_tx = Some(now);
        self.cursor_generation = self.cursor_generation.wrapping_add(1);
        self.arm_cursor_timeout(cx);
        let Some((x, y)) = normalise_content_point(local, size, frame) else {
            // Black bars: no remote pointer, but a single `hide` so as not to
            // leave a ghost arrow.
            self.hide_cursor();
            return;
        };
        if let Some(cursor) = self.cursor.clone() {
            (cursor.publish)(focus, self.cursor_name.clone(), x, y);
        }
        self.cursor_shown = true;
        self.last_cursor = Some(format!("{x:.3},{y:.3}"));
    }

    /// Hides the remote pointer only once as long as it is visible.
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

    /// Arms the hiding after five seconds without a move. A generation counter
    /// keeps an old wake-up from hiding a recent pointer.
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

    /// Double click on a tile: in mosaic, focuses the target tile; otherwise
    /// enlarges or restores the overlay.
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
            // The budget must know this choice: a suspended stream selected in
            // the PiP is admitted again by the plan, without a render loop (the
            // demand is only pushed here, on a real change of focus).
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

    /// Home button: the main window comes back to the front, the PiP closes and
    /// its keys leave `pips` so that the tiles come back. Everything that
    /// touches the application is deferred: the harness runs this method while
    /// it already holds `SionApp`.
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
        // Deferred: also called from the routing of the frames, where
        // `receive_voice` already borrows the application.
        cx.defer(move |cx| {
            let _ = app.update(cx, |app, _| {
                app.remember_pip_geometry(origin, normal, large)
            });
        });
    }

    /// Diagnostic for the harness: state of the controls and last pointer. Only
    /// uses the copied state: the report is produced while the command handler
    /// borrows the host application.
    #[cfg(debug_assertions)]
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

    // --- Entries of the harness (same methods as the clicks) ---

    #[cfg(debug_assertions)]
    pub(super) fn preview_toggle_mute(&mut self, cx: &mut Context<Self>) {
        self.toggle_share_mute(cx);
    }

    #[cfg(debug_assertions)]
    pub(super) fn preview_toggle_cursor(&mut self, cx: &mut Context<Self>) {
        self.toggle_cursor(cx);
    }

    /// `x`/`y` normalised in the tile, like a real move.
    #[cfg(debug_assertions)]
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
            // First render not done yet: the window is authoritative for an
            // overlay with one tile.
            None => {
                let viewport = window.viewport_size();
                (f32::from(viewport.width), f32::from(viewport.height))
            }
        };
        self.publish_tile_cursor(key, (x.clamp(0., 1.) * w, y.clamp(0., 1.) * h), cx);
    }

    #[cfg(debug_assertions)]
    pub(super) fn preview_double_click(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.tile_double_click(key, window, cx);
    }

    #[cfg(debug_assertions)]
    pub(super) fn preview_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.back_to_sion(window, cx);
    }

    /// The budget suspended this stream: the picture of THIS atlas is
    /// destroyed, but the tile, the focus and the selection stay. The
    /// placeholder takes the place of the last picture at the next render.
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

    /// Tiles in a grid: two per row, like the mosaic of the panel.
    fn tiles_grid(&mut self, cx: &mut Context<Self>) -> Div {
        let multiple = self.tiles.len() > 1;
        let tile = |tile: &PopoutTile, cx: &mut Context<Self>| {
            let key = tile.key.clone();
            let cell = tile.bounds.clone();

            div()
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
                // The canvas must be absolute: otherwise it measures 0×0 and
                // the pointer cannot be normalised on the picture area.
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
                // Stream without pixels (first picture expected or budget
                // suspension): the tile stays, with a localised text.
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
                // In a grid, the name tells the shares apart.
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
                        // Double click: enlarge, or focus a tile.
                        if event.click_count == 2 {
                            this.tile_double_click(&key, window, cx);
                        }
                    }),
                )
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

    /// Detached window: picture and full screen button, nothing else.
    fn render_window(&mut self, window: &Window, cx: &mut Context<Self>) -> Div {
        div()
            .size_full()
            .relative()
            .bg(rgb(0x08090d))
            .child(self.tiles_grid(cx))
            // From the window too: same full screen toggle as in a tile, but
            // applied to this window.
            .child(
                // On a black background, a black icon cannot be seen: the badge
                // and the white colour make the button readable.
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

    /// System overlay: badge of controls at the top right, a single row, and
    /// the mouse published on the focused tile.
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
        // Style of the tile badge: translucent black background, rounded
        // corners, white 16 px icons in 24 px targets.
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

/// No focused stream at first: the first screen share, otherwise the first
/// tile. A camera can carry neither the sound nor the mouse of the share, hence
/// its low priority.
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

/// A camera has neither a share sound nor a published pointer.
fn supports_share_controls(key: Option<&str>) -> bool {
    !key.is_some_and(|key| key.starts_with("camera:"))
}

/// Converts a point of the tile (pixels) into coordinates normalised on the
/// visible picture area. `ScaleDown` does not enlarge: the scale is limited to
/// 1, and the black bars (letterbox) produce no pointer.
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

/// Brings a restored position back to the closest corner of the screen (48 px
/// threshold). The compositor decides the placement: under Wayland the position
/// may be ignored.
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
        // 16:9 in 16:9: the centre falls at the centre.
        let (x, y) = normalise_content_point((240., 135.), (480., 270.), (1920., 1080.)).unwrap();
        assert!((x - 0.5).abs() < 1e-4 && (y - 0.5).abs() < 1e-4);

        // 4:1 source in a square tile: black bars at the top and at the bottom.
        assert_eq!(
            normalise_content_point((200., 200.), (400., 400.), (800., 200.)),
            Some((0.5, 0.5))
        );
        assert_eq!(
            normalise_content_point((200., 40.), (400., 400.), (800., 200.)),
            None
        );

        // High source in a wide tile: black bars on the left and on the right.
        assert_eq!(
            normalise_content_point((200., 100.), (400., 200.), (200., 400.)),
            Some((0.5, 0.5))
        );
        assert_eq!(
            normalise_content_point((40., 100.), (400., 200.), (200., 400.)),
            None
        );

        // No coordinate outside [0, 1]: a point on the edge stays bounded.
        assert_eq!(
            normalise_content_point((0., 0.), (480., 270.), (1920., 1080.)),
            Some((0., 0.))
        );
    }

    #[test]
    fn pointeur_ne_grandit_jamais_une_petite_source() {
        // 100×100 source in a 1000×1000 tile: `ScaleDown` centres it without
        // enlarging it, so the corners of the tile are outside the picture.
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
        // Close to each corner: the position sticks to the corner.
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
        // Far from the corners: position kept.
        assert!(proche(
            snap_to_corner(point(px(500.), px(300.)), taille, ecran),
            point(px(500.), px(300.))
        ));
        // Screen with a negative origin (monitor on the left of the main one).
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
