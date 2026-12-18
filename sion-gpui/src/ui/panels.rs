use super::*;
use gpui_component::h_virtual_list;
use gpui_component::scroll::ScrollbarHandle as _;
use std::hash::{Hash, Hasher};

#[derive(Clone)]
pub(super) enum MemberRow {
    Header(usize, usize),
    Person(usize, usize, String),
}

#[derive(Clone, Copy)]
enum MemberPresentation {
    Vertical,
    Column,
    Strip,
}

#[derive(Clone)]
pub(super) struct DraggedPanel {
    pub key: String,
}
/// Titre d'un module, partagé par l'en-tête et la carte de glisser
/// (`PANNEAU_TITRES` côté Tauri, `panneaux.ts`).
pub(super) fn panel_title(key: &str) -> &'static str {
    t(match key {
        "members" => "members.title",
        "pins" => "chat.pinnedList",
        "soundboard" => "soundboard.title",
        "memeboard" => "memeboard.title",
        "espaces" => "spaces.title",
        _ => "transcript.title",
    })
}
/// L'aperçu de glisser n'est pas peint ici : `render_workspace` dessine la
/// carte de 230 px qui suit le pointeur (titre, destination, « Relâche pour
/// placer »), comme `ModuleEnMain.tsx`. Cette entité ne porte que la charge
/// du glisser et son type.
impl Render for DraggedPanel {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().w(px(1.)).h(px(1.))
    }
}

/// Avance horizontale d'une bande pour une molette verticale.
///
/// `maximum` est la course *positive* rendue par `ScrollHandle::max_offset`
/// (contenu − fenêtre, 0 quand tout tient, `vendor/gpui/src/elements/div.rs`
/// calcule `scroll_max = (contenu − bornes).max(0)`), `current` est l'offset
/// GPUI (négatif quand on descend) et `delta_y` le delta vertical de la
/// molette (négatif vers le bas). Rend `None` quand la bande tient ou que le
/// geste ne déplace rien : l'événement reste alors au parent.
pub(super) fn band_wheel_offset(current: f32, maximum: f32, delta_y: f32) -> Option<f32> {
    if maximum <= 0. || delta_y == 0. {
        return None;
    }
    let next = (current + delta_y).clamp(-maximum, 0.);
    (next != current).then_some(next)
}

/// Listes de membres à relire après un signal de la synchro : celle du salon
/// touché si elle est en cache ou en cours de lecture (une lecture partie
/// avant la synchro rapporterait l'ancienne liste), toutes sur `None`. Un
/// salon jamais affiché n'est pas lu pour rien.
pub(super) fn member_details_to_refresh<'a>(
    room: Option<String>,
    cached: impl Iterator<Item = &'a String>,
    pending: Option<&str>,
) -> Vec<String> {
    let mut cached: Vec<String> = cached.cloned().collect();
    match room {
        Some(room) => {
            if cached.contains(&room) || pending == Some(room.as_str()) {
                vec![room]
            } else {
                Vec::new()
            }
        }
        None => {
            if let Some(pending) = pending.filter(|p| !cached.iter().any(|c| c == p)) {
                cached.push(pending.to_owned());
            }
            cached.sort();
            cached
        }
    }
}

impl SionApp {
    pub(super) fn panel_visible(&self, key: &str) -> bool {
        if !matches!(key, "soundboard" | "memeboard" | "transcription") {
            return true;
        }
        #[cfg(feature = "native-voice")]
        {
            self.voice.room.is_some()
        }
        #[cfg(not(feature = "native-voice"))]
        {
            false
        }
    }

    pub(super) fn has_zone(&self, zone: &str) -> bool {
        self.preferences.panels.iter().any(|panel| {
            self.panel_visible(panel)
                && self
                    .preferences
                    .panel_positions
                    .get(panel)
                    .map(String::as_str)
                    .unwrap_or("right")
                    == zone
        })
    }

    pub(super) fn render_zone(
        &mut self,
        zone: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let panels: Vec<_> = self
            .preferences
            .panels
            .iter()
            .filter(|panel| {
                self.panel_visible(panel)
                    && self
                        .preferences
                        .panel_positions
                        .get(*panel)
                        .map(String::as_str)
                        .unwrap_or("right")
                        == zone
            })
            .cloned()
            .collect();
        let horizontal = crate::layout::horizontal(zone);
        let height = f32::from(window.viewport_size().height);
        let width = f32::from(window.viewport_size().width);
        let both = self.has_zone("top") && self.has_zone("bottom");
        let size = if horizontal {
            // Garder au moins une carte entière sous les commandes, même si
            // la hauteur enregistrée vient d'un autre type de module.
            let minimum = if zone == "top" {
                let bounds = self.module_bounds.borrow();
                panels
                    .iter()
                    .filter(|p| matches!(p.as_str(), "soundboard" | "memeboard"))
                    .map(|p| match bounds.get(p) {
                        Some(b) if f32::from(b.size.width) >= boards::NARROW_STRIP => 132.,
                        _ => 168.,
                    })
                    .fold(0., f32::max)
            } else {
                0.
            };
            self.preferences
                .layout
                .size(zone)
                .max(minimum)
                .min(height * if both { 0.35 } else { 0.45 })
        } else {
            let sidebar = match self.preferences.layout.sidebar_mode {
                crate::layout::SidebarMode::Hidden => 8.,
                crate::layout::SidebarMode::Rail => 78.,
                _ if width < crate::layout::NARROW_WIDTH => 78.,
                _ => self.preferences.layout.sidebar_width + 6.,
            };
            let remaining = width
                - 24.
                - sidebar
                - 12.
                - if crate::layout::horizontal(&self.preferences.layout.navigation_position) {
                    0.
                } else {
                    76.
                };
            let both = self.has_zone("left") && self.has_zone("right");
            let maximum = if width < 1100. {
                if both {
                    (remaining - 12.) / 2.
                } else {
                    remaining - 16.
                }
            } else if both {
                (remaining - 304.) / 2.
            } else {
                remaining - 280.
            };
            self.preferences.layout.size(zone).min(maximum).max(150.)
        };
        let cards = div()
            .id(SharedString::from(format!("zone-cards-{zone}")))
            .size_full()
            .flex()
            .gap(px(12.))
            .when(horizontal, |d| d.overflow_x_scroll())
            // La colonne défile, comme `.sion-zone-panneaux` de Tauri
            // (`overflow-y:auto`, `src/index.css:589`) : cinq modules dans une
            // zone de 800 px la débordent (5 × 180 + 4 × 12 = 948 px) et le
            // cinquième était jusqu'ici inaccessible. Chaque carte garde sa
            // hauteur minimale et son propre défilement interne.
            .when(!horizontal, |d| d.flex_col().min_h_0().overflow_y_scroll());
        // Une colonne de zone défile **sans barre** : c'est une surface de
        // disposition, pas une liste de contenu (le client Tauri n'en peint
        // aucune sur les rails ni les colonnes). Seuls les modules gardent la
        // leur, quand leur grille déborde vraiment.
        let mut cards = cards.track_scroll(&self.scroll_handle(&format!("zone-cards-{zone}")));
        for panel in panels {
            let dragged = self.disposition.dragging.as_deref() == Some(panel.as_str());
            let previous = format!("panel-{panel}");
            cards = cards.child(
                div()
                    .id(SharedString::from(previous))
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .when(horizontal, |d| d.min_w(px(300.)).h_full())
                    .when(!horizontal, |d| d.min_h(px(180.)).w_full())
                    .rounded(px(20.))
                    .border_1()
                    .border_color(self.palette.border)
                    .bg(self.palette.surface)
                    .overflow_hidden()
                    // Module saisi : la source s'atténue et prend le contour
                    // d'accent (`.sion-module-saisi`, `src/index.css:609`).
                    .when(dragged, |d| {
                        d.opacity(0.45).border_color(self.palette.accent)
                    })
                    .child(self.record_bounds(&panel))
                    .child(self.background_layer(&panel, cx))
                    .child(self.render_panel(&panel, window, cx)),
            );
        }
        let cards = cards;
        div()
            .relative()
            .flex_shrink_0()
            .min_w_0()
            .min_h_0()
            .when(horizontal, |d| d.w_full().h(px(size)))
            .when(!horizontal, |d| d.h_full().w(px(size)))
            .child(self.record_bounds(&format!("zone-{zone}")))
            .child(cards)
            .child(self.resize_handle(
                zone,
                match zone {
                    "left" => "right",
                    "right" => "left",
                    "top" => "bottom",
                    _ => "top",
                },
                cx,
            ))
            .into_any_element()
    }
    pub(super) fn render_panel(
        &mut self,
        panel: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = match panel {
            "members" => "members",
            "pins" => "pins",
            "soundboard" => "soundboard",
            "memeboard" => "memeboard",
            _ => "transcription",
        };
        let title = panel_title(key);
        let count = match key {
            "soundboard" => self.sounds.iter().filter(|s| s.kind != "voice").count(),
            "memeboard" => self.memes.len(),
            "members" => {
                let scope = self
                    .preferences
                    .active_space
                    .as_ref()
                    .filter(|id| id.as_str() != "@dm")
                    .or(self.preferences.active_room.as_ref());
                scope
                    .and_then(|id| self.details.get(id))
                    .or_else(|| {
                        if self.preview_mode {
                            self.preferences
                                .active_room
                                .as_ref()
                                .and_then(|id| self.details.get(id))
                        } else {
                            None
                        }
                    })
                    .map(|d| d.membres.len())
                    .unwrap_or_default()
            }
            "pins" => self
                .preferences
                .active_room
                .as_ref()
                .and_then(|room| self.pins.get(room))
                .map(|rows| rows.len())
                .unwrap_or_default(),
            _ => 0,
        };
        let horizontal = crate::layout::horizontal(
            self.preferences
                .panel_positions
                .get(key)
                .map(String::as_str)
                .unwrap_or("right"),
        );
        let zone = self
            .preferences
            .panel_positions
            .get(key)
            .map(String::as_str)
            .unwrap_or("right");
        let zone_height = self.preferences.layout.size(zone).min(
            f32::from(window.viewport_size().height)
                * if self.has_zone("top") && self.has_zone("bottom") {
                    0.35
                } else {
                    0.45
                },
        );
        let compact_members = key == "members" && horizontal && zone_height <= 160.;
        // Ligne de sous-titre vocal des boards en colonne : le compteur y
        // descend, ce qui rend au titre sa largeur naturelle. Ailleurs (pins,
        // membres, disposition horizontale) il reste dans l'en-tête, à droite.
        let voice_space = (!horizontal && matches!(key, "soundboard" | "memeboard"))
            .then(|| {
                self.preferences
                    .active_space
                    .as_ref()
                    .and_then(|id| self.rooms.iter().find(|room| &room.id == id))
                    .map(|room| room.name.clone())
            })
            .flatten();
        let mut header = div()
            .id(SharedString::from(format!("panel-header-{key}")))
            .relative()
            .px(px(12.))
            .pt(px(10.))
            .pb(px(8.))
            .flex_shrink_0()
            .when(horizontal, |d| d.py(px(4.)))
            .flex()
            .items_center()
            .gap(px(6.))
            .child(self.record_bounds(&format!("panel-header-{key}")))
            .child(
                // Comme `.sion-panneau-titre` de Tauri (`flex: 0 1 auto` et
                // `min-width: 0`) : le titre garde sa largeur naturelle tant
                // que la place le permet ; il ne cède qu'en dernier recours.
                div()
                    .id(SharedString::from(format!("drag-{key}")))
                    .relative()
                    .cursor_move()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .min_w_0()
                    .overflow_hidden()
                    .tooltip(|window, cx| {
                        gpui_component::tooltip::Tooltip::new(t("layout.dragPanel"))
                            .build(window, cx)
                    })
                    .on_drag(DraggedPanel { key: key.into() }, |panel, _, _, cx| {
                        cx.new(|_| panel.clone())
                    })
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_color(self.palette.outline)
                            .child("⠿"),
                    )
                    .child(
                        div()
                            .relative()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .font_family("Sion Heading")
                            .font_weight(FontWeight::BOLD)
                            .text_size(px(13.))
                            .child(self.record_bounds(&format!("panel-title-{key}")))
                            // GPUI 0.2.2 ne sait pas ellipser un titre `nowrap` :
                            // `text_ellipsis()` y réduit le texte à « … » ou le
                            // laisse se replier sur une deuxième ligne cachée.
                            // Le titre est donc peint tel quel, à sa largeur
                            // naturelle ; aux largeurs minimales testées il
                            // tient en entier (le harnais compare au fantôme
                            // `panel-natural-*`). En dessous, il est rogné au
                            // bord au lieu d'être ellipsé — dit et assumé.
                            .child(title),
                    ),
            )
            .when(key == "members" && horizontal, |d| {
                d.child(
                    div()
                        .flex_1()
                        .min_w(px(100.))
                        .max_w(px(240.))
                        .child(self.render_member_search(true)),
                )
            });
        // L'espace libre va au ressort, pas au titre : la pastille de compteur
        // se range à droite, juste avant le menu de disposition.
        header = header.child(div().flex_1());
        if zone == "top" && matches!(key, "soundboard" | "memeboard") {
            let meme = key == "memeboard";
            if meme || !self.board_voice_tab || !self.board_can_upload {
                let id = format!("browse-{key}");
                let active = self
                    .board_library
                    .as_ref()
                    .is_some_and(|lib| lib.is_open(meme));
                header = header.child(
                    self.control(
                        SharedString::from(id.clone()),
                        UiAction::BrowseBoard(meme),
                        cx,
                    )
                    .track_focus(&self.disposition_focus(&id, cx))
                    .relative()
                    .px(px(7.))
                    .h(px(24.))
                    .text_size(px(11.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(self.palette.accent)
                    .when(active, |d| d.bg(self.palette.accent.opacity(0.12)))
                    .child(t("gpui.boardLibrary.browse"))
                    .child(self.record_bounds(&id)),
                );
            }
        }
        if voice_space.is_none() && key != "transcription" {
            header = header.child(self.panel_count_pill(key, count));
        }
        header = header
            .child(
                div()
                    .relative()
                    .flex_shrink_0()
                    .child(self.record_bounds(&format!("panel-menu-{key}")))
                    .child(self.layout_menu(key, cx)),
            )
            .child(
                div()
                    .relative()
                    .flex_shrink_0()
                    .child(self.record_bounds(&format!("panel-close-{key}")))
                    .child({
                        // La croix prend le focus à l'ouverture et le rend à
                        // l'ouvreur à la fermeture (`PanneauLateral.tsx:40-52`).
                        // C'est aussi l'ancre d'Échap : `on_key_down` sur la
                        // carte reçoit l'événement remonté depuis ce contrôle.
                        let focus = self.disposition_focus(&format!("close-{key}"), cx);
                        self.control(
                            SharedString::from(format!("close-{key}")),
                            UiAction::Panel(key),
                            cx,
                        )
                        .track_focus(&focus)
                        .w(px(26.))
                        .h(px(26.))
                        .rounded(px(8.))
                        .text_color(self.palette.accent)
                        .focus(|style| style.bg(self.palette.high))
                        .tooltip(|window, cx| {
                            gpui_component::tooltip::Tooltip::new(t("chat.close")).build(window, cx)
                        })
                        .child(Icon::new(IconName::X).size(px(16.)))
                    }),
            );
        #[cfg(debug_assertions)]
        if self.preview_mode {
            // Largeur naturelle du titre hors du flux : le harnais compare le
            // rectangle du titre visible à cette mesure pour prouver qu'aucune
            // ellipse n'est appliquée.
            header = header.child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .invisible()
                    .whitespace_nowrap()
                    .font_family("Sion Heading")
                    .font_weight(FontWeight::BOLD)
                    .text_size(px(13.))
                    .child(title)
                    .child(self.record_bounds(&format!("panel-natural-{key}"))),
            );
        }
        let body = match key {
            "members" => self.render_members(compact_members, cx),
            "pins" => self.render_pins(window, cx),
            "soundboard" => self.render_board(false, window, cx),
            "memeboard" => self.render_board(true, window, cx),
            _ => self.render_transcripts(cx),
        };
        let mut card = div()
            .id(SharedString::from(format!("panel-card-{key}")))
            .size_full()
            .flex()
            .flex_col()
            .child(header);
        if let Some(space) = voice_space {
            // Sous-titre à gauche (ellipse si la place manque), pastille à
            // droite sur la même ligne, jamais comprimée.
            card = card.child(
                div()
                    .id(SharedString::from(format!("panel-subtitle-{key}")))
                    .relative()
                    .px_3()
                    .pb_2()
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .text_size(px(10.))
                    .text_color(self.palette.muted)
                    .child(self.record_bounds(&format!("panel-subtitle-{key}")))
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_w_0()
                            .line_clamp(1)
                            .child(t_args("boards.voiceContext", &[("space", space)]))
                            .when(self.preview_mode, |d| {
                                d.child(self.record_bounds(&format!("panel-voice-{key}")))
                            }),
                    )
                    .child(self.panel_count_pill(key, count)),
            );
        }
        card.child(body).into_any_element()
    }

    /// Pastille de compteur d'un module : dans l'en-tête à droite, ou sur la
    /// ligne de sous-titre vocal. `flex_shrink_0` + `whitespace_nowrap` : elle
    /// ne se comprime jamais, c'est le titre qui cède.
    fn panel_count_pill(&self, key: &str, count: usize) -> AnyElement {
        div()
            .relative()
            .flex_shrink_0()
            .whitespace_nowrap()
            .px_2()
            .py(px(2.))
            .rounded_full()
            .bg(self.palette.high)
            .text_size(px(10.))
            .text_color(self.palette.muted)
            .child(self.record_bounds(&format!("panel-count-{key}")))
            .child(match key {
                "soundboard" => t_args("soundboard.soundCount", &[("count", count.to_string())]),
                "memeboard" => t_args("memeboard.count", &[("count", count.to_string())]),
                "members" => t_args("members.count", &[("count", count.to_string())]),
                _ => t_args("chat.pinnedMessageCount", &[("count", count.to_string())]),
            })
            .into_any_element()
    }

    /// Sonde de vérification des listes virtualisées, qui n'exposent pas de
    /// `ScrollHandle` : la taille du contenu et la course parcourue sont
    /// encodées par la longueur du rectangle. Le harnais en déduit le pouce
    /// avec la même formule que `gpui-component/src/scroll/scrollbar.rs`.
    fn member_scroll_probes(
        &self,
        key: &str,
        axis: ScrollbarAxis,
        total: f32,
        offset: f32,
    ) -> AnyElement {
        let vertical = axis.is_vertical();
        let total = total.max(0.);
        let travelled = offset.max(0.);
        div()
            .absolute()
            .top_0()
            .left_0()
            .when(vertical, |d| d.w(px(1.)).h(px(total)))
            .when(!vertical, |d| d.h(px(1.)).w(px(total)))
            .child(self.record_bounds(&format!("{key}-total")))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .when(vertical, |d| d.w(px(1.)).h(px(travelled)))
                    .when(!vertical, |d| d.h(px(1.)).w(px(travelled)))
                    .child(self.record_bounds(&format!("{key}-offset"))),
            )
            .into_any_element()
    }

    /// Relit les listes de membres en cache qu'une synchro a touchées
    /// (arrivée, départ, rôle) : sans cela, celle de l'Espace restait figée
    /// jusqu'au changement d'Espace. L'ancienne liste reste affichée jusqu'à
    /// la réponse, sans repasser par « Chargement des membres ». `None` :
    /// des signaux ont été perdus, tout est relu.
    pub(super) fn refresh_member_details(&mut self, room: Option<String>) {
        let rooms = member_details_to_refresh(
            room,
            self.details.keys(),
            self.member_request.as_deref(),
        );
        for room in rooms {
            self.backend.dispatch(Action::MemberDetails(room));
        }
    }
    pub(super) fn render_members(&mut self, compact: bool, cx: &mut Context<Self>) -> AnyElement {
        let active = self.preferences.active_room.clone().unwrap_or_default();
        let scope = self
            .preferences
            .active_space
            .as_ref()
            .filter(|id| id.as_str() != "@dm")
            .cloned()
            .unwrap_or_else(|| active.clone());
        let scope = if self.preview_mode && !self.details.contains_key(&scope) {
            active
        } else {
            scope
        };
        let Some(details) = self.details.get(&scope).cloned() else {
            if !self.preview_mode && self.member_request.as_ref() != Some(&scope) {
                self.member_request = Some(scope.clone());
                self.backend.dispatch(Action::MemberDetails(scope));
            }
            return div()
                .p_3()
                .child(self.caption(t("gpui.ui.loading_members")))
                .into_any_element();
        };
        let query = self.member_search.read(cx).value().trim().to_lowercase();
        let space = self
            .preferences
            .active_space
            .as_ref()
            .and_then(|id| self.rooms.iter().find(|r| &r.id == id));
        let mut vocal: HashMap<String, (usize, Vec<String>)> = HashMap::new();
        for room in self
            .rooms
            .iter()
            .filter(|r| r.has_voice && space.is_none_or(|s| s.space_children.contains(&r.id)))
        {
            for person in self.voice_people(room) {
                // Le module Membres reste une ligne par compte : les appareils
                // d'un même user se regroupent sur son user id Matrix, et un
                // appareil actif l'emporte sur un autre en AFK.
                let group = if person.deafened { 2 } else { 0 };
                let entry = vocal
                    .entry(person.matrix_id)
                    .or_insert((group, Vec::new()));
                if group == 0 {
                    entry.0 = 0;
                }
                if !entry.1.contains(&room.name) {
                    entry.1.push(room.name.clone());
                }
            }
        }
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        (Arc::as_ptr(&details) as usize).hash(&mut hasher);
        scope.hash(&mut hasher);
        query.hash(&mut hasher);
        let mut voices: Vec<_> = vocal.iter().collect();
        voices.sort_by_key(|(id, _)| *id);
        for (id, value) in voices {
            id.hash(&mut hasher);
            value.hash(&mut hasher);
        }
        let fingerprint = hasher.finish();
        if self.members_fingerprint != fingerprint {
            // The geometry trace must not keep rows from a previous filter.
            self.module_bounds
                .borrow_mut()
                .retain(|key, _| !key.starts_with("member-"));
            let mut groups: [Vec<MemberRow>; 4] = std::array::from_fn(|_| Vec::new());
            for (index, member) in details.membres.iter().enumerate() {
                if !query.is_empty()
                    && !member.display_name.to_lowercase().contains(&query)
                    && !member.user_id.to_lowercase().contains(&query)
                {
                    continue;
                }
                let group = vocal.get(&member.user_id).map(|v| v.0).unwrap_or_else(|| {
                    if matches!(member.presence.as_deref(), Some("online" | "unavailable")) {
                        1
                    } else {
                        3
                    }
                });
                let rooms = vocal
                    .get(&member.user_id)
                    .map(|v| v.1.join(", "))
                    .unwrap_or_default();
                groups[group].push(MemberRow::Person(index, group, rooms));
            }
            self.members_rows.clear();
            for (group, entries) in groups.into_iter().enumerate() {
                self.members_rows
                    .push(MemberRow::Header(group, entries.len()));
                self.members_rows.extend(entries);
            }
            self.members_fingerprint = fingerprint;
            self.members_list.reset(self.members_rows.len());
            // Un nouveau filtre ou un nouveau salon repart du début, comme la
            // clé React `${salonMembres}:${filtre}`. Les handles sont bornés
            // (quatre bandes, quatre colonnes) : aucune clé ne fuit avec le
            // fingerprint.
            for handle in &self.members_band {
                handle.set_offset(point(px(0.), px(0.)));
            }
            for handle in &self.members_columns {
                handle.scroll_to_item(0, ScrollStrategy::Top);
            }
        }
        let p = self.palette;
        let horizontal = crate::layout::horizontal(
            self.preferences
                .panel_positions
                .get("members")
                .map(String::as_str)
                .unwrap_or("right"),
        );
        let list = if horizontal {
            let mut columns = div()
                .id("members-columns")
                .flex()
                .gap(px(10.))
                .flex_1()
                .min_w_0()
                .min_h_0()
                .h_full()
                .overflow_x_scroll();
            for group in 0..4 {
                let rows: Vec<_> = self
                    .members_rows
                    .iter()
                    .filter_map(|row| match row {
                        MemberRow::Person(index, g, rooms) if *g == group => {
                            Some((*index, rooms.clone()))
                        }
                        _ => None,
                    })
                    .collect();
                let count = rows.len();
                let data = details.clone();
                let entity = cx.entity();
                // Clé stable : reconstruire les rangées (filtre, présence) ne
                // doit ni recréer le handle ni perdre l'offset au milieu d'un
                // geste. Le reset du filtre est fait avec les handles bornés.
                let id =
                    SharedString::from(format!("member-column-{scope}-{group}-{compact}"));
                let list = if compact {
                    let virtual_handle: gpui_component::VirtualListScrollHandle =
                        self.members_band[group].clone().into();
                    let band_scroll = self.members_band[group].clone();
                    let total = f32::from(band_scroll.bounds().size.width)
                        + f32::from(band_scroll.max_offset().x);
                    let offset = f32::from(band_scroll.offset().x).abs();
                    let band = h_virtual_list(
                        cx.entity(),
                        id,
                        Rc::new(vec![size(px(128.), px(34.)); count]),
                        move |this, range, _, cx| {
                            range
                                .map(|row| {
                                    let (index, rooms) = &rows[row];
                                    div().w(px(128.)).h(px(34.)).pr(px(4.)).child(
                                        this.render_member(
                                            &data.membres[*index],
                                            data.moi,
                                            group,
                                            rooms.clone(),
                                            MemberPresentation::Strip,
                                            cx,
                                        ),
                                    )
                                })
                                .collect::<Vec<_>>()
                        },
                    )
                    .track_scroll(&virtual_handle)
                    .w_full()
                    .h(px(34.));
                    // Le composant h_virtual_list défile sur les deux axes :
                    // une molette verticale ne produit alors aucun delta X
                    // (`vendor/gpui/src/elements/div.rs`, le Y→X n'est fait
                    // que si Y n'est pas aussi Scroll). On convertit donc
                    // localement Y→X, uniquement quand la bande déborde et
                    // qu'aucun geste horizontal n'arrive (trackpad préservé).
                    div()
                        .relative()
                        .w_full()
                        .h(px(34.))
                        .when(self.preview_mode, |d| {
                            d.child(self.record_bounds(&format!("member-band-list-{group}")))
                        })
                        .on_scroll(move |event, window, cx| {
                            let delta = event.delta.pixel_delta(px(20.));
                            if delta.x.abs() >= px(0.1) || delta.y.abs() < px(0.1) {
                                return;
                            }
                            let current = band_scroll.offset();
                            let maximum = band_scroll.max_offset().x;
                            let Some(x) = band_wheel_offset(
                                f32::from(current.x),
                                f32::from(maximum),
                                f32::from(delta.y),
                            ) else {
                                return;
                            };
                            band_scroll.set_offset(point(px(x), current.y));
                            // Ne pas laisser la colonne parente déplacer aussi
                            // son contenu : un seul axe bouge par geste.
                            cx.stop_propagation();
                            window.refresh();
                        })
                        .child(band)
                        .child(
                            div()
                                .absolute()
                                .left_0()
                                .right_0()
                                .bottom_0()
                                .h(px(8.))
                                .overflow_hidden()
                                .when(self.preview_mode, |d| {
                                    d.child(
                                        self.record_bounds(&format!("member-band-strip-{group}")),
                                    )
                                })
                                .when(self.preview_mode, |d| {
                                    d.child(self.member_scroll_probes(
                                        &format!("member-band-{group}"),
                                        ScrollbarAxis::Horizontal,
                                        total,
                                        offset,
                                    ))
                                })
                                .child(self.scrollbar_over(
                                    &format!("member-band-{scope}-{group}"),
                                    ScrollbarAxis::Horizontal,
                                    &self.members_band[group],
                                )),
                        )
                        .into_any_element()
                } else {
                    let column_handle = self.members_columns[group].clone();
                    let total = f32::from(column_handle.content_size().height);
                    let offset = f32::from(column_handle.offset().y).abs();
                    let list = uniform_list(id, count, move |range, _, cx| {
                        entity.update(cx, |this, cx| {
                            range
                                .map(|row| {
                                    let (index, rooms) = &rows[row];
                                    this.render_member(
                                        &data.membres[*index],
                                        data.moi,
                                        group,
                                        rooms.clone(),
                                        MemberPresentation::Column,
                                        cx,
                                    )
                                })
                                .collect::<Vec<_>>()
                        })
                    })
                    .track_scroll(&column_handle)
                    .flex_1()
                    .min_h_0()
                    .w_full();
                    div()
                        .relative()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .when(self.preview_mode, |d| {
                            d.child(self.record_bounds(&format!("member-column-list-{group}")))
                        })
                        .child(list)
                        .child(
                            div()
                                .absolute()
                                .top_0()
                                .right_0()
                                .bottom_0()
                                .w(px(8.))
                                .overflow_hidden()
                                .when(self.preview_mode, |d| {
                                    d.child(self.record_bounds(&format!(
                                        "member-column-strip-{group}"
                                    )))
                                })
                                .when(self.preview_mode, |d| {
                                    d.child(self.member_scroll_probes(
                                        &format!("member-column-{group}"),
                                        ScrollbarAxis::Vertical,
                                        total,
                                        offset,
                                    ))
                                })
                                .child(self.scrollbar_over(
                                    &format!("member-column-{scope}-{group}"),
                                    ScrollbarAxis::Vertical,
                                    &column_handle,
                                )),
                        )
                        .into_any_element()
                };
                columns = columns.child(
                    div()
                        .min_w(px(if compact {
                            if count == 0 { 82. } else { 170. }
                        } else {
                            210.
                        }))
                        .flex_1()
                        .when(compact, |mut d| {
                            d.style().flex_grow = Some(count.clamp(1, 4) as f32);
                            d
                        })
                        .h_full()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .when(group > 0, |d| {
                            d.border_l_1().border_color(p.border).pl(px(if compact {
                                8.
                            } else {
                                10.
                            }))
                        })
                        .child(
                            div()
                                .flex_shrink_0()
                                .py(px(if compact { 2. } else { 6. }))
                                .px(px(4.))
                                .text_size(px(if compact { 9. } else { 10. }))
                                .whitespace_nowrap()
                                .font_weight(FontWeight::BOLD)
                                .text_color(p.outline)
                                .child(format!(
                                    "{} — {count}",
                                    t([
                                        "members.groups.voice",
                                        "members.groups.online",
                                        "members.groups.afk",
                                        "members.groups.offline"
                                    ][group])
                                    .to_uppercase()
                                )),
                        )
                        .child(list),
                );
            }
            columns.into_any_element()
        } else {
            let entity = cx.entity();
            let list = list(self.members_list.clone(), move |index, _, cx| {
                entity.update(cx, |this, cx| match this.members_rows[index].clone() {
                    MemberRow::Header(group, count) => div()
                        .h(px(28.))
                        .flex_shrink_0()
                        .px(px(10.))
                        .pt(px(8.))
                        .text_size(px(10.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(p.outline)
                        .child(format!(
                            "{} — {count}",
                            t([
                                "members.groups.voice",
                                "members.groups.online",
                                "members.groups.afk",
                                "members.groups.offline"
                            ][group])
                            .to_uppercase()
                        ))
                        .into_any_element(),
                    MemberRow::Person(index, group, rooms) => this.render_member(
                        &details.membres[index],
                        details.moi,
                        group,
                        rooms,
                        MemberPresentation::Vertical,
                        cx,
                    ),
                })
            })
            .flex_1()
            .min_h_0()
            .w_full();
            let vertical_handle = self.members_list.clone();
            let total = f32::from(
                vertical_handle.viewport_bounds().size.height
                    + vertical_handle.max_offset_for_scrollbar().y,
            );
            let offset = f32::from(vertical_handle.offset().y).abs();
            div()
                .relative()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .w_full()
                .when(self.preview_mode, |d| {
                    d.child(self.record_bounds("member-vertical-list"))
                })
                .child(list)
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .right_0()
                        .bottom_0()
                        .w(px(8.))
                        .overflow_hidden()
                        .when(self.preview_mode, |d| {
                            d.child(self.record_bounds("member-vertical-strip"))
                        })
                        .when(self.preview_mode, |d| {
                            d.child(self.member_scroll_probes(
                                "member-vertical",
                                ScrollbarAxis::Vertical,
                                total,
                                offset,
                            ))
                        })
                        .child(self.scrollbar_over(
                            "member-vertical",
                            ScrollbarAxis::Vertical,
                            &vertical_handle,
                        )),
                )
                .into_any_element()
        };
        div()
            .id("members-body")
            .flex_1()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .when(!horizontal, |d| {
                d.child(
                    div()
                        .px(px(12.))
                        .py(px(6.))
                        .child(self.render_member_search(false)),
                )
            })
            .child(
                div()
                    .px(px(if horizontal { 10. } else { 6. }))
                    .pb(px(if compact { 4. } else { 12. }))
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(list),
            )
            .into_any_element()
    }

    fn render_member_search(&self, compact: bool) -> AnyElement {
        let p = self.palette;
        div()
            .relative()
            .h(px(if compact { 24. } else { 36. }))
            .flex()
            .items_center()
            .gap(px(if compact { 5. } else { 8. }))
            .px(px(if compact { 8. } else { 12. }))
            .rounded(px(12.))
            .bg(p.high)
            .border_1()
            .border_color(p.border)
            .child(Icon::new(IconName::Search).size(px(if compact { 12. } else { 15. })))
            .child(
                Input::new(&self.member_search)
                    .appearance(false)
                    .bordered(false)
                    .text_size(px(if compact { 11. } else { 12. })),
            )
            .child(self.record_bounds("members-search"))
            .into_any_element()
    }

    fn render_member(
        &mut self,
        member: &sion_matrix::MembreSalon,
        moi: i64,
        group: usize,
        rooms: String,
        presentation: MemberPresentation,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let compact = matches!(presentation, MemberPresentation::Strip);
        let avatar_size = if compact { 24. } else { 36. };
        let row_height = match presentation {
            MemberPresentation::Vertical => 54.,
            MemberPresentation::Column => 48.,
            MemberPresentation::Strip => 34.,
        };
        let mut avatar = div()
            .size(px(avatar_size))
            .relative()
            .flex_shrink_0()
            .child(self.avatar_tile(
                member.avatar_url.as_deref(),
                &member.display_name,
                avatar_size,
                true,
            ));
        if group != 3 || member.presence.as_deref() == Some("offline") {
            avatar = avatar.child(
                div()
                    .absolute()
                    .right_0()
                    .bottom_0()
                    .size(px(if compact { 8. } else { 10. }))
                    .rounded_full()
                    .border_2()
                    .border_color(p.card)
                    .bg(if group != 3 { p.green } else { p.outline }),
            );
        }
        let mut identity = div().flex_1().min_w_0().flex().flex_col().child(
            div()
                .text_size(px(if compact { 12. } else { 14. }))
                .line_height(relative(1.25))
                .text_ellipsis()
                .font_weight(if member.power_level >= 50 {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .text_color(if member.power_level >= 100 {
                    p.accent
                } else if member.power_level >= 50 {
                    p.on_accent_container
                } else {
                    p.text
                })
                .child(member.display_name.clone()),
        );
        if !rooms.is_empty() {
            identity = identity.child(
                div()
                    .text_size(px(if compact { 9. } else { 11. }))
                    .line_height(relative(1.25))
                    .text_color(p.muted)
                    .text_ellipsis()
                    .child(rooms),
            );
        } else if group == 3 && member.presence.is_none() {
            identity = identity.child(
                div()
                    .text_size(px(if compact { 9. } else { 10. }))
                    .line_height(relative(1.25))
                    .text_color(p.muted)
                    .child(t("members.presenceUnknown")),
            );
        }
        let mut row = div()
            .id(SharedString::from(format!("member-{}", member.user_id)))
            .relative()
            .h(px(row_height))
            .flex_shrink_0()
            .px(px(if compact { 4. } else { 8. }))
            .py(px(if compact { 2. } else { 5. }))
            .rounded(px(if compact { 8. } else { 12. }))
            .flex()
            .items_center()
            .gap(px(if compact { 6. } else { 10. }))
            .hover(|d| d.bg(p.card))
            .child(self.record_bounds(&format!("member-{}", member.user_id)))
            .child(avatar)
            .child(identity);
        if group == 2 {
            row = row.child(Icon::new(IconName::HeadphoneOff).size(px(15.)));
        }
        if group == 0 {
            let speaking = self.voice_speaking(&member.user_id);
            let mut wave = div()
                .relative()
                .flex()
                .flex_shrink_0()
                .items_center()
                .justify_center()
                .gap(px(2.))
                .w(px(16.))
                .h(px(16.))
                .text_color(p.green);
            for (i, height) in [6., 12., 15., 9.].into_iter().enumerate() {
                let bar = div()
                    .w(px(2.))
                    .h(px(height))
                    .flex_shrink_0()
                    .rounded_full()
                    .bg(p.green);
                wave = if speaking {
                    wave.child(bar.with_animation(
                        SharedString::from(format!("voice-wave-{}-{i}", member.user_id)),
                        Animation::new(Duration::from_millis(850)).repeat(),
                        move |bar, delta| {
                            let phase = (delta + i as f32 * 200. / 850.) % 1.;
                            let progress = if phase < 0.5 {
                                ease_in_out(phase * 2.)
                            } else {
                                1. - ease_in_out((phase - 0.5) * 2.)
                            };
                            bar.h(px(height * (0.4 + 0.6 * progress)))
                        },
                    ))
                } else {
                    wave.child(bar)
                };
            }
            if self.preview_mode {
                wave = wave.child(self.record_bounds(&format!("voice-wave-{}", member.user_id)));
            }
            row = row.child(wave);
        }
        let _ = moi;
        let (user, name, avatar) = (
            member.user_id.clone(),
            member.display_name.clone(),
            member.avatar_url.clone(),
        );
        let room = self.preferences.active_room.clone().unwrap_or_default();
        row.capture_any_mouse_down(
            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                if event.button == MouseButton::Right {
                    this.open_member_menu(
                        user.clone(),
                        name.clone(),
                        avatar.clone(),
                        room.clone(),
                        event.position,
                        window,
                        cx,
                    );
                    cx.stop_propagation();
                }
            }),
        )
        .into_any_element()
    }

    fn voice_speaking(&self, identity: &str) -> bool {
        #[cfg(feature = "native-voice")]
        {
            if identity == self.user_id() {
                self.voice.local_speaking && !self.voice.muted && !self.voice.deafened
            } else {
                self.voice
                    .speakers
                    .iter()
                    .any(|id| id == identity || id.starts_with(&format!("{identity}:")))
            }
        }
        #[cfg(not(feature = "native-voice"))]
        {
            let _ = identity;
            false
        }
    }

}

#[cfg(test)]
mod member_band_wheel_tests {
    use super::band_wheel_offset;

    #[test]
    fn wheel_uses_a_positive_maximum_and_never_consumes_without_travel() {
        // Contenu qui tient : aucune consommation.
        assert_eq!(band_wheel_offset(0., 0., -20.), None);
        // Molette vers le bas : offset négatif, borné à −course.
        assert_eq!(band_wheel_offset(0., 100., -20.), Some(-20.));
        assert_eq!(band_wheel_offset(-4., 10., -20.), Some(-10.));
        assert_eq!(band_wheel_offset(-95., 100., -20.), Some(-100.));
        assert_eq!(band_wheel_offset(-100., 100., -20.), None);
        // Molette vers le haut : remonte vers 0, jamais au-delà.
        assert_eq!(band_wheel_offset(-10., 100., 5.), Some(-5.));
        assert_eq!(band_wheel_offset(-10., 100., 20.), Some(0.));
        assert_eq!(band_wheel_offset(0., 100., 20.), None);
        // Delta nul : le parent garde l'événement.
        assert_eq!(band_wheel_offset(-10., 100., 0.), None);
        // Une course négative (jamais produite par GPUI) ne consomme pas.
        assert_eq!(band_wheel_offset(-10., -5., -20.), None);
    }
}

#[cfg(test)]
mod member_refresh_tests {
    use super::member_details_to_refresh;

    #[test]
    fn only_cached_or_pending_member_lists_are_read_again() {
        let cached = ["!espace:hs".to_owned(), "!salon:hs".to_owned()];
        // Un membre arrive dans l'Espace affiché : sa liste est relue.
        assert_eq!(
            member_details_to_refresh(Some("!espace:hs".into()), cached.iter(), None),
            vec!["!espace:hs".to_owned()]
        );
        // Salon jamais affiché : rien à relire.
        assert!(member_details_to_refresh(Some("!autre:hs".into()), cached.iter(), None).is_empty());
        // Lecture en cours partie avant la synchro : relue aussi.
        assert_eq!(
            member_details_to_refresh(Some("!autre:hs".into()), cached.iter(), Some("!autre:hs")),
            vec!["!autre:hs".to_owned()]
        );
        // Signaux perdus : tout ce qui est en cache, plus la lecture en cours.
        assert_eq!(
            member_details_to_refresh(None, cached.iter(), Some("!autre:hs")),
            vec!["!autre:hs".to_owned(), "!espace:hs".to_owned(), "!salon:hs".to_owned()]
        );
    }
}
