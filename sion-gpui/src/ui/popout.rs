use super::*;

pub(super) struct VideoPopout {
    pub frame: Option<Arc<RenderImage>>,
}
impl Render for VideoPopout {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(rgb(0x08090d))
            .flex()
            .items_center()
            .justify_center()
            .children(self.frame.as_ref().map(|frame| {
                img(frame.clone())
                    .size_full()
                    .object_fit(ObjectFit::Contain)
            }))
    }
}
