//! Native counterparts of SoundboardPanel, MemeboardPanel and BoardPanel.css.
use super::*;
use gpui_component::menu::{ContextMenuExt, PopupMenuItem};
use std::hash::{Hash, Hasher};
use std::sync::{LazyLock, Mutex};

/// Boards dont les détails ont déjà été demandés, avec l'instant de la
/// demande. `Event::Details` ne rend pas de marqueur réutilisable (un échec
/// ferait repartir la requête à chaque frame) et `selecting_rooms` est retiré
/// par ce même événement : ce cache borne les demandes à une par minute et par
/// salon. Intérim tant que `Event::Boards` ne porte pas le niveau du board.
static BOARD_DETAILS_REQUESTS: LazyLock<Mutex<HashMap<String, Instant>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn board_details_due(board: &str) -> bool {
    let now = Instant::now();
    let mut requests = BOARD_DETAILS_REQUESTS.lock_or_recover();
    match requests.get(board) {
        Some(at) if now.duration_since(*at) < Duration::from_secs(60) => false,
        _ => {
            requests.insert(board.to_owned(), now);
            true
        }
    }
}

/// Niveau de modération des mèmes (`MemeboardPanel.tsx`, `NIVEAU_MODERATION`) :
/// la suppression du mème d'un autre est réservée à ce niveau **dans le salon
/// des boards**.
const BOARD_MODERATION_LEVEL: i64 = 50;

/// Galerie Voix : `minmax(150px, 1fr)` et `gap: 10` de
/// `VoicePanel.tsx:658`. La largeur des cellules se déduit de ces deux
/// valeurs ; aucune constante de colonnes arbitraire.
const VOICE_CARD_MIN_WIDTH: f32 = 150.;
const VOICE_CARD_GAP: f32 = 10.;

/// Libellés de `TTS_MODEL_LABELS` (`src/services/ttsService.ts`) : le cœur ne
/// renvoie que l'identifiant du modèle.
pub(super) fn tts_model_label(model: &str) -> &str {
    match model {
        "chatterbox" => "Chatterbox",
        "higgs_v3" => "Higgs Audio v3",
        "qwen3_tts" => "Qwen3-TTS",
        other => other,
    }
}

/// Droits d'une carte de board, calculés depuis le salon qui possède les
/// entrées uniquement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct BoardRights {
    pub edit: bool,
    pub delete: bool,
}

/// Reproduit les règles Tauri des cartes :
///
/// - son (`SoundboardPanel.tsx:503-508`) : tout rédacteur du salon des boards
///   voit éditer **et** supprimer, même sur le son d'un autre auteur ;
/// - mème (`MemeboardPanel.tsx:329-334`, `:476`, `:510-512`) : même droit
///   d'écriture pour éditer, mais supprimer le mème d'un autre exige le niveau
///   de modération du salon des boards (`getMemberPowerLevel(roomId, moi) >=
///   50`).
///
/// `level` est le niveau de puissance dans le salon des boards, jamais celui
/// du salon actif : un opérateur du salon actif n'a aucun droit ici s'il n'est
/// pas rédacteur/modérateur du board.
pub(super) fn board_entry_rights(
    meme: bool,
    can_write: bool,
    mine: bool,
    level: Option<i64>,
) -> BoardRights {
    if meme {
        BoardRights {
            edit: can_write,
            delete: mine || level.is_some_and(|level| level >= BOARD_MODERATION_LEVEL),
        }
    } else {
        BoardRights {
            edit: can_write,
            delete: can_write,
        }
    }
}

#[derive(Hash)]
struct BoardCard {
    id: String,
    label: String,
    category: String,
    emoji: String,
    preview: Option<String>,
    tts_model: Option<String>,
    can_edit: bool,
    can_delete: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Grid {
    Strip,
    Bottom,
    Side,
    Library,
}

/// La rangée d'outils se dédouble quand les onglets et le volume ne tiennent
/// plus à côté du champ de recherche et du sélecteur de catégories.
pub(super) const NARROW_STRIP: f32 = 530.;

fn strip_size(width: f32, height: f32) -> (usize, f32, f32) {
    let available = (height - if width < NARROW_STRIP { 124. } else { 88. }).max(0.);
    let rows = ((available + 8.) / 82.).floor().max(1.);
    let card_height = ((available + 8.) / rows - 8.).clamp(38., 98.);
    let columns = ((width - 14.) / 198.).floor().max(1.);
    (rows as usize, card_height, (width - 14.) / columns)
}

#[cfg(test)]
mod tests_board_strip {
    use super::strip_size;

    #[test]
    fn complete_cards_fit_below_the_toolbar() {
        assert_eq!(strip_size(298., 166.), (1, 42., 284.));
        assert_eq!(strip_size(560., 162.), (1, 74., 273.));
        assert_eq!(strip_size(560., 278.), (2, 91., 273.));
    }
}

/// Niveau de puissance dans le salon propriétaire des boards (`board`), jamais
/// celui du salon actif. `None` quand le salon est inconnu : la modération
/// reste alors masquée plutôt que d'emprunter les droits du salon actif.
pub(super) fn board_power_level_for(
    board: Option<&str>,
    details: &HashMap<String, Arc<DetailsSalon>>,
) -> Option<i64> {
    board
        .and_then(|board| details.get(board))
        .map(|details| details.moi)
}

impl SionApp {
    /// Niveau de puissance dans le salon propriétaire des boards (`self.board`),
    /// jamais celui du salon actif. `None` quand le salon est inconnu : la
    /// modération reste alors masquée plutôt que d'emprunter les droits du
    /// salon actif.
    fn board_power_level(&self) -> Option<i64> {
        board_power_level_for(self.board.as_deref(), &self.details)
    }

    fn board_pill(
        &self,
        id: String,
        label: String,
        selected: bool,
        action: UiAction,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let accent_hover = self.hover_fill(p.accent);
        self.bare_control(SharedString::from(id), action, cx)
            .px(px(12.))
            .py(px(5.))
            .rounded_full()
            .border_1()
            .border_color(if selected { p.accent } else { p.border })
            .when(selected, |d| {
                d.bg(p.accent)
                    .text_color(p.on_accent)
                    .hover(move |style| style.bg(accent_hover))
            })
            .when(!selected, |d| d.hover(|style| style.bg(p.high)))
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(label)
    }

    fn board_entries(&self, meme: bool, cx: &App) -> (Vec<BoardCard>, Vec<String>) {
        let index = usize::from(meme);
        let query = self.board_search[index]
            .read(cx)
            .value()
            .trim()
            .to_lowercase();
        let counts = if meme {
            &self.preferences.meme_counts
        } else {
            &self.preferences.sound_counts
        };
        // Les droits de modération sont ceux du salon qui possède les boards,
        // pas du salon actif : Tauri lit `getMemberPowerLevel(roomId, moi)` sur
        // le salon de la soundboard. La sélection d'un salon ne charge pas ses
        // détails ; on les demande une fois, borné par `board_details_due`.
        if !self.preview_mode {
            if let Some(board) = self.board.clone() {
                if !self.details.contains_key(&board) && board_details_due(&board) {
                    self.backend.dispatch(Action::MemberDetails(board));
                }
            }
        }
        let board_level = self.board_power_level();
        let mut entries: Vec<BoardCard> = if meme {
            self.memes
                .iter()
                .map(|e| {
                    let rights = board_entry_rights(
                        true,
                        self.board_can_upload,
                        e.sender_id == self.user_id(),
                        board_level,
                    );
                    BoardCard {
                        id: e.event_id.clone(),
                        label: e.label.clone(),
                        category: e.category.clone(),
                        emoji: e.emoji.clone().unwrap_or_else(|| "🎬".into()),
                        preview: e.apercu_mxc.clone(),
                        tts_model: None,
                        can_edit: rights.edit,
                        can_delete: rights.delete,
                    }
                })
                .collect()
        } else {
            self.sounds
                .iter()
                .filter(|e| e.kind != "voice")
                .map(|e| {
                    let rights = board_entry_rights(
                        false,
                        self.board_can_upload,
                        e.sender_id == self.user_id(),
                        board_level,
                    );
                    BoardCard {
                        id: e.event_id.clone(),
                        label: e.label.clone(),
                        category: e.category.clone(),
                        emoji: e.emoji.clone().unwrap_or_else(|| "🔊".into()),
                        preview: None,
                        tts_model: e.tts_model.clone(),
                        can_edit: rights.edit,
                        can_delete: rights.delete,
                    }
                })
                .collect()
        };
        let mut paths: Vec<String> = entries
            .iter()
            .flat_map(|e| {
                let parts: Vec<_> = e.category.split('/').collect();
                (1..=parts.len())
                    .map(|i| parts[..i].join("/"))
                    .collect::<Vec<_>>()
            })
            .collect();
        paths.sort();
        paths.dedup();
        let selected = self.board_category[index].clone();
        entries.retain(|e| {
            (selected.is_empty()
                || e.category == selected
                || e.category.starts_with(&format!("{selected}/")))
                && (query.is_empty()
                    || format!("{} {}", e.label, e.category)
                        .to_lowercase()
                        .contains(&query))
                && (!self.board_top[index] || counts.get(&e.id).copied().unwrap_or_default() > 0)
        });
        if self.board_top[index] {
            entries.sort_by(|a, b| {
                counts
                    .get(&b.id)
                    .cmp(&counts.get(&a.id))
                    .then(a.label.cmp(&b.label))
            });
        }
        (entries, paths)
    }

    pub(super) fn render_library_grid(
        &mut self,
        meme: bool,
        width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (entries, _) = self.board_entries(meme, cx);
        self.board_grid(meme, entries, width, Grid::Library, cx)
    }

    pub(super) fn render_board(
        &mut self,
        meme: bool,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let index = usize::from(meme);
        let panel = if meme { "memeboard" } else { "soundboard" };
        let zone = self
            .preferences
            .panel_positions
            .get(panel)
            .map(String::as_str)
            .unwrap_or("right");
        let width = self
            .module_bounds
            .borrow()
            .get(panel)
            .map(|bounds| f32::from(bounds.size.width))
            .unwrap_or(self.preferences.layout.size(zone) - 2.);
        let narrow = zone == "top" && width < NARROW_STRIP;
        let horizontal = crate::layout::horizontal(zone);
        let selected = self.board_category[index].clone();
        let (entries, paths) = self.board_entries(meme, cx);
        let mut filters = div()
            .id(SharedString::from(format!("{panel}-filters")))
            .flex()
            .gap(px(8.))
            .px(px(16.))
            .pt(px(4.))
            .pb(px(8.))
            .flex_shrink_0()
            .overflow_x_scroll()
            .child(self.board_pill(
                format!("{panel}-top"),
                "🔥 Top".into(),
                self.board_top[index],
                UiAction::BoardTop(meme),
                cx,
            ))
            .child(
                self.board_pill(
                    format!("{panel}-all"),
                    if meme {
                        t("memeboard.all")
                    } else {
                        t("soundboard.allCategories")
                    }
                    .into(),
                    !self.board_top[index] && selected.is_empty(),
                    UiAction::BoardCategory(meme, String::new()),
                    cx,
                ),
            );
        for path in paths.iter().filter(|path| !path.contains('/')) {
            filters = filters.child(self.board_pill(
                format!("{panel}-cat-{path}"),
                path.clone(),
                !self.board_top[index]
                    && (selected == *path || selected.starts_with(&format!("{path}/"))),
                UiAction::BoardCategory(meme, path.clone()),
                cx,
            ));
        }
        let anchor = if paths
            .iter()
            .any(|path| path.starts_with(&format!("{selected}/")))
        {
            selected.clone()
        } else {
            selected
                .rsplit_once('/')
                .map(|(parent, _)| parent.to_owned())
                .unwrap_or_default()
        };
        let children: Vec<_> = paths
            .iter()
            .filter(|path| {
                path.strip_prefix(&format!("{anchor}/"))
                    .is_some_and(|rest| !rest.contains('/'))
            })
            .cloned()
            .collect();
        let mut subfilters = div()
            .id(SharedString::from(format!("{panel}-subfilters")))
            .flex()
            .gap(px(8.))
            .px(px(16.))
            .pb(px(8.))
            .overflow_x_scroll()
            .flex_shrink_0();
        if !anchor.is_empty() && !children.is_empty() && !self.board_top[index] {
            let parent = anchor
                .rsplit_once('/')
                .map(|(parent, _)| parent.to_owned())
                .unwrap_or_default();
            subfilters = subfilters
                .child(self.board_pill(
                    format!("{panel}-back"),
                    "‹".into(),
                    false,
                    UiAction::BoardCategory(meme, parent),
                    cx,
                ))
                .child(self.board_pill(
                    format!("{panel}-category-all"),
                    t_args(
                        "soundboard.allOf",
                        &[("name", anchor.rsplit('/').next().unwrap_or(&anchor).into())],
                    ),
                    selected == anchor,
                    UiAction::BoardCategory(meme, anchor.clone()),
                    cx,
                ));
            for path in &children {
                subfilters = subfilters.child(self.board_pill(
                    format!("{panel}-sub-{path}"),
                    path.rsplit('/').next().unwrap_or(path).into(),
                    selected == *path,
                    UiAction::BoardCategory(meme, path.clone()),
                    cx,
                ));
            }
        }
        let upload = UiAction::Form(
            if meme {
                FormKind::ImportMeme
            } else {
                FormKind::ImportSound
            },
            String::new(),
        );
        let search = div()
            .relative()
            .flex()
            .items_center()
            .gap(px(8.))
            .min_w_0()
            .flex_1()
            .min_h(px(if horizontal { 30. } else { 38. }))
            .pl(px(if horizontal { 8. } else { 12. }))
            .pr(px(6.))
            .py(px(if horizontal { 1. } else { 3. }))
            .rounded(px(if horizontal { 8. } else { 12. }))
            .bg(p.high)
            .border_1()
            .border_color(p.border)
            .text_color(p.muted)
            .child(Icon::new(IconName::Search).size(px(15.)))
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&self.board_search[index])
                        .appearance(false)
                        .bordered(false)
                        .p_0()
                        .text_size(px(if horizontal { 11. } else { 12. })),
                ),
            )
            .when(self.board_can_upload, |d| {
                d.child(
                    self.bare_control(SharedString::from(format!("add-{panel}")), upload, cx)
                        .relative()
                        .size(px(if horizontal { 24. } else { 26. }))
                        .rounded(px(8.))
                        .bg(p.green.opacity(0.12))
                        .text_color(p.green)
                        .text_size(px(20.))
                        .hover(|style| style.bg(p.green.opacity(0.2)))
                        .tooltip(move |window, cx| {
                            gpui_component::tooltip::Tooltip::new(t(if meme {
                                "memeboard.add"
                            } else {
                                "soundboard.upload"
                            }))
                            .build(window, cx)
                        })
                        .child("+")
                        .child(self.record_bounds(&format!("add-{panel}"))),
                )
            });
        let volume = self.render_board_volume(meme, horizontal, cx);
        let mut tools = div()
            .flex_shrink_0()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(6.));
        if horizontal {
            if !narrow && !meme && self.board_can_upload {
                tools = tools.child(self.board_tabs(true, cx));
            }
            let mut category_items = vec![
                ("🔥 Top".into(), UiAction::BoardTop(meme)),
                (
                    if meme {
                        t("memeboard.all")
                    } else {
                        t("soundboard.allCategories")
                    }
                    .into(),
                    UiAction::BoardCategory(meme, String::new()),
                ),
            ];
            category_items.extend(paths.iter().map(|path| {
                (
                    path.replace('/', " · "),
                    UiAction::BoardCategory(meme, path.clone()),
                )
            }));
            tools = tools
                .child(
                    div()
                        .w(px(240.))
                        .min_w(px(128.))
                        .when(narrow, |d| d.flex_1())
                        .child(search),
                )
                .child(self.labeled_menu(
                    format!("{panel}-category"),
                    if self.board_top[index] {
                        "🔥 Top".into()
                    } else if selected.is_empty() {
                        if meme {
                            t("memeboard.all")
                        } else {
                            t("soundboard.allCategories")
                        }
                        .into()
                    } else {
                        selected.replace('/', " · ")
                    },
                    category_items,
                    cx,
                ));
        } else {
            tools = tools
                .px(px(16.))
                .pt(px(if meme { 0. } else { 12. }))
                .pb(px(if meme { 12. } else { 8. }))
                .child(search);
        }
        let mut body = div().flex_1().min_h_0().min_w_0().flex().flex_col();
        if !meme && !horizontal && self.board_can_upload {
            body = body.child(self.board_tabs(false, cx));
        }
        if !meme && self.board_voice_tab && self.board_can_upload {
            // Voix garde ses onglets, sans les outils réservés aux sons.
            if horizontal {
                body = body.child(
                    div()
                        .px(px(10.))
                        .pt(px(4.))
                        .child(self.board_tabs(true, cx)),
                );
            }
            return body
                .child(self.render_voice_library(width, cx))
                .into_any_element();
        }
        let layout = match zone {
            "top" => Grid::Strip,
            "bottom" => Grid::Bottom,
            _ => Grid::Side,
        };
        let grid = self.board_grid(meme, entries, width, layout, cx);
        if horizontal {
            body = body.px(px(10.)).pb(px(8.)).gap(px(4.));
            let mut row = div().flex().items_center().gap(px(8.));
            if narrow {
                if !meme && self.board_can_upload {
                    row = row.child(self.board_tabs(true, cx));
                }
                body = body
                    .child(row.child(div().flex_1().child(volume)))
                    .child(tools);
            } else {
                body = body.child(
                    row.child(tools.flex_1())
                        .child(div().w(px(140.)).child(volume)),
                );
            }
            body = body.child(grid);
        } else {
            body = body.child(tools).child(filters);
            if !anchor.is_empty() && !children.is_empty() && !self.board_top[index] {
                body = body.child(subfilters);
            }
            body = body.child(grid).child(
                div()
                    .px(px(16.))
                    .py(px(8.))
                    .border_t_1()
                    .border_color(p.border)
                    .bg(p.card)
                    .rounded_b(px(20.))
                    .child(volume),
            );
        }
        body.into_any_element()
    }

    fn board_grid(
        &mut self,
        meme: bool,
        entries: Vec<BoardCard>,
        width: f32,
        layout: Grid,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let index = usize::from(meme);
        let panel = if meme { "memeboard" } else { "soundboard" };
        let p = self.palette;
        let available = (width - 32.).max(100.);
        let columns = if meme {
            ((available + 10.) / 122.).floor().max(1.)
        } else if layout == Grid::Library {
            ((available + 10.) / 178.).floor().max(1.)
        } else {
            2.
        };
        let card_width = if layout == Grid::Bottom {
            210.
        } else {
            (available - 10. * (columns - 1.)) / columns
        };
        if entries.is_empty() {
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .p(px(24.))
                .text_center()
                .text_size(px(12.))
                .text_color(p.outline)
                .child(if self.board_top[index] {
                    t("gpui.ui.your_top_will_fill_up_as_you_play_items")
                } else {
                    t("gpui.ui.no_media_in_this_selection")
                })
                .into_any_element()
        } else if layout == Grid::Strip {
            self.top_board_strip(meme, entries, width, cx)
        } else if layout == Grid::Bottom {
            div()
                .id(SharedString::from(format!("{panel}-grid")))
                .flex_1()
                .min_h_0()
                .min_w_0()
                .flex()
                .gap(px(8.))
                .overflow_x_scroll()
                .items_start()
                .pt(px(4.))
                .children(
                    entries.iter().map(|entry| {
                        self.render_board_card(entry, meme, Some(82.), card_width, cx)
                    }),
                )
                .into_any_element()
        } else {
            // Keep variable-height labels and CSS-grid row alignment, while
            // building only rows near the viewport, even for large libraries.
            let columns = columns as usize;
            let rows = entries.len().div_ceil(columns);
            let mut signature = std::collections::hash_map::DefaultHasher::new();
            entries.hash(&mut signature);
            columns.hash(&mut signature);
            card_width.to_bits().hash(&mut signature);
            self.preferences.font_size.to_bits().hash(&mut signature);
            let signature = signature.finish();
            if self.board_layout_keys[index] != signature {
                self.board_lists[index].reset(rows);
                self.board_layout_keys[index] = signature;
            }
            let entity = cx.entity();
            let liste =
                list(self.board_lists[index].clone(), move |row, _, cx| {
                    entity.update(cx, |this, cx| {
                        div()
                            .w_full()
                            .px(px(16.))
                            .flex()
                            .gap(px(10.))
                            .pb(px(if row + 1 < rows { 10. } else { 0. }))
                            .children(entries.iter().skip(row * columns).take(columns).map(
                                |entry| this.render_board_card(entry, meme, None, card_width, cx),
                            ))
                            .into_any_element()
                    })
                })
                .with_sizing_behavior(ListSizingBehavior::Auto)
                .flex_1()
                .min_h_0()
                .min_w_0()
                .pt(px(4.))
                .pb(px(if meme { 16. } else { 12. }))
                .into_any_element();
            // La liste virtualisée ne peint aucune barre : on la pose en
            // superposition, au survol, comme les autres zones défilantes.
            // `size_full` forçait la hauteur totale et cassait le flex :
            // la liste recevait zéro pixel. Un conteneur flex banal laisse
            // la grille prendre la place restante, la barre se pose dessus.
            div()
                .relative()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .child(liste)
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .right_0()
                        .bottom_0()
                        .w(px(8.))
                        .child(self.scrollbar_over(
                            if meme { "memeboard" } else { "soundboard" },
                            ScrollbarAxis::Vertical,
                            &self.board_lists[index],
                        )),
                )
                .into_any_element()
        }
    }

    /// La bande reste utilisable pendant l'animation, sans construire des
    /// centaines de vignettes et de menus contextuels à chaque frame.
    fn top_board_strip(
        &self,
        meme: bool,
        entries: Vec<BoardCard>,
        width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let panel = if meme { "memeboard" } else { "soundboard" };
        let height = self
            .module_bounds
            .borrow()
            .get(panel)
            .map_or(164., |b| f32::from(b.size.height));
        let (rows, card_height, stride) = strip_size(width, height);
        let height = (card_height + 8.) * rows as f32 - 8.;
        let scroll = self.scroll_handle(&format!("strip-{panel}"));
        let handle: gpui_component::VirtualListScrollHandle = scroll.clone().into();
        let band = gpui_component::h_virtual_list(
            cx.entity(),
            SharedString::from(format!("{panel}-grid")),
            Rc::new(vec![
                size(px(stride), px(height));
                entries.len().div_ceil(rows)
            ]),
            move |this, range, _, cx| {
                range
                    .map(|index| {
                        div()
                            .w(px(stride))
                            .h(px(height))
                            .pr(px(8.))
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .children(entries.iter().skip(index * rows).take(rows).map(|entry| {
                                this.render_board_card(
                                    entry,
                                    meme,
                                    Some(card_height),
                                    stride - 8.,
                                    cx,
                                )
                            }))
                    })
                    .collect::<Vec<_>>()
            },
        )
        .track_scroll(&handle)
        .w_full()
        .h(px(height));
        div()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .on_scroll(move |event, window, cx| {
                let delta = event.delta.pixel_delta(px(20.));
                if delta.x.abs() < px(0.1) {
                    let offset = scroll.offset();
                    if let Some(x) = panels::band_wheel_offset(
                        f32::from(offset.x),
                        f32::from(scroll.max_offset().x),
                        f32::from(delta.y),
                    ) {
                        scroll.set_offset(point(px(x), offset.y));
                        cx.stop_propagation();
                        window.refresh();
                    }
                }
            })
            .child(band)
            .into_any_element()
    }

    fn render_board_card(
        &self,
        entry: &BoardCard,
        meme: bool,
        strip_height: Option<f32>,
        card_width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let panel = if meme { "memeboard" } else { "soundboard" };
        let horizontal = strip_height.is_some();
        let height = strip_height.unwrap_or(82.);
        let enabled = if meme {
            self.preferences.memeboard_enabled
        } else {
            self.preferences.soundboard_enabled
        };
        let favorites = if meme {
            &self.preferences.meme_favorites
        } else {
            &self.preferences.sound_favorites
        };
        let id = entry.id.clone();
        let play = if enabled {
            if meme {
                UiAction::Meme(id.clone())
            } else {
                UiAction::Sound(id.clone())
            }
        } else {
            UiAction::Noop
        };
        let mut visual = div()
            .relative()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .when(!meme, |d| {
                d.size(px((height - 10.).min(38.))).text_size(px(20.))
            })
            .when(meme, |d| {
                d.when(horizontal, |d| d.size(px((height - 16.).clamp(24., 64.))))
                    .when(!horizontal, |d| {
                        d.w_full().h(px((card_width - 12.).max(40.)))
                    })
                    .rounded(px(8.))
                    .overflow_hidden()
                    .text_size(px(28.))
            });
        if let Some(url) = entry.preview.as_ref() {
            visual = visual.child(self.watch_image(url, 256));
            if let Some(image) = self.images.get(url) {
                visual = visual.child(img(image.clone()).size_full().object_fit(ObjectFit::Cover));
            } else {
                visual = visual.child(entry.emoji.clone());
            }
        } else {
            visual = visual.child(entry.emoji.clone());
        }
        let shortcut = self
            .board_shortcut(meme, &id)
            .map(|shortcut| shortcut.key.clone());
        if shortcut.is_none() {
            self.forget_preview_bounds(&format!("board-keycap-{id}"));
        }
        // Mème : la touche coiffe la vignette, en haut à gauche (les actions
        // occupent la droite au survol).
        if meme && let Some(key) = &shortcut {
            visual = visual.child(
                self.keycap(key, true)
                    .absolute()
                    .top(px(4.))
                    .left(px(4.))
                    .child(self.record_bounds(&format!("board-keycap-{id}"))),
            );
        }
        let mut description = div()
            .min_w_0()
            .when(horizontal, |d| d.flex_1().overflow_hidden())
            .child(
                div()
                    .font_family("Sion Heading")
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(12.))
                    .line_height(relative(1.3))
                    .line_clamp(if height < 68. { 1 } else { 2 })
                    .child(if meme {
                        format!("🎬 {}", entry.label)
                    } else {
                        entry.label.clone()
                    }),
            )
            .child(
                div()
                    .text_size(px(10.))
                    .line_height(relative(1.3))
                    .text_color(p.outline)
                    .text_ellipsis()
                    .child(entry.category.replace('/', " · ").to_uppercase()),
            );
        // Son généré (TTS) : même pastille et même modèle que la carte Tauri
        // (`tts.badge` + `tts.generatedWith`). Le cœur ne stocke que l'id.
        if let Some(model) = entry.tts_model.as_deref() {
            description = description.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .min_w_0()
                    .mt(px(2.))
                    .child(
                        div()
                            .flex_shrink_0()
                            .px(px(5.))
                            .py(px(1.))
                            .rounded_full()
                            .bg(p.accent)
                            .text_color(p.on_accent)
                            .text_size(px(9.))
                            .font_weight(FontWeight::BOLD)
                            .child(t("tts.badge")),
                    )
                    .child(
                        div()
                            .text_size(px(10.))
                            .text_color(p.outline)
                            .text_ellipsis()
                            .child(tts_model_label(model).to_owned()),
                    ),
            );
        }
        let mut bg = p.card.to_rgb();
        let foreground = p.text.to_rgb();
        bg.r = bg.r * 0.98 + foreground.r * 0.02;
        bg.g = bg.g * 0.98 + foreground.g * 0.02;
        bg.b = bg.b * 0.98 + foreground.b * 0.02;
        let mut card = div()
            .id(SharedString::from(format!("board-{panel}-{id}")))
            .group("board-card")
            .relative()
            .w(px(card_width))
            .flex_shrink_0()
            .min_w_0()
            .p(px(if horizontal {
                if height < 60. { 4. } else { 8. }
            } else if meme {
                6.
            } else {
                12.
            }))
            .rounded(px(if meme { 12. } else { 14. }))
            .bg(bg)
            .when(!enabled, |d| d.opacity(0.4))
            .cursor_pointer()
            .hover(|d| d.bg(p.high))
            .flex()
            .gap(px(if meme { 6. } else { 8. }))
            .when(horizontal, |d| d.h(px(height)).items_center())
            .when(!horizontal, |d| {
                d.flex_col().max_h(px(if meme {
                    card_width + 52.
                } else if entry.tts_model.is_some() {
                    132.
                } else {
                    120.
                }))
            })
            .on_click(cx.listener(move |this, _, window, cx| this.act(play.clone(), window, cx)))
            .child(visual)
            .child(description);
        // Son : la touche en bas à droite de la carte.
        if !meme && let Some(key) = &shortcut {
            card = card.child(
                self.keycap(key, true)
                    .absolute()
                    .bottom(px(8.))
                    .right(px(8.))
                    .child(self.record_bounds(&format!("board-keycap-{id}"))),
            );
        }
        if entry.can_edit || entry.can_delete {
            let mut actions = div()
                .id(SharedString::from(format!("board-actions-{id}")))
                .absolute()
                .top(px(8.))
                .right(px(8.))
                .flex()
                .gap(px(4.))
                .invisible()
                .group_hover("board-card", |d| d.visible())
                .on_click(|_, _, cx| cx.stop_propagation());
            // Tauri : le crayon suit le droit d'écriture du board ; la corbeille
            // du mème suit l'auteur ou le niveau de modération du board.
            if entry.can_edit {
                actions = actions.child(
                    self.bare_control(
                        SharedString::from(format!("edit-{id}")),
                        UiAction::Form(
                            if meme {
                                FormKind::EditMeme
                            } else {
                                FormKind::EditSound
                            },
                            id.clone(),
                        ),
                        cx,
                    )
                    .p_0()
                    .size(px(24.))
                    .rounded_full()
                    .bg(p.secondary_container)
                    .text_color(p.on_accent_container)
                    .hover(|style| style.bg(p.high))
                    .child(Icon::new(IconName::Pencil).size(px(IconName::Pencil.pixels())))
                    .child(self.record_bounds(&format!("board-edit-action-{id}"))),
                );
            }
            if entry.can_delete {
                actions = actions.child(
                    self.bare_control(
                        SharedString::from(format!("delete-{id}")),
                        UiAction::Form(FormKind::DeleteBoardEntry, id.clone()),
                        cx,
                    )
                    .p_0()
                    .size(px(24.))
                    .rounded_full()
                    .bg(p.error.opacity(0.25))
                    .text_color(p.error)
                    .hover(|style| style.bg(p.error.opacity(0.35)))
                    .child(Icon::new(IconName::Trash).size(px(IconName::Trash.pixels())))
                    .child(self.record_bounds(&format!("board-delete-action-{id}"))),
                );
            }
            card = card.child(actions);
        }
        // Clic droit : raccourci, puis favoris et Modifier, puis Supprimer.
        let mut items: Vec<Option<CardMenuItem>> = vec![Some(CardMenuItem {
            probe: "shortcut",
            label: match &shortcut {
                Some(key) => t_args(
                    "gpui.boardShortcuts.menuChange",
                    &[("combo", crate::shortcuts::display(key))],
                ),
                None => t("gpui.boardShortcuts.menuAssign").to_owned(),
            },
            icon: IconName::Keyboard,
            action: UiAction::BoardShortcutOpen(meme, id.clone()),
            danger: false,
        })];
        if shortcut.is_some() {
            items.push(Some(CardMenuItem {
                probe: "remove-shortcut",
                label: t("gpui.boardShortcuts.menuRemove").to_owned(),
                icon: IconName::X,
                action: UiAction::BoardShortcutClear(meme, id.clone()),
                danger: false,
            }));
        }
        items.push(None);
        items.push(Some(CardMenuItem {
            probe: "favorite",
            label: if favorites.contains(&id) {
                t("gpui.ui.remove_from_favorites")
            } else {
                t("gpui.ui.add_to_favorites")
            }
            .to_owned(),
            icon: IconName::Pin,
            action: UiAction::BoardFavorite(meme, id.clone()),
            danger: false,
        }));
        if entry.can_edit {
            items.push(Some(CardMenuItem {
                probe: "edit",
                label: t("memeboard.edit").into(),
                icon: IconName::Pencil,
                action: UiAction::Form(
                    if meme {
                        FormKind::EditMeme
                    } else {
                        FormKind::EditSound
                    },
                    id.clone(),
                ),
                danger: false,
            }));
        }
        if entry.can_delete {
            items.push(None);
            items.push(Some(CardMenuItem {
                probe: "delete",
                label: t("memeboard.delete").into(),
                icon: IconName::Trash,
                action: UiAction::Form(FormKind::DeleteBoardEntry, id.clone()),
                danger: true,
            }));
        }
        let view = cx.entity().downgrade();
        let bounds = self.module_bounds.clone();
        #[cfg(debug_assertions)]
        let trace = self
            .preview_mode
            .then(|| self.backend.directory.join("preview-layout.json"));
        #[cfg(not(debug_assertions))]
        let trace: Option<std::path::PathBuf> = None;
        let probe = if !horizontal
            && self
                .board_library
                .as_ref()
                .is_some_and(|lib| lib.is_open(meme))
        {
            "library-card"
        } else {
            "board-card"
        };
        card.child(self.record_bounds(&format!("{probe}-{id}")))
            .context_menu(move |mut menu, _, _| {
                menu = menu.min_w(px(220.)).max_w(px(320.));
                for item in &items {
                    let Some(item) = item else {
                        menu = menu.separator();
                        continue;
                    };
                    let view = view.clone();
                    let action = item.action.clone();
                    let label = item.label.clone();
                    let color = item.danger.then_some(p.error);
                    let bounds = bounds.clone();
                    let trace = trace.clone();
                    let probe = format!("board-menu-{}", item.probe);
                    let entry = PopupMenuItem::element(move |_, _| {
                        div()
                            .when_some(color, |d, color| d.text_color(color))
                            .child(label.clone())
                            .child(desktop::bounds_probe(
                                bounds.clone(),
                                trace.clone(),
                                probe.clone(),
                            ))
                    })
                    .icon(Icon::new(item.icon).when_some(color, |icon, color| {
                        icon.text_color(color)
                    }));
                    menu = menu.item(entry.on_click(move |_, window, cx| {
                        let _ = view.update(cx, |this, cx| this.act(action.clone(), window, cx));
                    }));
                }
                menu
            })
            .into_any_element()
    }

    fn render_board_volume(
        &self,
        meme: bool,
        horizontal: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let enabled = if meme {
            self.preferences.memeboard_enabled
        } else {
            self.preferences.soundboard_enabled
        };
        let volume = if meme {
            self.preferences.meme_volume
        } else {
            self.preferences.sound_volume
        };
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .min_w_0()
            .child(
                self.icon_control(
                    if meme { "meme-enable" } else { "sound-enable" },
                    if meme {
                        IconName::Memeboard
                    } else {
                        IconName::Soundboard
                    },
                    UiAction::BoardEnabled(meme),
                    cx,
                )
                .p(px(4.))
                .text_color(if enabled { p.text } else { p.error })
                .tooltip({
                    // Interrupteur : dire ce qu'il coupe, et sa touche.
                    let mut text = t(match (meme, enabled) {
                        (false, true) => "gpui.boardShortcuts.disableSoundboard",
                        (false, false) => "gpui.boardShortcuts.enableSoundboard",
                        (true, true) => "gpui.boardShortcuts.disableMemeboard",
                        (true, false) => "gpui.boardShortcuts.enableMemeboard",
                    })
                    .to_owned();
                    let key = if meme {
                        &self.preferences.memeboard_shortcut
                    } else {
                        &self.preferences.soundboard_shortcut
                    };
                    if !key.is_empty() {
                        text = format!("{text} · {}", crate::shortcuts::display(key));
                    }
                    move |window, cx| {
                        gpui_component::tooltip::Tooltip::new(text.clone()).build(window, cx)
                    }
                }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .when(!enabled, |d| d.opacity(0.4))
                    .child(Slider::new(&self.board_sliders[usize::from(meme)]).disabled(!enabled)),
            )
            .child(
                div()
                    .w(px(30.))
                    .text_right()
                    .text_size(px(if horizontal { 10. } else { 11. }))
                    .text_color(p.muted)
                    .when(!enabled, |d| d.opacity(0.4))
                    .child(format!("{}%", (volume * 100.).round())),
            )
            .into_any_element()
    }

    fn board_tabs(&self, compact: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let mut tabs = div()
            .flex()
            .gap(px(18.))
            .flex_shrink_0()
            .when(!compact, |d| {
                d.px(px(16.)).border_b_1().border_color(p.border)
            });
        for (voices, label) in [
            (false, t("soundboard.tabSounds")),
            (true, t("tts.tab")),
        ] {
            let key = if voices {
                "board-voices-tab"
            } else {
                "board-sounds-tab"
            };
            tabs = tabs.child(
                self.control(key, UiAction::BoardTab(voices), cx)
                    .relative()
                    .rounded_none()
                    .px_0()
                    .py(px(8.))
                    .text_size(px(if compact { 11. } else { 13. }))
                    .font_weight(FontWeight::SEMIBOLD)
                    .border_b_2()
                    .border_color(if self.board_voice_tab == voices {
                        p.accent
                    } else {
                        Hsla::transparent_black()
                    })
                    .when(self.board_voice_tab == voices, |d| d.text_color(p.text))
                    .child(label)
                    .child(self.record_bounds(key)),
            );
        }
        tabs.into_any_element()
    }

    fn render_voice_library(&mut self, width: f32, cx: &mut Context<Self>) -> AnyElement {
        // Une voix ouverte occupe le module : le formulaire inline remplace la
        // galerie (parcours `VoicePanel.tsx`), aucune modale n'est ouverte.
        if self.voice_panel.ouverte.is_some() {
            return self.render_voice_form(cx);
        }
        let p = self.palette;
        let voices: Vec<_> = self
            .sounds
            .iter()
            .filter(|s| s.kind == "voice")
            .cloned()
            .collect();
        // `VoicePanel.tsx:658` : `repeat(auto-fill, minmax(150px, 1fr))`, 10 px
        // d'écart, 16 px de marge. La largeur vient du module réel passé par
        // `render_board` : à 280 px une seule colonne occupe toute la largeur,
        // à 475 px deux colonnes de 216,5 px se la partagent sans vide à droite.
        let width = width.max(1.);
        let pad = if width >= 220. { 16. } else { 8. };
        let available = (width - pad * 2.).max(1.);
        let (columns, card_width) = voice_gallery_layout(available);
        let mut body = div()
            .id("voice-library")
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_y_scroll()
            .px(px(pad))
            .py(px(16.));
        body = body.child(
            div()
                .text_size(px(12.))
                .line_height(relative(1.5))
                .text_color(p.muted)
                .mb(px(12.))
                .child(t("tts.listHint")),
        );
        if voices.is_empty() {
            body = body.child(
                div()
                    .text_size(px(12.))
                    .line_height(relative(1.5))
                    .text_color(p.outline)
                    .mb(px(12.))
                    .child(t("tts.listEmpty")),
            );
        }
        let mut cards: Vec<AnyElement> = voices
            .iter()
            .map(|voice| self.render_voice_card(voice, card_width, cx))
            .collect();
        // L'extrait local est un membre de la même grille, pas un bloc à part
        // (`VoicePanel.tsx:727-737`).
        cards.push(self.render_local_voice_card(card_width, cx));
        // Rangées manuelles : chaque cellule garde la largeur d'une colonne
        // pleine, y compris la dernière rangée partielle ; contrairement à un
        // `flex_wrap` de cartes fixes, les pleines rangées occupent la largeur.
        let mut grid = div()
            .relative()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(VOICE_CARD_GAP));
        while !cards.is_empty() {
            let take = cards.len().min(columns);
            let row: Vec<AnyElement> = cards.drain(..take).collect();
            grid = grid.child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .gap(px(VOICE_CARD_GAP))
                    .children(row),
            );
        }
        grid = grid.child(self.record_bounds("voice-gallery"));
        let zone = self.with_scrollbar("voice-library", ScrollbarAxis::Vertical, body.child(grid));
        // Le cadre est enregistré hors de la zone défilante : un enfant absolu
        // d'une zone défilante est translaté avec le contenu.
        div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(self.record_bounds("voice-library-viewport"))
            .child(zone)
            .into_any_element()
    }

    /// Portrait d'une voix : pastille ronde de 44 px, emoji de repli à 24 px
    /// comme `VoicePanel.tsx:676` (l'avatar générique à initiales utilise
    /// 14 px). L'image passe par le cache et le décodeur partagés.
    fn render_voice_portrait(&mut self, url: Option<&str>, emoji: &str) -> AnyElement {
        let p = self.palette;
        let mut tile = div()
            .size(px(44.))
            .flex_shrink_0()
            .rounded_full()
            .overflow_hidden()
            .bg(p.highest)
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(24.));
        if let Some(url) = url {
            tile = tile.child(self.watch_image(url, 128));
            if let Some(image) = self.images.get(url) {
                return tile
                    .child(
                        img(image.clone())
                            .size_full()
                            .object_fit(ObjectFit::Cover)
                            .rounded_full(),
                    )
                    .into_any_element();
            }
        }
        tile.child(emoji.to_owned()).into_any_element()
    }

    fn render_voice_card(
        &mut self,
        voice: &Son,
        card_width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let label = voice.label.clone();
        let card_key = format!("voice-card-{}", voice.event_id);
        let portrait_key = format!("voice-portrait-{}", voice.event_id);
        let badge_key = format!("voice-badge-{}", voice.event_id);
        // `Son::avatar_url` vient de `com.sion.soundboard.avatar`
        // (`sion.rs:164,204`) : c'est le portrait enregistré avec la voix,
        // jamais l'avatar Matrix de l'auteur. Le repli emoji reste entier.
        let portrait = self.render_voice_portrait(
            voice.avatar_url.as_deref(),
            voice.emoji.as_deref().unwrap_or("🗣️"),
        );
        let header = div()
            .w_full()
            .min_w_0()
            .flex()
            .items_start()
            .justify_between()
            .gap(px(6.))
            .child(
                div()
                    .relative()
                    .flex_shrink_0()
                    .child(portrait)
                    .child(self.record_bounds(&portrait_key)),
            )
            .child(
                div()
                    .relative()
                    .flex_shrink_0()
                    .child(
                        div()
                            .px(px(6.))
                            .py(px(2.))
                            .rounded_full()
                            .bg(p.accent)
                            .text_color(p.on_accent)
                            .text_size(px(10.))
                            .font_weight(FontWeight::BOLD)
                            .child(t("tts.badge")),
                    )
                    .child(self.record_bounds(&badge_key)),
            );
        let mut info = div()
            .w_full()
            .min_w_0()
            .child(
                div()
                    .relative()
                    .w_full()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .line_height(relative(1.4))
                            .line_clamp(1)
                            .child(label.clone()),
                    )
                    .child(self.record_bounds(&format!("voice-label-{}", voice.event_id))),
            )
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(p.muted)
                    .child(t("tts.cardAction")),
            );
        if let Some(model) = voice.tts_model.as_deref() {
            info = info.child(
                div()
                    .relative()
                    .mt(px(2.))
                    .w_full()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(10.))
                            .text_color(p.outline)
                            .line_clamp(1)
                            .child(tts_model_label(model).to_owned()),
                    )
                    .child(self.record_bounds(&format!("voice-model-{}", voice.event_id))),
            );
        }
        let hover_target = p.high;
        let accent = p.accent;
        self.bare_control(
            SharedString::from(card_key.clone()),
            UiAction::VoicePanel(voice_panel::Commande::Ouvrir(voice.event_id.clone())),
            cx,
        )
        .w(px(card_width))
        .min_w_0()
        .p(px(12.))
        .rounded(px(14.))
        .overflow_hidden()
        .border_1()
        .border_color(p.border)
        .bg(p.card)
        .flex_col()
        .items_start()
        .justify_start()
        .gap(px(8.))
        .hover(move |style| style.bg(hover_target).border_color(accent))
        .tooltip(move |window, cx| {
            gpui_component::tooltip::Tooltip::new(label.clone()).build(window, cx)
        })
        .child(header)
        .child(info)
        .child(self.record_bounds(&card_key))
        .into_any_element()
    }

    fn render_local_voice_card(&self, card_width: f32, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let hover_target = p.high;
        let accent = p.accent;
        self.bare_control(
            "new-voice",
            UiAction::Form(FormKind::GenerateVoice, String::new()),
            cx,
        )
        .relative()
        .w(px(card_width))
        .min_w_0()
        .p(px(12.))
        .rounded(px(14.))
        .overflow_hidden()
        .border_1()
        .border_color(p.outline.opacity(0.45))
        .flex_col()
        .items_start()
        .justify_start()
        .gap(px(8.))
        .hover(move |style| style.bg(hover_target).border_color(accent))
        .child(
            div()
                .relative()
                .flex_shrink_0()
                .child(
                    div()
                        .size(px(44.))
                        .rounded_full()
                        .bg(p.high)
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(22.))
                        .text_color(p.muted)
                        .child("+"),
                )
                .child(self.record_bounds("voice-local-portrait")),
        )
        .child(
            div()
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text)
                .line_clamp(1)
                .child(t("tts.useLocal")),
        )
        .child(
            div()
                .text_size(px(11.))
                .text_color(p.muted)
                .child(t("tts.useLocalHint")),
        )
        .child(self.record_bounds("voice-local-card"))
        .into_any_element()
    }
}

/// Largeur utile d'une rangée de la galerie Voix → nombre de colonnes et
/// largeur d'une cellule. Reproduit `repeat(auto-fill, minmax(150px, 1fr))` :
/// `n` colonnes tiennent si `n * 150 + (n - 1) * 10 <= largeur`; la dernière
/// rangée partielle garde la largeur des colonnes pleines.
fn voice_gallery_layout(available: f32) -> (usize, f32) {
    let available = available.max(1.);
    let columns = ((available + VOICE_CARD_GAP) / (VOICE_CARD_MIN_WIDTH + VOICE_CARD_GAP))
        .floor()
        .max(1.) as usize;
    let width = ((available - VOICE_CARD_GAP * (columns - 1) as f32) / columns as f32).max(1.);
    (columns, width)
}

#[cfg(test)]
mod tests_galerie_voix {
    use super::voice_gallery_layout;

    fn proche(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.01
    }

    #[test]
    fn panneau_280_une_colonne_pleine_largeur() {
        // 280 - 2 * 16 = 248 px utiles : une seule carte, toute la largeur.
        let (columns, width) = voice_gallery_layout(248.);
        assert_eq!(columns, 1);
        assert!(proche(width, 248.), "{width}");
    }

    #[test]
    fn panneau_475_deux_colonnes_egales_sans_vide() {
        // 475 - 32 = 443 px utiles : deux cartes de 216,5 px, 10 px d'écart.
        let (columns, width) = voice_gallery_layout(443.);
        assert_eq!(columns, 2);
        assert!(proche(width, 216.5), "{width}");
        assert!(2. * width + 10. <= 443.01);
    }

    #[test]
    fn panneau_640_trois_colonnes_egales() {
        let (columns, width) = voice_gallery_layout(608.);
        assert_eq!(columns, 3);
        assert!(proche(width, 196.), "{width}");
    }

    #[test]
    fn tres_etroit_ne_deborde_pas_de_la_largeur_utile() {
        let (columns, width) = voice_gallery_layout(8.);
        assert_eq!(columns, 1);
        assert!(width <= 8.);
    }
}

#[cfg(test)]
mod tests_droits_boards {
    use super::{board_entry_rights, board_power_level_for, tts_model_label, BoardRights};
    use sion_matrix::DetailsSalon;
    use std::collections::HashMap;
    use std::sync::Arc;

    fn droits(edit: bool, delete: bool) -> BoardRights {
        BoardRights { edit, delete }
    }

    fn details(moi: i64) -> Arc<DetailsSalon> {
        Arc::new(DetailsSalon {
            membres: vec![],
            adhesions: None,
            moi,
            niveau_etat: 50,
            niveau_invitation: 0,
            niveau_suppression: 50,
            peut_ecrire: true,
            regle_acces: None,
            encryption: None,
        })
    }

    #[test]
    fn son_editable_et_supprimable_par_tout_redacteur() {
        // SoundboardPanel.tsx:503-508 : `canUpload` seul décide des deux
        // actions, sans regarder l'auteur.
        assert_eq!(
            board_entry_rights(false, true, false, None),
            droits(true, true)
        );
        assert_eq!(
            board_entry_rights(false, true, true, None),
            droits(true, true)
        );
    }

    #[test]
    fn son_sans_droit_ecriture_ne_montre_aucune_action() {
        // Même l'auteur du son : Tauri enveloppe les deux boutons dans
        // `canUpload`.
        assert_eq!(
            board_entry_rights(false, false, true, Some(100)),
            droits(false, false)
        );
    }

    #[test]
    fn meme_edition_redacteur_et_suppression_auteur_ou_moderateur() {
        // MemeboardPanel.tsx:476, 510-512.
        assert_eq!(
            board_entry_rights(true, true, false, Some(0)),
            droits(true, false)
        );
        assert_eq!(
            board_entry_rights(true, true, true, Some(0)),
            droits(true, true)
        );
        assert_eq!(
            board_entry_rights(true, true, false, Some(50)),
            droits(true, true)
        );
        assert_eq!(
            board_entry_rights(true, false, false, Some(100)),
            droits(false, true)
        );
    }

    #[test]
    fn moderateur_du_salon_actif_sans_droit_sur_le_board() {
        // Le niveau passé est celui du salon des boards ; `None` représente un
        // board dont les détails manquent. Un opérateur du salon actif (niveau
        // 100 ailleurs) ne doit ni éditer ni supprimer le mème d'un autre.
        assert_eq!(
            board_entry_rights(true, false, false, None),
            droits(false, false)
        );
        let details = HashMap::from([
            ("!actif:serveur".to_owned(), details(100)),
            ("!board:serveur".to_owned(), details(10)),
        ]);
        // Le salon actif est modérateur (100), pas le board (10) : c'est le
        // board qui décide, et les entrées chargées viennent de lui.
        assert_eq!(
            board_power_level_for(Some("!board:serveur"), &details),
            Some(10)
        );
        // Board legacy non résolu : les détails du salon actif ne sont jamais
        // empruntés.
        assert_eq!(board_power_level_for(None, &details), None);
    }

    #[test]
    fn seuil_de_moderation_du_board_a_50() {
        assert_eq!(board_entry_rights(true, true, false, Some(49)).delete, false);
        assert_eq!(board_entry_rights(true, true, false, Some(50)).delete, true);
    }

    #[test]
    fn libelles_de_modeles_tts_comme_tauri() {
        assert_eq!(tts_model_label("chatterbox"), "Chatterbox");
        assert_eq!(tts_model_label("higgs_v3"), "Higgs Audio v3");
        assert_eq!(tts_model_label("qwen3_tts"), "Qwen3-TTS");
        assert_eq!(tts_model_label("modele-inconnu"), "modele-inconnu");
    }
}

/// Entrée du menu du clic droit d'une carte de son ou de mème.
#[derive(Clone)]
struct CardMenuItem {
    /// Sonde `board-menu-{probe}` (géométrie d'aperçu).
    probe: &'static str,
    label: String,
    icon: IconName,
    action: UiAction,
    danger: bool,
}
