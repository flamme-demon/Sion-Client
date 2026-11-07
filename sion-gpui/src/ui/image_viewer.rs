use super::*;

fn fit_image(width: f32, height: f32, max_width: f32, max_height: f32) -> (f32, f32) {
    if width <= 0. || height <= 0. {
        return (0., 0.);
    }
    let scale = (max_width / width).min(max_height / height).min(1.).max(0.);
    (width * scale, height * scale)
}

impl SionApp {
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
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(frame)
            .child(
                div()
                    .h(px(28.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(self.button(
                        "image-zoom",
                        if zoomed { t("gpui.ui.fit") } else { "Zoom" },
                        UiAction::ImageZoom,
                        cx,
                    ))
                    .child(self.caption(if zoomed {
                        t("gpui.ui.enlarged_view_scroll_to_explore_the_image")
                    } else {
                        t("gpui.ui.image_fitted_to_the_window")
                    }))
                    .child(div().flex_1())
                    .child(self.button(
                        "save-preview",
                        t("channels.save"),
                        UiAction::Save(target.to_owned(), name.to_owned()),
                        cx,
                    )),
            )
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
