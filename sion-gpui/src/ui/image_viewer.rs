use super::*;

pub(super) struct Gallery {
    pub detached: bool,
    pub room: String,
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
}

fn fit_image(width: f32, height: f32, max_width: f32, max_height: f32) -> (f32, f32) {
    if width <= 0. || height <= 0. {
        return (0., 0.);
    }
    let scale = (max_width / width).min(max_height / height).min(1.).max(0.);
    (width * scale, height * scale)
}

impl SionApp {
    pub(super) fn close_image_gallery(&mut self, window: &mut Window) {
        if self.image_gallery.take().is_some() {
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

    pub(super) fn open_chat_image(&mut self, event: &str, image: &str, window: &mut Window) {
        let index = self
            .active_messages()
            .iter()
            .position(|m| m.event_id == event);
        let (messages, detached) = if let Some(index) = index {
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
            images,
            index,
        });
        if detached {
            self.previous_overlay = self.overlay.take();
        }
        self.show_gallery_image(window);
    }

    pub(super) fn navigate_image(&mut self, direction: i32, window: &mut Window) {
        let Some(gallery) = self.image_gallery.as_mut() else {
            return;
        };
        if self.preferences.active_room.as_deref() != Some(gallery.room.as_str()) {
            return;
        }
        let index = gallery
            .index
            .saturating_add_signed(direction as isize)
            .min(gallery.images.len().saturating_sub(1));
        if index == gallery.index {
            return;
        }
        gallery.index = index;
        self.show_gallery_image(window);
    }

    fn show_gallery_image(&mut self, window: &mut Window) {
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
        self.open_image_url(url, name, window);
    }

    pub(super) fn open_image_url(&mut self, url: String, name: String, window: &mut Window) {
        self.stop_inline(window);
        if let Some(request) = self.opening_media.take() {
            self.backend.dispatch(Action::CancelMedia(request));
        }
        self.stop_player(window);
        self.overlay = None;
        self.error = None;
        self.image_viewer_scroll.set_offset(point(px(0.), px(0.)));
        self.focus.focus(window);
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

    pub(super) fn render_image_viewer(
        &self,
        image: Arc<RenderImage>,
        name: &str,
        target: &str,
        zoomed: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let viewport = window.viewport_size();
        let frame_width = (920_f32.min(f32::from(viewport.width) * 0.94) - 58.).max(1.);
        let frame_height = (650_f32.min(f32::from(viewport.height) * 0.90) - 144.).max(1.);
        let intrinsic = image.size(0);
        let (original_width, original_height) = (
            u32::from(intrinsic.width) as f32,
            u32::from(intrinsic.height) as f32,
        );
        let (width, height) = if zoomed {
            (original_width, original_height)
        } else {
            fit_image(original_width, original_height, frame_width, frame_height)
        };
        let picture = div()
            .id("viewer-image")
            .relative()
            .flex_shrink_0()
            .w(px(width))
            .h(px(height))
            .cursor_pointer()
            .on_click(cx.listener(|this, _, window, cx| this.act(UiAction::ImageZoom, window, cx)))
            .child(
                img(image)
                    .w(px(width))
                    .h(px(height))
                    .object_fit(ObjectFit::Contain),
            )
            .when(self.preview_mode, |d| {
                d.child(self.record_bounds("viewer-picture"))
            });
        let canvas = div()
            .w(px(width.max(frame_width)))
            .h(px(height.max(frame_height)))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .child(picture);
        let frame = div()
            .id("image-viewer-frame")
            .track_scroll(&self.image_viewer_scroll)
            .relative()
            .w(px(frame_width))
            .h(px(frame_height))
            .flex_shrink_0()
            .when(zoomed, |d| d.overflow_scroll())
            .when(!zoomed, |d| d.overflow_hidden())
            .child(canvas)
            .when(self.preview_mode, |d| {
                d.child(self.record_bounds("viewer-frame"))
            });
        let mut controls = div()
            .h(px(28.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(12.));
        if let Some(gallery) = self.image_gallery.as_ref().filter(|g| g.images.len() > 1) {
            controls = controls
                .child(
                    self.button(
                        "image-previous",
                        t("chat.previousImage"),
                        UiAction::ImageNavigate(-1),
                        cx,
                    )
                    .disabled(gallery.index == 0)
                    .when(self.preview_mode, |b| {
                        b.relative()
                            .children([self.record_bounds("viewer-previous")])
                    }),
                )
                .child(self.caption(format!("{} / {}", gallery.index + 1, gallery.images.len())))
                .child(
                    self.button(
                        "image-next",
                        t("chat.nextImage"),
                        UiAction::ImageNavigate(1),
                        cx,
                    )
                    .disabled(gallery.index + 1 == gallery.images.len())
                    .when(self.preview_mode, |b| {
                        b.relative().children([self.record_bounds("viewer-next")])
                    }),
                );
        }
        controls = controls
            .child(self.button(
                "image-zoom",
                if zoomed { t("gpui.ui.fit") } else { "Zoom" },
                UiAction::ImageZoom,
                cx,
            ))
            .when(
                self.image_gallery
                    .as_ref()
                    .is_none_or(|g| g.images.len() <= 1),
                |d| {
                    d.child(self.caption(if zoomed {
                        t("gpui.ui.enlarged_view_scroll_to_explore_the_image")
                    } else {
                        t("gpui.ui.image_fitted_to_the_window")
                    }))
                },
            )
            .child(div().flex_1())
            .child(self.button(
                "save-preview",
                t("channels.save"),
                UiAction::Save(target.to_owned(), name.to_owned()),
                cx,
            ));
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(frame)
            .child(controls)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::fit_image;
    #[test]
    fn large_portraits_landscapes_and_small_images_fit_without_distortion_or_upscaling() {
        assert_eq!(fit_image(4000., 2000., 800., 500.), (800., 400.));
        assert_eq!(fit_image(1000., 4000., 800., 500.), (125., 500.));
        assert_eq!(fit_image(100., 50., 800., 500.), (100., 50.));
        assert_eq!(fit_image(0., 50., 800., 500.), (0., 0.));
    }
}
