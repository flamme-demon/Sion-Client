//! Keep Markdown block layout native. gpui-component's nested list flex rows
//! can shrink below their painted text height when measured by a virtual list.
//! Its selectable inline renderer remains useful inside individual blocks.
use super::*;
use gpui_component::{ActiveTheme, text::TextViewStyle};
use markdown::mdast::Node;

impl SionApp {
    pub(super) fn message_markdown(
        &mut self,
        id: &str,
        source: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let cached = self
            .message_documents
            .get(id)
            .filter(|(old, _)| old == source)
            .map(|(_, node)| node.clone());
        let node = if let Some(node) = cached {
            node
        } else {
            let Ok(node) = markdown::to_mdast(source, &markdown::ParseOptions::gfm()) else {
                return div().child(source.to_owned()).into_any_element();
            };
            if self.message_documents.len() >= 256 {
                self.message_documents.clear();
            }
            let node = Arc::new(node);
            self.message_documents
                .insert(id.to_owned(), (source.to_owned(), node.clone()));
            node
        };
        self.markdown_block(&node, source, id, 2., window, cx)
    }

    fn markdown_block(
        &self,
        node: &Node,
        source: &str,
        id: &str,
        pad: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let raw = node
            .position()
            .and_then(|position| source.get(position.start.offset..position.end.offset))
            .unwrap_or("");
        match node {
            Node::Root(root) => {
                let prose = root
                    .children
                    .iter()
                    .all(|node| matches!(node, Node::Paragraph(_)));
                div()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .flex_shrink_0()
                    .gap(px(2.))
                    .when(prose, |d| d.py(px(2.)))
                    .children(root.children.iter().enumerate().map(|(i, child)| {
                        self.markdown_block(
                            child,
                            source,
                            &format!("{id}-{i}"),
                            if prose { 0. } else { 2. },
                            window,
                            cx,
                        )
                    }))
                    .into_any_element()
            }
            Node::List(list) => {
                let mut block = div()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .flex_shrink_0()
                    .py(px(4.))
                    .gap(px(4.));
                for (i, item) in list.children.iter().enumerate() {
                    if let Node::ListItem(item) = item {
                        let marker = if let Some(checked) = item.checked {
                            if checked { "☑".into() } else { "☐".into() }
                        } else if list.ordered {
                            format!("{}.", list.start.unwrap_or(1) + i as u32)
                        } else {
                            "•".into()
                        };
                        block = block.child(
                            div()
                                .min_w_0()
                                .flex()
                                .items_start()
                                .flex_shrink_0()
                                .child(
                                    div()
                                        .w(px(22.))
                                        .flex_shrink_0()
                                        .text_right()
                                        .pr(px(6.))
                                        .child(marker),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.))
                                        .children(item.children.iter().enumerate().map(
                                            |(j, child)| {
                                                self.markdown_block(
                                                    child,
                                                    source,
                                                    &format!("{id}-{i}-{j}"),
                                                    0.,
                                                    window,
                                                    cx,
                                                )
                                            },
                                        )),
                                ),
                        );
                    }
                }
                block.into_any_element()
            }
            Node::Blockquote(quote) => div()
                .min_w_0()
                .flex_shrink_0()
                .my(px(6.))
                .pl(px(12.))
                .border_l(px(3.))
                .border_color(p.accent)
                .text_color(p.muted)
                .italic()
                .flex()
                .flex_col()
                .gap(px(2.))
                .children(quote.children.iter().enumerate().map(|(i, child)| {
                    self.markdown_block(child, source, &format!("{id}-{i}"), 0., window, cx)
                }))
                .into_any_element(),
            Node::ThematicBreak(_) => div().my(px(10.)).h(px(1.)).bg(p.outline).into_any_element(),
            Node::Definition(_) => div().into_any_element(),
            _ => {
                let code = matches!(node, Node::Code(_));
                // No vertical percentages: the list must measure the complete
                // block before positioning the next message below it.
                let view = TextView::markdown(
                    SharedString::from(id.to_owned()),
                    raw.to_owned(),
                    window,
                    cx,
                )
                .style(
                    TextViewStyle {
                        is_dark: self.preferences.dark,
                        highlight_theme: cx.theme().highlight_theme.clone(),
                        ..Default::default()
                    }
                    .paragraph_gap(rems(0.5))
                    .heading_font_size(|level, _| {
                        px(match level {
                            1 => 20.,
                            2 => 17.,
                            3 => 15.,
                            4 => 14.,
                            5 => 13.,
                            _ => 12.,
                        })
                    })
                    .code_block(
                        div()
                            .bg(p.lowest)
                            .rounded(px(16.))
                            .border_1()
                            .border_color(p.border)
                            .p(px(16.))
                            .my(px(8.))
                            .font_family("Sion Mono")
                            .text_size(px(12.))
                            .line_height(relative(1.55))
                            .style()
                            .clone(),
                    ),
                )
                .h_auto()
                .min_w_0()
                .flex_shrink_0()
                .text_size(px(14.))
                .line_height(px(21.7))
                .py(px(if code { 0. } else { pad }))
                .code_block_actions(move |block, _, _| {
                    let code = block.code();
                    div()
                        .id("copy-code")
                        .px(px(8.))
                        .py(px(4.))
                        .rounded(px(8.))
                        .bg(p.high)
                        .text_color(p.muted)
                        .text_size(px(11.))
                        .cursor_pointer()
                        .child("⎘")
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(code.to_string()))
                        })
                })
                .selectable(true);
                div()
                    .relative()
                    .min_w_0()
                    .flex_shrink_0()
                    .when(self.preview_mode, |d| {
                        d.child(self.record_bounds(&format!("markdown-{id}")))
                    })
                    .child(view)
                    .into_any_element()
            }
        }
    }
}
