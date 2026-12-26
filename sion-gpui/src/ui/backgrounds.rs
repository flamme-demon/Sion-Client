use super::*;

impl SionApp {
    pub(super) fn background_layer(&mut self, scope: &str, cx: &mut Context<Self>) -> AnyElement {
        let Some(config) = self.preferences.layout.backgrounds.get(scope).cloned() else {
            return div().into_any_element();
        };
        let key = crate::backgrounds::key(&config.path, config.mode == "blur");
        self.background_seen.insert(key.clone());
        let Some(image) = self.background_frames.get(&key).cloned() else {
            if self.background_requests.insert(key.clone()) {
                self.backend
                    .request_background(config.path.into(), config.mode == "blur", key);
            }
            return div().into_any_element();
        };
        let anchor = config.anchor;
        let _ = cx;
        let palette = self.palette;
        let image_layer = div()
            .absolute()
            .inset_0()
            .opacity(config.opacity)
            .child(
                canvas(
                    move |_, _, _| (),
                    move |bounds, _, window, _| {
                        let dimensions = image.size(0);
                        let width = u32::from(dimensions.width) as f32;
                        let height = u32::from(dimensions.height) as f32;
                        let scale = (f32::from(bounds.size.width) / width)
                            .max(f32::from(bounds.size.height) / height);
                        let size = size(px(width * scale), px(height * scale));
                        let x = match anchor.as_bytes().get(1) {
                            Some(b'l') => 0.,
                            Some(b'r') => 1.,
                            _ => 0.5,
                        };
                        let y = match anchor.as_bytes().first() {
                            Some(b't') => 0.,
                            Some(b'b') => 1.,
                            _ => 0.5,
                        };
                        let origin = point(
                            bounds.left() + (bounds.size.width - size.width) * x,
                            bounds.top() + (bounds.size.height - size.height) * y,
                        );
                        window.with_content_mask(Some(ContentMask { bounds }), |window| {
                            let image_bounds = Bounds { origin, size };
                            let _ = window.paint_image(
                                image_bounds,
                                image_bounds,
                                Corners::default(),
                                image.clone(),
                                0,
                                false,
                            );
                        });
                    },
                )
                .size_full(),
            )
            .into_any_element();
        div()
            .absolute()
            .inset_0()
            .child(image_layer)
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        // GPUI's content masks are rectangular. Restore the outside of
                        // each rounded corner after cover-positioning the native texture.
                        let radius = 20f32
                            .min(f32::from(bounds.size.width) / 2.)
                            .min(f32::from(bounds.size.height) / 2.);
                        let left = f32::from(bounds.left());
                        let top = f32::from(bounds.top());
                        let right = f32::from(bounds.right());
                        let bottom = f32::from(bounds.bottom());
                        for (corner, center, start) in [
                            ((left, top), (left + radius, top + radius), 180f32),
                            ((right, top), (right - radius, top + radius), 270.),
                            ((right, bottom), (right - radius, bottom - radius), 0.),
                            ((left, bottom), (left + radius, bottom - radius), 90.),
                        ] {
                            let mut path = PathBuilder::fill();
                            path.move_to(point(px(corner.0), px(corner.1)));
                            for step in 0..=12 {
                                let angle = (start + step as f32 * 7.5).to_radians();
                                path.line_to(point(
                                    px(center.0 + radius * angle.cos()),
                                    px(center.1 + radius * angle.sin()),
                                ));
                            }
                            path.close();
                            if let Ok(path) = path.build() {
                                window.paint_path(path, palette.background);
                            }
                        }
                        let mut border = outline(bounds, palette.border, BorderStyle::Solid);
                        border.corner_radii = px(radius).into();
                        window.paint_quad(border);
                    },
                )
                .size_full(),
            )
            .into_any_element()
    }
    /// The animated background only serves the eye: it is only decoded when the
    /// window is presented and the screen active. Presented: neither minimised,
    /// nor on another virtual desktop (`gpui::WindowVisibility`, plus the
    /// Windows cloaking, see `screen_state::window_cloaked`). The focus does
    /// not count: a window visible behind another application is animated.
    pub(super) fn backgrounds_should_play(&self, window: &Window) -> bool {
        Self::window_shown(window) && !self.screen_away
    }

    fn window_shown(window: &Window) -> bool {
        window.is_visible() && !crate::screen_state::window_cloaked(window)
    }

    /// Pauses or resumes the animated backgrounds following
    /// [`Self::backgrounds_should_play`]. When paused, the decoding thread
    /// sleeps and the clock of the player stops: it resumes where it was.
    pub(super) fn sync_background_playback(&mut self, window: &Window) {
        let play = self.backgrounds_should_play(window);
        for player in self.background_players.values() {
            player.set_paused(!play);
        }
        if play != self.backgrounds_playing {
            self.backgrounds_playing = play;
            log::info!(
                "[Sion][fond] fond animé {} (fenêtre {}, écran {})",
                if play { "relancé" } else { "en pause" },
                if Self::window_shown(window) { "présentée" } else { "cachée" },
                if self.screen_away { "verrouillé ou éteint" } else { "actif" },
            );
        }
    }

    /// New frame of an animated background. Its pixels replace those of its
    /// texture and the scene already painted is presented as it is: the
    /// interface is neither rebuilt nor laid out again at each frame. `false`
    /// when it must be drawn again: first frame, changed size, or player that
    /// is not a background.
    pub(super) fn background_tick(&mut self, id: u64, window: &mut Window) -> bool {
        let Some((key, player)) = self.background_players.iter().find(|(_, p)| p.id == id) else {
            return false;
        };
        let Some(mut image) = player.take_frame() else {
            return true;
        };
        #[cfg(debug_assertions)]
        {
            self.preview_background_ticks += 1;
        }
        let old = self.background_frames.get(key);
        let reused = old.is_some_and(|old| {
            Arc::get_mut(&mut image).is_some_and(|next| window.reuse_image(old, next))
        });
        if reused {
            #[cfg(debug_assertions)]
            {
                self.preview_texture_reuses += 1;
            }
            window.present_reused_images();
            #[cfg(debug_assertions)]
            if self.preview_mode {
                self.preview_note_background_tick();
            }
        } else if let Some(old) = old {
            let _ = window.drop_image(old.clone());
        }
        self.background_frames.insert(key.clone(), image);
        reused
    }

    pub(super) fn collect_backgrounds(&mut self, window: &mut Window) {
        let stale: Vec<_> = self
            .background_players
            .keys()
            .chain(self.background_frames.keys())
            .filter(|key| !self.background_seen.contains(*key))
            .cloned()
            .collect();
        self.background_requests
            .retain(|key| self.background_seen.contains(key));
        for key in stale {
            if let Some(player) = self.background_players.remove(&key) {
                player.stop();
            }
            if let Some(image) = self.background_frames.remove(&key) {
                let _ = window.drop_image(image);
            }
            self.background_requests.remove(&key);
        }
    }
}
