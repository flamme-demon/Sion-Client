use super::*;

pub(super) struct Gallery {
    pub detached: bool,
    pub room: String,
    /// Compte qui a ouvert la galerie : une réponse ne doit jamais partir
    /// d'une image vue sous un autre compte que celui du compositeur.
    pub account: String,
    pub images: Vec<GalleryImage>,
    pub index: usize,
}

pub(super) struct GalleryImage {
    event: String,
    id: String,
    url: String,
    name: String,
}

impl Gallery {
    pub(super) fn current_exists(&self, messages: &[Message]) -> bool {
        if self.detached {
            return true;
        }
        let current = &self.images[self.index];
        messages.iter().any(|m| {
            m.event_id == current.event
                && m.attachments
                    .as_ref()
                    .is_some_and(|a| a.iter().any(|a| a.id == current.id && a.url == current.url))
        })
    }

    fn current(&self) -> Option<&GalleryImage> {
        self.images.get(self.index)
    }

    #[cfg(any(debug_assertions, test))]
    pub(super) fn current_event(&self) -> Option<String> {
        self.current().map(|image| image.event.clone())
    }

    #[cfg(any(debug_assertions, test))]
    pub(super) fn current_name(&self) -> Option<String> {
        self.current().map(|image| image.name.clone())
    }
}

fn fit_image(width: f32, height: f32, max_width: f32, max_height: f32) -> (f32, f32) {
    if width <= 0. || height <= 0. {
        return (0., 0.);
    }
    let scale = (max_width / width).min(max_height / height).min(1.).max(0.);
    (width * scale, height * scale)
}

/// Avance d'un cran dans la galerie en bouclant aux deux extrémités, comme
/// la lightbox Tauri (`(index + offset + count) % count`).
fn wrap_index(index: usize, count: usize, direction: i32) -> usize {
    if count == 0 {
        return 0;
    }
    (index as isize + direction.signum() as isize).rem_euclid(count as isize) as usize
}

impl SionApp {
    pub(super) fn close_image_gallery(&mut self, window: &mut Window) {
        if self.image_gallery.take().is_some() {
            self.image_drag = None;
            if let Some(request) = self.opening_media.take() {
                self.backend.dispatch(Action::CancelMedia(request));
            }
            self.stop_player(window);
            if self
                .overlay
                .as_ref()
                .is_some_and(|o| matches!(o.kind, OverlayKind::Image { .. }))
            {
                self.overlay = None;
            }
        }
    }

    /// Réponse de `Action::CopyImage`. Consommée même pour une requête
    /// périmée : seule la copie courante peut confirmer son bouton.
    pub(super) fn image_copied_event(&mut self, event: &Event, cx: &mut Context<Self>) -> bool {
        let Event::ImageCopied { request, result } = event else {
            return false;
        };
        if !self
            .image_copy
            .as_ref()
            .is_some_and(|(current, _, _)| current == request)
        {
            return true;
        }
        match result {
            Ok(()) => {
                let request = *request;
                if let Some((_, _, done)) = self.image_copy.as_mut() {
                    *done = true;
                }
                // Tauri (`Message.tsx`) relâche « Image copiée ✓ » après
                // 1500 ms, sans toucher à une copie plus récente.
                cx.spawn(async move |view, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(1500))
                        .await;
                    let _ = view.update(cx, |this, cx| {
                        if let Some((current, _, done)) = this.image_copy.as_mut() {
                            if *current == request {
                                *done = false;
                                cx.notify();
                            }
                        }
                    });
                })
                .detach();
            }
            Err(message) => {
                self.image_copy = None;
                self.set_error(message.clone());
            }
        }
        true
    }

    pub(super) fn open_chat_image(
        &mut self,
        event: &str,
        image: &str,
        window: &mut Window,
        cx: &mut App,
    ) {
        let index = self
            .active_messages()
            .iter()
            .position(|m| m.event_id == event);
        // Fil ouvert : ses réponses ne sont pas des lignes du salon (retirées
        // en « Fils à part », groupées autrement en Conversation).
        let in_thread = self.thread_album_of(event);
        let (messages, detached) = if let Some(messages) = in_thread {
            (messages, false)
        } else if let Some(index) = index {
            let Some(row) = albums::row_for_message(&self.chat_rows, index) else {
                return;
            };
            (
                self.active_messages()[self.chat_rows[row].clone()].to_vec(),
                false,
            )
        } else if let Some(message) = self.preview_message(event) {
            (vec![message.clone()], true)
        } else {
            return;
        };
        let images: Vec<_> = messages
            .iter()
            .flat_map(|m| {
                m.attachments
                    .iter()
                    .flatten()
                    .filter(|a| a.mime_type.starts_with("image/"))
                    .map(|a| GalleryImage {
                        event: m.event_id.clone(),
                        id: a.id.clone(),
                        url: a.url.clone(),
                        name: a.name.clone(),
                    })
            })
            .collect();
        let Some(index) = images
            .iter()
            .position(|i| i.event == event && i.id == image)
        else {
            return;
        };
        self.image_gallery = Some(Gallery {
            detached,
            room: self.preferences.active_room.clone().unwrap_or_default(),
            account: self.user_id().to_owned(),
            images,
            index,
        });
        if detached {
            self.previous_overlay = self.overlay.take();
        }
        self.show_gallery_image(window, cx);
    }

    pub(super) fn navigate_image(&mut self, direction: i32, window: &mut Window, cx: &mut App) {
        // Vérifier l'origine en lecture seule, puis seulement ensuite prendre
        // l'emprunt mutable de la galerie (sinon `self.user_id()` et
        // `self.preferences` entrent en conflit avec `as_mut`).
        let Some(gallery) = self.image_gallery.as_ref() else {
            return;
        };
        if self.preferences.active_room.as_deref() != Some(gallery.room.as_str())
            || self.user_id() != gallery.account.as_str()
        {
            return;
        }
        // Boucle aux extrémités : la lightbox Tauri ne s'arrête ni à la
        // première ni à la dernière image.
        let index = wrap_index(gallery.index, gallery.images.len(), direction);
        if index == gallery.index {
            return;
        }
        let Some(gallery) = self.image_gallery.as_mut() else {
            return;
        };
        gallery.index = index;
        self.show_gallery_image(window, cx);
    }

    /// Répond à l'image affichée. Le bouton n'existe que pour une image
    /// porteuse d'un événement ; la fermeture passe par le chemin existant
    /// (`UiAction::Close`) puis la réponse vise l'événement de l'image
    /// courante. Un changement de compte ou de salon annule le geste.
    pub(super) fn reply_from_gallery(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Pas de réponse tant que le fichier courant n'est pas peint : le
        // bouton est absent, et un raccourci ne doit pas viser l'image
        // précédente.
        if !self
            .overlay
            .as_ref()
            .is_some_and(|o| matches!(o.kind, OverlayKind::Image { .. }))
        {
            return;
        }
        let Some(gallery) = self.image_gallery.as_ref() else {
            return;
        };
        if self.preferences.active_room.as_deref() != Some(gallery.room.as_str())
            || self.user_id() != gallery.account.as_str()
        {
            return;
        }
        let Some(image) = gallery.current() else {
            return;
        };
        let event = image.event.clone();
        self.act(UiAction::Close, window, cx);
        self.act(UiAction::Reply(event), window, cx);
    }

    fn show_gallery_image(&mut self, window: &mut Window, cx: &mut App) {
        let Some(gallery) = self.image_gallery.as_ref() else {
            return;
        };
        let image = &gallery.images[gallery.index];
        let (url, name) = (image.url.clone(), image.name.clone());
        #[cfg(debug_assertions)]
        if self.preview_mode {
            let _=std::fs::write(self.backend.directory.join("preview-gallery.json"),
                json!({"event":image.event,"image":image.id,"index":gallery.index,"count":gallery.images.len(),"room":gallery.room}).to_string());
        }
        self.open_image_url(url, name, window, cx);
    }

    pub(super) fn open_image_url(&mut self, url: String, name: String, window: &mut Window, cx: &mut App) {
        self.stop_inline(window);
        // Un glissement commencé sur l'image précédente ne doit pas survivre
        // au changement de fichier ni au décodage.
        self.image_drag = None;
        if let Some(request) = self.opening_media.take() {
            self.backend.dispatch(Action::CancelMedia(request));
        }
        self.stop_player(window);
        self.overlay = None;
        self.error = None;
        self.image_viewer_scroll.set_offset(point(px(0.), px(0.)));
        self.focus.focus(window, cx);
        if let Some(image) = self.images.get(&url).filter(|_| self.preview_mode).cloned() {
            self.overlay = Some(Overlay {
                kind: OverlayKind::Image {
                    image,
                    name: name.clone(),
                },
                title: name,
                room: self
                    .image_gallery
                    .as_ref()
                    .map(|g| g.room.clone())
                    .unwrap_or_default(),
                target: url,
                fields: vec![],
                flags: BTreeMap::new(),
                data: Value::Null,
                request: None,
                error: None,
                success: None,
            });
        } else {
            self.request_media(url, name, window);
        }
    }

    /// Lightbox plein espace de la fenêtre : voile, image centrée sans carte,
    /// commandes fixes et flèches rondes de 48 px. En mode ajusté l'image
    /// garde sa taille naturelle mais ne dépasse ni 90 % de la largeur ni la
    /// hauteur de la fenêtre moins les marges Tauri (144 px, 200 px sous
    /// 480 px). En zoom elle reprend sa taille réelle dans un viewport
    /// défilant dédié ; les commandes restent hors de la zone qui défile.
    pub(super) fn render_image_lightbox(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let gallery = self.image_gallery.as_ref();
        let overlay = self
            .overlay
            .as_ref()
            .filter(|o| matches!(o.kind, OverlayKind::Image { .. }));
        let image = overlay.and_then(|o| match &o.kind {
            OverlayKind::Image { image, .. } => Some(image.clone()),
            _ => None,
        });
        let painted = image.is_some();
        let (name, target, event) = if let Some(gallery) = gallery {
            let Some(current) = gallery.current() else {
                return div().into_any_element();
            };
            (
                current.name.clone(),
                current.url.clone(),
                Some(current.event.clone()),
            )
        } else if let Some(overlay) = overlay {
            (overlay.title.clone(), overlay.target.clone(), None)
        } else {
            return div().into_any_element();
        };
        let count = gallery.map_or(1, |g| g.images.len());
        let index = gallery.map_or(0, |g| g.index);
        let zoomed =
            image.is_some() && overlay.is_some_and(|o| o.data["zoomed"].as_bool().unwrap_or(false));
        let viewport = window.viewport_size();
        let viewport_width = f32::from(viewport.width);
        let viewport_height = f32::from(viewport.height);
        let narrow = viewport_width <= 480.;
        let reserved = if narrow { 200. } else { 144. };
        let (picture_width, picture_height) = match image.as_ref() {
            Some(image) => {
                let intrinsic = image.size(0);
                let width = u32::from(intrinsic.width) as f32;
                let height = u32::from(intrinsic.height) as f32;
                if zoomed {
                    (width, height)
                } else {
                    fit_image(
                        width,
                        height,
                        viewport_width * 0.90,
                        (viewport_height - reserved).max(80.),
                    )
                }
            }
            None => (0., 0.),
        };

        let picture = if let Some(image) = image.as_ref() {
            div()
                .id("viewer-image")
                .relative()
                .flex_shrink_0()
                .w(px(picture_width))
                .h(px(picture_height))
                .when(!zoomed, |d| {
                    d.rounded(px(8.))
                        .overflow_hidden()
                        .cursor_pointer()
                        .shadow(vec![BoxShadow {
                            color: hsla(0., 0., 0., 0.6),
                            offset: point(px(0.), px(8.)),
                            blur_radius: px(40.),
                            spread_radius: px(0.),
                        inset: false,
                        }])
                })
                .when(zoomed, |d| {
                    d.cursor(if self.image_drag.as_ref().is_some_and(|d| d.moved) {
                        CursorStyle::ClosedHand
                    } else {
                        CursorStyle::OpenHand
                    })
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, event: &MouseDownEvent, _, cx| {
                        // Sans ça, le voile fermerait la visionneuse avant que le
                        // clic de zoom / le glissement ne soit traité.
                        cx.stop_propagation();
                        this.image_drag = Some(ImagePanDrag {
                            start_pos: event.position,
                            start_scroll: this.image_viewer_scroll.offset(),
                            moved: false,
                        });
                        cx.notify();
                    }),
                )
                // Le `mouse_up`/`mouse_move` de la racine n'atteint pas un overlay
                // peint : sans ces deux écouteurs sur l'image, le clic de zoom ne
                // bascule rien et le glissement ne déplace pas la vue.
                .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                    this.image_pan_move(event.position, cx);
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| this.image_pan_release(window, cx)),
                )
                .on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| this.image_pan_release(window, cx)),
                )
                .child(
                    img(image.clone())
                        .w(px(picture_width))
                        .h(px(picture_height))
                        .object_fit(ObjectFit::Contain),
                )
                .when(self.preview_mode, |d| {
                    d.child(self.record_bounds("viewer-picture"))
                })
                .into_any_element()
        } else {
            div().into_any_element()
        };

        // Zone centrale. En ajusté, l'image est centrée dans toute la
        // fenêtre ; en zoom, un viewport plus étroit laisse les commandes
        // fixes accessibles sans qu'elles défilent avec le contenu.
        let mut area = div().id("image-viewer-area").absolute().inset_0();
        if zoomed {
            let canvas_width = picture_width.max((viewport_width - 32.).max(1.));
            let canvas_height = picture_height.max((viewport_height - 172.).max(1.));
            // Le viewport laisse 60 px en haut et 112 en bas : centrée dans
            // lui, l'image remontait de 26 px par rapport à « Ajusté », centré
            // sur la fenêtre. On vise le centre de la fenêtre, sans sortir du
            // viewport ; une image plus haute que lui part du haut.
            let top = ((viewport_height - picture_height) / 2. - 60.)
                .clamp(0., (canvas_height - picture_height).max(0.));
            let canvas = div()
                .w(px(canvas_width))
                .h(px(canvas_height))
                .flex_shrink_0()
                .flex()
                .items_start()
                .justify_center()
                .child(div().flex_shrink_0().mt(px(top)).child(picture));
            let viewport = div()
                .id("image-viewer-frame")
                .absolute()
                .top(px(60.))
                .bottom(px(112.))
                .left(px(16.))
                .right(px(16.))
                // Le viewport défile ; la barre est sa sœur, pas son enfant :
                // une barre ajoutée au contenu rallongeait le défilement.
                .child(
                    div()
                        .id("image-viewer-scroll")
                        .absolute()
                        .inset_0()
                        .track_scroll(&self.image_viewer_scroll)
                        .overflow_scroll()
                        // Un clic hors de l'image (le fond du canvas) ferme ;
                        // l'image stoppe la propagation de son `mouse_down`.
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                this.act(UiAction::Close, window, cx);
                            }),
                        )
                        .child(canvas),
                )
                .child(self.scrollbar_over(
                    "image-viewer",
                    ScrollbarAxis::Both,
                    &self.image_viewer_scroll,
                ))
                .when(self.preview_mode, |d| {
                    d.child(self.record_bounds("viewer-frame"))
                });
            area = area.child(viewport);
        } else {
            area = area
                .flex()
                .items_center()
                .justify_center()
                .child(picture)
                .when(image.is_none(), |d| {
                    d.child(
                        div()
                            .text_size(px(13.))
                            .text_color(rgba(0xffffffb3))
                            .child(t("gpui.ui.loading")),
                    )
                })
                .when(self.preview_mode, |d| {
                    d.child(self.record_bounds("viewer-frame"))
                });
        }

        // Ajusté/Zoom n'existe que lorsque l'image courante est peinte :
        // pendant le décodage, seule la fermeture et les flèches restent.
        let top_left = painted.then(|| {
            div()
                .absolute()
                .top(px(16.))
                .left(px(16.))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    self.bare_control("image-zoom", UiAction::ImageZoom, cx)
                        .h(px(36.))
                        .px(px(14.))
                        .rounded(px(18.))
                        .bg(rgba(0xffffff26))
                        .text_color(rgb(0xffffff))
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .hover(|style| style.bg(rgba(0xffffff40)))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(if zoomed { "100 %" } else { t("gpui.ui.fit") })
                        .when(self.preview_mode, |d| {
                            d.child(self.record_bounds("viewer-fit"))
                        }),
                )
                .into_any_element()
        });

        let mut top_right = div()
            .absolute()
            .top(px(16.))
            .right(px(16.))
            .flex()
            .items_center()
            .gap(px(8.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        if painted {
            let copied = self
                .image_copy
                .as_ref()
                .is_some_and(|(_, url, done)| *done && url == &target);
            top_right = top_right
                .child(
                    self.bare_control("viewer-copy", UiAction::CopyImage(target.clone()), cx)
                        .h(px(36.))
                        .px(px(14.))
                        .rounded(px(18.))
                        .bg(rgba(0xffffff26))
                        .text_color(rgb(0xffffff))
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .hover(|style| style.bg(rgba(0xffffff40)))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(if copied {
                            t("chat.imageCopied")
                        } else {
                            t("chat.copyImage")
                        })
                        .when(self.preview_mode, |d| {
                            d.child(self.record_bounds("viewer-copy"))
                        }),
                )
                .child(
                    self.bare_control(
                        "viewer-save",
                        UiAction::Save(target.clone(), name.clone()),
                        cx,
                    )
                    .h(px(36.))
                    .px(px(14.))
                    .rounded(px(18.))
                    .bg(rgba(0xffffff26))
                    .text_color(rgb(0xffffff))
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .hover(|style| style.bg(rgba(0xffffff40)))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(t("chat.saveImage"))
                    .when(self.preview_mode, |d| {
                        d.child(self.record_bounds("viewer-save"))
                    }),
                );
        }
        top_right = top_right.child(
            self.bare_control("viewer-close", UiAction::Close, cx)
                .size(px(36.))
                .rounded_full()
                .bg(rgba(0xffffff26))
                .text_color(rgb(0xffffff))
                .hover(|style| style.bg(rgba(0xffffff40)))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    Icon::new(IconName::X)
                        .size(px(18.))
                        .text_color(rgb(0xffffff)),
                )
                .tooltip(|window, cx| {
                    gpui_component::tooltip::Tooltip::new(t("chat.close")).build(window, cx)
                })
                .when(self.preview_mode, |d| {
                    d.child(self.record_bounds("viewer-close"))
                }),
        );

        // Les flèches sont des enfants directs du voile : absolues, elles se
        // positionnent sur la fenêtre, pas sur un conteneur de taille nulle.
        let mut arrows: Vec<AnyElement> = Vec::new();
        if count > 1 {
            arrows.push(
                self.bare_control("image-previous", UiAction::ImageNavigate(-1), cx)
                    .absolute()
                    .left(px(18.))
                    .top(relative(0.5))
                    .mt(px(-24.))
                    .size(px(48.))
                    .rounded_full()
                    .bg(rgba(0xffffff2e))
                    .text_color(rgb(0xffffff))
                    .hover(|style| style.bg(rgba(0xffffff4d)))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .relative()
                            .size(px(24.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                Icon::new(IconName::ChevronLeft)
                                    .size(px(24.))
                                    .text_color(rgb(0xffffff)),
                            )
                            .when(self.preview_mode, |d| {
                                d.child(self.record_bounds("viewer-previous-glyph"))
                            }),
                    )
                    .tooltip(|window, cx| {
                        gpui_component::tooltip::Tooltip::new(t("chat.previousImage"))
                            .build(window, cx)
                    })
                    .when(self.preview_mode, |d| {
                        d.child(self.record_bounds("viewer-previous"))
                    })
                    .into_any_element(),
            );
            arrows.push(
                self.bare_control("image-next", UiAction::ImageNavigate(1), cx)
                    .absolute()
                    .right(px(18.))
                    .top(relative(0.5))
                    .mt(px(-24.))
                    .size(px(48.))
                    .rounded_full()
                    .bg(rgba(0xffffff2e))
                    .text_color(rgb(0xffffff))
                    .hover(|style| style.bg(rgba(0xffffff4d)))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .relative()
                            .size(px(24.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                Icon::new(IconName::ChevronRight)
                                    .size(px(24.))
                                    .text_color(rgb(0xffffff)),
                            )
                            .when(self.preview_mode, |d| {
                                d.child(self.record_bounds("viewer-next-glyph"))
                            }),
                    )
                    .tooltip(|window, cx| {
                        gpui_component::tooltip::Tooltip::new(t("chat.nextImage")).build(window, cx)
                    })
                    .when(self.preview_mode, |d| {
                        d.child(self.record_bounds("viewer-next"))
                    })
                    .into_any_element(),
            );
        }

        let mut footer = div()
            .id("image-viewer-footer")
            .absolute()
            .left(px(16.))
            .right(px(16.))
            .bottom(px(16.))
            .flex()
            .items_center()
            .gap(px(12.))
            .px(px(12.))
            .py(px(10.))
            .rounded(px(12.))
            .bg(rgba(0x000000b8))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .text_size(px(13.))
                    .child(name.clone()),
            );
        if count > 1 {
            footer = footer.child(
                div()
                    .relative()
                    .flex_shrink_0()
                    .text_size(px(13.))
                    .child(format!("{} / {}", index + 1, count))
                    .when(self.preview_mode, |d| {
                        d.child(self.record_bounds("viewer-counter"))
                    }),
            );
        }
        if event.is_some() && painted {
            footer = footer.child(
                self.bare_control("viewer-reply", UiAction::ImageReply, cx)
                    .flex_shrink_0()
                    .gap(px(6.))
                    .px(px(12.))
                    .py(px(8.))
                    .rounded(px(18.))
                    .bg(rgba(0xffffff26))
                    .text_color(rgb(0xffffff))
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .hover(|style| style.bg(rgba(0xffffff40)))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        Icon::new(IconName::Reply)
                            .size(px(16.))
                            .text_color(rgb(0xffffff)),
                    )
                    .child(t("chat.reply"))
                    .when(self.preview_mode, |d| {
                        d.child(self.record_bounds("viewer-reply"))
                    }),
            );
        }
        footer = footer.when(self.preview_mode, |d| {
            d.child(self.record_bounds("viewer-footer"))
        });

        self.modal_backdrop(
            "viewer-backdrop",
            rgba(0x000000e0),
            Some(|this, window, cx| this.act(UiAction::Close, window, cx)),
            cx,
        )
        .text_color(rgb(0xffffff))
        .child(area)
        .children(top_left)
        .child(top_right)
        .children(arrows)
        .child(footer)
        .when(self.preview_mode, |d| {
            d.child(self.record_bounds("viewer-backdrop"))
        })
        .into_any_element()
    }

    /// Met à jour le décalage de défilement pendant un glissement sur l'image.
    pub(super) fn image_pan_move(&mut self, pos: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(drag) = self.image_drag.as_mut() else {
            return;
        };
        let dx = f32::from(pos.x) - f32::from(drag.start_pos.x);
        let dy = f32::from(pos.y) - f32::from(drag.start_pos.y);
        if !drag.moved && (dx.abs() > 3. || dy.abs() > 3.) {
            drag.moved = true;
        }
        if drag.moved {
            let new_x = f32::from(drag.start_scroll.x) + dx;
            let new_y = f32::from(drag.start_scroll.y) + dy;
            let max = self.image_viewer_scroll.max_offset();
            let clamped_x = new_x.clamp(-f32::from(max.x), 0.);
            let clamped_y = new_y.clamp(-f32::from(max.y), 0.);
            self.image_viewer_scroll
                .set_offset(point(px(clamped_x), px(clamped_y)));
            cx.notify();
        }
    }

    /// Libère le glissement. Si la souris n'a pas bougé, interprète l'événement
    /// comme un clic et bascule le zoom.
    pub(super) fn image_pan_release(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = self.image_drag.take() else {
            return;
        };
        cx.notify();
        if !drag.moved {
            self.act(UiAction::ImageZoom, window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{fit_image, wrap_index};
    #[test]
    fn large_portraits_landscapes_and_small_images_fit_without_distortion_or_upscaling() {
        assert_eq!(fit_image(4000., 2000., 800., 500.), (800., 400.));
        assert_eq!(fit_image(1000., 4000., 800., 500.), (125., 500.));
        assert_eq!(fit_image(100., 50., 800., 500.), (100., 50.));
        assert_eq!(fit_image(0., 50., 800., 500.), (0., 0.));
    }

    #[test]
    fn gallery_navigation_wraps_at_both_ends() {
        assert_eq!(wrap_index(0, 2, -1), 1);
        assert_eq!(wrap_index(1, 2, 1), 0);
        assert_eq!(wrap_index(2, 3, 1), 0);
        assert_eq!(wrap_index(0, 3, -1), 2);
        assert_eq!(wrap_index(0, 1, 1), 0);
        assert_eq!(wrap_index(0, 0, 1), 0);
    }
}
