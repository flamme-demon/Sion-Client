//! Keep Markdown block layout native. gpui-component's nested list flex rows
//! can shrink below their painted text height when measured by a virtual list.
//! Its selectable inline renderer remains useful inside individual blocks.
use super::*;
use crate::ui::matrix_html;
use gpui_component::{ActiveTheme, text::TextViewStyle};
use markdown::mdast::Node;

/// Origine du document : un message `text` est du markdown, un `formatted_body`
/// est déjà du HTML converti en markdown par `matrix_html`. Tauri peint les
/// deux avec des tailles de titre et un cadre de code différents
/// (`MarkdownRenderer.tsx` vs `.matrix-html` de `index.css`).
#[derive(Clone, Copy, PartialEq)]
enum Flavor {
    Markdown,
    Html,
}

impl SionApp {
    /// Corps d'un message, dans l'ordre de Tauri : `formatted_body` HTML en
    /// premier, `text` en repli (HTML absent, vide après assainissement ou
    /// illisible).
    pub(super) fn message_body(
        &mut self,
        id: &str,
        text: &str,
        formatted: Option<&str>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(markdown) = formatted.and_then(matrix_html::formatted_markdown) {
            return self.markdown_document(id, &markdown, Flavor::Html, cx);
        }
        self.markdown_document(id, text, Flavor::Markdown, cx)
    }

    fn markdown_document(
        &mut self,
        id: &str,
        source: &str,
        flavor: Flavor,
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
        self.markdown_block(&node, source, id, 2., flavor, cx)
    }

    fn markdown_block(
        &self,
        node: &Node,
        source: &str,
        id: &str,
        pad: f32,
        flavor: Flavor,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        // Un bloc de code vide (```…``` sans contenu) ne doit pas laisser un
        // cadre noir et un bouton copier sans texte : Tauri n'affiche rien de
        // lisible non plus, et dans l'aperçu d'un épinglé ce cadre se lisait
        // comme un rendu cassé au milieu du message.
        if let Node::Code(block) = node {
            if block.value.trim().is_empty() {
                return div().into_any_element();
            }
        }
        // Une mention Matrix devient une pastille (comme `.matrix-html a[
        // href^=matrix.to]` chez Tauri), qui ne peut pas vivre dans le texte
        // d'un `TextView` : le paragraphe est découpé en segments. Seuls les
        // blocs en ligne sont concernés ; listes, citations et racine
        // continuent de récurser normalement.
        if matches!(node, Node::Paragraph(_) | Node::Heading(_)) && has_mention_child(node) {
            return self.markdown_with_mentions(node, source, id, pad, flavor, cx);
        }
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
                    .relative()
                    .min_w_0()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .flex_shrink_0()
                    .gap(px(2.))
                    .when(prose, |d| d.py(px(2.)))
                    .when(self.preview_mode, |d| {
                        d.child(self.record_bounds(&format!("markdown-root-{id}")))
                    })
                    .children(root.children.iter().enumerate().map(|(i, child)| {
                        self.markdown_block(
                            child,
                            source,
                            &format!("{id}-{i}"),
                            if prose { 0. } else { 2. },
                            flavor,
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
                            format!("{}", list.start.unwrap_or(1) + i as u32)
                        } else {
                            "•".into()
                        };
                        let marker = if list.ordered { format!("{marker}.") } else { marker };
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
                                                    flavor,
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
                    self.markdown_block(child, source, &format!("{id}-{i}"), 0., flavor, cx)
                }))
                .into_any_element(),
            Node::ThematicBreak(_) => div().my(px(10.)).h(px(1.)).bg(p.outline).into_any_element(),
            Node::Definition(_) => div().into_any_element(),
            // gpui-component dimensionne les cellules avec `relative(len)`
            // où `len` est un nombre de caractères (donc 150 = 15 000 %) : le
            // tableau déborde de plusieurs milliers de pixels en largeur et
            // sa hauteur intrinsèque gonfle la bulle. On peint le tableau
            // nous-mêmes, colonnes réparties sur la largeur disponible et
            // cellules qui reviennent à la ligne, comme `.matrix-html table`
            // chez Tauri.
            Node::Table(table) => self.markdown_table(table, source, id, flavor, cx),
            _ => {
                let code = matches!(node, Node::Code(_));
                // Langage annoncé par la clôture (```bash) : affiché en
                // haut à droite, devant le bouton copier ; le code descend
                // sous cette ligne au lieu de passer dessous.
                let language = match node {
                    Node::Code(block) => block.lang.as_deref().is_some_and(|lang| !lang.trim().is_empty()),
                    _ => false,
                };
                // Tauri : `.matrix-html` h1/h2/h3 valent 18/16/14 px et le
                // cadre de code 12 px de rayon et de rembourrage ; le markdown
                // garde 20/17/15 et 16 px.
                let html = flavor == Flavor::Html;
                let heading = move |level: u8| {
                    px(match (html, level) {
                        (true, 1) => 18.,
                        (true, 2) => 16.,
                        (true, 3) => 14.,
                        (true, 4) => 14.,
                        (true, 5) => 13.,
                        (true, _) => 12.,
                        (false, 1) => 20.,
                        (false, 2) => 17.,
                        (false, 3) => 15.,
                        (false, 4) => 14.,
                        (false, 5) => 13.,
                        (false, _) => 12.,
                    })
                };
                // No vertical percentages: the list must measure the complete
                // block before positioning the next message below it.
                let view = TextView::markdown(
                    SharedString::from(id.to_owned()),
                    raw.to_owned(),
                )
                .style(
                    TextViewStyle {
                        is_dark: self.preferences.dark,
                        highlight_theme: cx.theme().highlight_theme.clone(),
                        ..Default::default()
                    }
                    .paragraph_gap(rems(0.5))
                    .heading_font_size(move |level, _| heading(level))
                    .code_block(
                        div()
                            .bg(p.lowest)
                            .rounded(px(if html { 12. } else { 16. }))
                            .border_1()
                            .border_color(p.border)
                            .p(px(if html { 12. } else { 16. }))
                            .when(language, |d| d.pt(px(38.)))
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
                .code_block_actions(move |block, window, cx| {
                    let code = block.code();
                    // « ✓ » deux secondes après la copie, comme Tauri. L'état
                    // vit avec le bloc ; le numéro de clic empêche le délai
                    // d'un clic précédent d'effacer trop tôt le suivant.
                    let key = {
                        use std::hash::{Hash, Hasher};
                        let mut hasher = std::collections::hash_map::DefaultHasher::new();
                        code.hash(&mut hasher);
                        hasher.finish()
                    };
                    let copied = window.use_keyed_state(
                        ElementId::NamedInteger("copy-code-done".into(), key),
                        cx,
                        |_, _| (0_u64, false),
                    );
                    let done = copied.read(cx).1;
                    let language = block.lang().filter(|lang| !lang.trim().is_empty()).map(|lang| {
                        div()
                            .text_size(px(11.))
                            .text_color(p.muted)
                            .child(lang)
                    });
                    let copy = div()
                        .id("copy-code")
                        .px(px(8.))
                        .py(px(4.))
                        .rounded(px(8.))
                        .bg(if done { p.accent_container } else { p.high })
                        .text_color(if done { p.accent } else { p.muted })
                        .text_size(px(11.))
                        .cursor_pointer()
                        .child(if done { "✓" } else { "⎘" })
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(code.to_string()));
                            let click = copied.update(cx, |state, cx| {
                                *state = (state.0 + 1, true);
                                cx.notify();
                                state.0
                            });
                            let copied = copied.clone();
                            cx.spawn(async move |cx| {
                                cx.background_executor().timer(Duration::from_secs(2)).await;
                                let _ = copied.update(cx, |state, cx| {
                                    if state.0 == click {
                                        state.1 = false;
                                        cx.notify();
                                    }
                                });
                            })
                            .detach();
                        });
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .children(language.map(|label| label.pl(px(6.))))
                        .child(copy)
                })
                .selectable(true);
                div()
                    .relative()
                    .min_w_0()
                    .min_h_0()
                    .flex_shrink_0()
                    .when(self.preview_mode, |d| {
                        d.child(self.record_bounds(&format!("markdown-{id}")))
                    })
                    .when(self.preview_mode && code, |d| {
                        d.child(self.record_bounds(&format!("markdown-code-{id}")))
                    })
                    .child(view)
                    .into_any_element()
            }
        }
    }

    /// Tableau natif : colonnes réparties selon le texte le plus long, cellules
    /// qui reviennent à la ligne. Remplace le tableau de gpui-component dont
    /// les largeurs en pourcentage valent des milliers de pour cent.
    fn markdown_table(
        &self,
        table: &markdown::mdast::Table,
        source: &str,
        id: &str,
        flavor: Flavor,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let html = flavor == Flavor::Html;
        let rows: Vec<&Node> = table
            .children
            .iter()
            .filter(|node| matches!(node, Node::TableRow(_)))
            .collect();
        let columns = rows
            .iter()
            .map(|row| row.children().map_or(0, Vec::len))
            .max()
            .unwrap_or(0);
        if columns == 0 || rows.is_empty() {
            return div().into_any_element();
        }
        let cell_text = |cell: &Node| -> String {
            match cell {
                Node::TableCell(cell) => plain_inline_text(&cell.children),
                _ => String::new(),
            }
        };
        let mut widths = vec![4usize; columns];
        for row in &rows {
            for (index, cell) in row.children().into_iter().flatten().enumerate() {
                if index >= columns {
                    break;
                }
                let text = cell_text(cell);
                let longest_word = text
                    .split_whitespace()
                    .map(|word| word.chars().count())
                    .max()
                    .unwrap_or(4);
                // Un poids qui garde le mot le plus long entier (un en-tête
                // « Commit » ne doit pas s'écrire une lettre par ligne) tout
                // en donnant plus de place aux colonnes bavardes.
                let weight = (text.chars().count().min(80) / 3 + longest_word * 2 + 6).max(8);
                widths[index] = widths[index].max(weight);
            }
        }
        // Plancher de largeur : sur quatre colonnes dans une bulle de 420 px,
        // 6 % laissait ~9 px de texte utile et le tableau devenait illisible.
        let floor = (0.72 / columns as f32).min(0.22);
        let mut fractions: Vec<f32> = widths.iter().map(|width| *width as f32).collect();
        for _ in 0..4 {
            let sum: f32 = fractions.iter().sum::<f32>().max(1.);
            let mut raised = false;
            for fraction in &mut fractions {
                if *fraction / sum < floor {
                    *fraction = floor * sum;
                    raised = true;
                }
            }
            if !raised {
                break;
            }
        }
        let sum: f32 = fractions.iter().sum::<f32>().max(1.);
        for fraction in &mut fractions {
            *fraction /= sum;
        }
        let mut frame = div()
            .w_full()
            .min_w_0()
            .rounded(px(if html { 8. } else { 10. }))
            .border_1()
            .border_color(p.border)
            .overflow_hidden()
            .flex()
            .flex_col();
        for (row_index, row) in rows.iter().enumerate() {
            let header = row_index == 0;
            let last_row = row_index + 1 == rows.len();
            let mut line = div()
                .w_full()
                .min_w_0()
                .flex()
                .when(!last_row, |d| d.border_b_1().border_color(p.border));
            let cells = row.children().map(Vec::as_slice).unwrap_or(&[]);
            for column in 0..columns {
                let last_cell = column + 1 == columns;
                let raw = cells
                    .get(column)
                    .and_then(|cell| match cell {
                        Node::TableCell(cell) => cell
                            .position
                            .as_ref()
                            .and_then(|position| {
                                source.get(position.start.offset..position.end.offset)
                            })
                            .map(str::trim),
                        _ => None,
                    })
                    .unwrap_or("");
                let mut cell = div()
                    .w(relative(fractions[column]))
                    .min_w_0()
                    .flex_shrink_1()
                    .px(px(8.))
                    .py(px(if header { 5. } else { 4. }))
                    .when(header, |d| d.bg(p.high))
                    .when(!last_cell, |d| d.border_r_1().border_color(p.border));
                if raw.is_empty() {
                    cell = cell.child(div().h(px(18.)));
                } else {
                    let view = TextView::markdown(
                        SharedString::from(format!("{id}-cell-{row_index}-{column}")),
                        raw.to_owned(),
                    )
                    .style(
                        TextViewStyle {
                            is_dark: self.preferences.dark,
                            highlight_theme: cx.theme().highlight_theme.clone(),
                            ..Default::default()
                        }
                        .paragraph_gap(rems(0.))
                        .code_block(
                            div()
                                .bg(p.lowest)
                                .rounded(px(6.))
                                .p(px(6.))
                                .font_family("Sion Mono")
                                .text_size(px(11.))
                                .line_height(relative(1.5))
                                .style()
                                .clone(),
                        ),
                    )
                    .h_auto()
                    .min_w_0()
                    .flex_shrink_1()
                    .text_size(px(if header { 12.5 } else { 13. }))
                    .line_height(px(if header { 19.4 } else { 20.2 }))
                    .when(header, |view| view.font_weight(FontWeight::SEMIBOLD))
                    .selectable(true);
                    cell = cell.child(view);
                }
                line = line.child(cell);
            }
            frame = frame.child(line);
        }
        div()
            .relative()
            .min_w_0()
            .min_h_0()
            .flex_shrink_0()
            .when(self.preview_mode, |d| {
                d.child(self.record_bounds(&format!("markdown-{id}")))
                    .child(self.record_bounds(&format!("markdown-table-{id}")))
            })
            .child(frame)
            .into_any_element()
    }

    /// Bloc dont descendent une ou plusieurs mentions : le texte et les
    /// pastilles sont posés côte à côte dans une rangée qui se replie, les
    /// liens `matrix.to` devenant des pastilles (fond `primary-container`,
    /// nom en gras, rayon complet — `index.css:374-391`).
    fn markdown_with_mentions(
        &self,
        node: &Node,
        source: &str,
        id: &str,
        pad: f32,
        flavor: Flavor,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let row = div()
            .min_w_0()
            .w_full()
            .flex_shrink_0()
            .flex()
            .flex_wrap()
            .items_center()
            .py(px(pad))
            .when(matches!(node, Node::Heading(_)), |d| d.mb(px(2.)));
        let mut items: Vec<AnyElement> = Vec::new();
        let mut run = String::new();
        let mut index = 0usize;
        for child in node.children().into_iter().flatten() {
            if let Some((user, name)) = mention(child) {
                if !run.trim().is_empty() {
                    items.push(self.inline_run(id, run.trim_end(), &mut index, flavor, cx));
                }
                run.clear();
                let mut pill = div()
                    .flex_shrink_0()
                    .px(px(8.))
                    .py(px(1.))
                    .rounded(px(999.))
                    .bg(p.accent_container)
                    .text_color(p.on_accent_container)
                    .text_size(px(13.3))
                    .line_height(px(18.3))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(name.clone());
                if self.preview_mode {
                    pill = pill.child(self.record_bounds(&format!("mention-{id}-{index}")));
                }
                items.push(
                    self.opens_profile(
                        format!("mention-{id}-{index}"),
                        pill,
                        &user,
                        name.trim_start_matches('@'),
                        None,
                        cx,
                    )
                    .into_any_element(),
                );
                index += 1;
                continue;
            }
            if let Some(position) = child.position() {
                if let Some(raw) = source.get(position.start.offset..position.end.offset) {
                    run.push_str(raw);
                }
            }
        }
        if !run.trim().is_empty() {
            items.push(self.inline_run(id, run.trim_end(), &mut index, flavor, cx));
        }
        row.children(items).into_any_element()
    }

    fn inline_run(
        &self,
        id: &str,
        raw: &str,
        index: &mut usize,
        flavor: Flavor,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let html = flavor == Flavor::Html;
        let view = TextView::markdown(
            SharedString::from(format!("{id}-run-{index}")),
            raw.to_owned(),
        )
        .style(
            TextViewStyle {
                is_dark: self.preferences.dark,
                highlight_theme: cx.theme().highlight_theme.clone(),
                ..Default::default()
            }
            .paragraph_gap(rems(0.))
            .code_block(
                div()
                    .bg(self.palette.lowest)
                    .rounded(px(if html { 12. } else { 16. }))
                    .p(px(if html { 12. } else { 16. }))
                    .style()
                    .clone(),
            ),
        )
        .h_auto()
        .min_w_0()
        .flex_shrink_1()
        .text_size(px(14.))
        .line_height(px(21.7))
        .selectable(true);
        *index += 1;
        view.into_any_element()
    }
}

/// Vrai si un enfant direct du bloc est un lien de mention `matrix.to`.
fn has_mention_child(node: &Node) -> bool {
    node.children()
        .is_some_and(|children| children.iter().any(|child| mention(child).is_some()))
}

/// Identifiant et nom d'affichage d'un lien de mention.
fn mention(node: &Node) -> Option<(String, String)> {
    let Node::Link(link) = node else {
        return None;
    };
    let user = link
        .url
        .strip_prefix(matrix_html::MENTION_SCHEME)
        .map(str::to_owned)
        .or_else(|| matrix_html::mention_user(&link.url))?;
    let name = plain_inline_text(&link.children);
    let name = if name.trim().is_empty() {
        user.clone()
    } else {
        name.trim().to_owned()
    };
    Some((user, name))
}

fn plain_inline_text(children: &[Node]) -> String {
    let mut out = String::new();
    for child in children {
        match child {
            Node::Text(text) => out.push_str(&text.value),
            Node::InlineCode(code) => out.push_str(&code.value),
            other => {
                if let Some(children) = other.children() {
                    out.push_str(&plain_inline_text(children.as_slice()));
                }
            }
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    // `use super::*` importerait l'attribut `test` du prélude GPUI.
    use super::{has_mention_child, mention};
    use crate::ui::matrix_html;

    #[test]
    fn mention_links_from_formatted_html_are_recognised_for_the_pastille() {
        let markdown = matrix_html::formatted_markdown(
            "<p>Bonjour <a href=\"https://matrix.to/#/@picsou:sion.test\">picsou</a> !</p>",
        )
        .unwrap();
        let root = markdown::to_mdast(&markdown, &markdown::ParseOptions::gfm()).unwrap();
        let paragraph = &root.children().unwrap()[0];
        assert!(has_mention_child(paragraph));
        let found = paragraph.children().unwrap().iter().find_map(mention).unwrap();
        assert_eq!(found, ("@picsou:sion.test".to_owned(), "picsou".to_owned()));
    }

    #[test]
    fn a_plain_link_is_not_a_mention() {
        let root = markdown::to_mdast(
            "[lien](https://example.com)",
            &markdown::ParseOptions::gfm(),
        )
        .unwrap();
        let paragraph = &root.children().unwrap()[0];
        assert!(!has_mention_child(paragraph));
    }
}
