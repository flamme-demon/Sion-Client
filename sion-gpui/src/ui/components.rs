//! Sion controls with the dimensions of the Tauri components. Native GPUI
//! elements keep the same commands without imposing a library button theme.
use super::*;
use gpui_component::menu::{DropdownMenu, PopupMenuItem};

impl SionApp {
    /// Décision de requête média, pure : jamais pour une image déjà chargée ou
    /// en vol, et jamais avant l'expiration du cooldown d'échec — sinon une
    /// image cassée relancerait une requête à chaque frame.
    pub(super) fn should_request_image(loaded: bool, in_flight: bool, failure_ready: bool) -> bool {
        !loaded && !in_flight && failure_ready
    }
    /// Rend, chaque minute, les images qui ne sont plus à l'écran depuis
    /// longtemps (`IMAGE_IDLE`), avec leur place dans la mémoire graphique.
    pub(super) fn watch_idle_images(window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |view, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(60)).await;
                let released = view.update_in(cx, |this, window, _| {
                    let now = Instant::now();
                    let idle = crate::image_cache::IMAGE_IDLE;
                    for key in this.image_budget.take_idle(now, idle) {
                        if let Some(image) = this.images.remove(&key) {
                            let _ = window.drop_image(image);
                        }
                        this.image_requests.remove(&key);
                    }
                    for key in this.emoji_budget.take_idle(now, idle) {
                        if let Some(Some(image)) = this.emoji_images.remove(&key) {
                            let _ = window.drop_image(image);
                        }
                    }
                });
                if released.is_err() {
                    break;
                }
            }
        })
        .detach();
    }
    /// Loading from paint avoids requesting hundreds of off-screen thumbnails
    /// while constructing a scrolling board. Updating recency does not notify
    /// the view: only a finished image load needs another frame.
    pub(super) fn watch_image(&self, url: &str, max_side: u32) -> AnyElement {
        let url = url.to_owned();
        let view = self.image_owner.clone();
        div().absolute().inset_0().child(canvas(
            |bounds,window,_|bounds.intersects(&window.content_mask().bounds),
            move|_,visible,_,cx|{
                if !visible {return;}
                cx.defer(move|cx|{
                    let _=view.update(cx,|this,_|{
                        this.image_budget.touch(&url);
                        if Self::should_request_image(
                            this.images.contains_key(&url),
                            this.image_requests.contains(&url),
                            this.image_failed.ready(&url),
                        ) && this.image_requests.insert(url.clone()) {
                            this.image_load_count+=1;
                            #[cfg(debug_assertions)]
                            if this.preview_mode {
                                let _=std::fs::write(this.backend.directory.join("preview-images.json"),json!({"requests":this.image_load_count,"bytes":this.image_budget.bytes()}).to_string());
                            }
                            this.backend.request_sized_image(url,max_side);
                        }
                    });
                });
            },
        ).size_full()).into_any_element()
    }
    pub(super) fn control(
        &self,
        id: impl Into<ElementId>,
        action: UiAction,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        self.bare_control(id, action, cx)
            .hover(|style| style.bg(self.palette.high))
    }
    /// `control` sans style de survol : GPUI n'en accepte qu'un par
    /// élément, l'appelant pose le sien.
    pub(super) fn bare_control(
        &self,
        id: impl Into<ElementId>,
        action: UiAction,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id(id)
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(10.))
            .text_color(self.palette.muted)
            .line_height(relative(1.5))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, window, cx| this.act(action.clone(), window, cx)))
    }
    /// Teinte de survol d'un fond plein : on assombrit la couleur au lieu de
    /// la remplacer par `p.high` (qui rendrait le libellé `on_accent`
    /// illisible).
    pub(super) fn hover_fill(&self, color: Hsla) -> Hsla {
        Hsla {
            l: (color.l - 0.08).max(0.),
            ..color
        }
    }
    /// Base d'un bouton plein à l'accent : fond accent, libellé `on_accent`,
    /// survol = même teinte un peu plus foncée.
    pub(super) fn filled_control(
        &self,
        id: impl Into<ElementId>,
        action: UiAction,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let hover = self.hover_fill(p.accent);
        self.bare_control(id, action, cx)
            .text_color(p.on_accent)
            .bg(p.accent)
            .hover(move |style| style.bg(hover))
    }
    pub(super) fn filled_button(
        &self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        action: UiAction,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        // Le survol fonce légèrement l'accent. `control()` poserait `p.high`
        // sur un libellé `on_accent` : le bouton paraîtrait s'effacer.
        self.filled_control(id, action, cx)
            .px(px(14.))
            .py(px(8.))
            .min_h(px(36.))
            .rounded(px(10.))
            .text_size(px(13.))
            .child(label.into())
    }
    /// Bouton du pied d'une fenêtre de dialogue, aux mesures des fenêtres
    /// d'import : 36 px, coins de 10 px, libellé semi-gras de 13 px.
    /// Secondaire (Annuler), principal (accent) ou destructif (erreur) ; un
    /// bouton inactif garde sa place, atténué, sans action.
    pub(super) fn dialog_button(
        &self,
        id: &'static str,
        label: impl Into<SharedString>,
        action: UiAction,
        style: DialogButton,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let action = if enabled { action } else { UiAction::Noop };
        let base = match style {
            DialogButton::Secondary => self
                .bare_control(id, action, cx)
                .bg(p.highest)
                .text_color(p.text)
                .hover(move |style| style.bg(p.high)),
            DialogButton::Primary => self.filled_control(id, action, cx),
            DialogButton::Danger => self.danger_control(id, action, cx),
        };
        base.relative()
            .min_h(px(36.))
            .px(px(16.))
            .py(px(8.))
            .rounded(px(10.))
            .text_size(px(13.))
            .font_weight(FontWeight::SEMIBOLD)
            .when(!enabled, |d| d.opacity(0.5).cursor(CursorStyle::Arrow))
            .child(label.into())
            .child(self.record_bounds(id))
    }
    /// Base d'un bouton destructif : fond erreur, libellé `on_accent`,
    /// survol = même teinte un peu plus foncée. Le libellé reste lisible.
    pub(super) fn danger_control(
        &self,
        id: impl Into<ElementId>,
        action: UiAction,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let hover = self.hover_fill(p.error);
        self.bare_control(id, action, cx)
            .text_color(p.on_accent)
            .bg(p.error)
            .hover(move |style| style.bg(hover))
    }
    /// Champ de sélection d'un panneau (Paramètres, options de partage).
    ///
    /// `labeled_menu` (desktop.rs) pose son libellé dans un `flex_none` centré :
    /// un texte plus large que le champ déborde des deux côtés au lieu d'être
    /// coupé (constaté sur « Automatique — le meilleur pour tous » dans le
    /// panneau de 280 px). Ici le libellé vit dans une boîte de largeur connue,
    /// donc `text_ellipsis()` y coupe réellement avant le chevron et le champ
    /// garde la largeur de sa carte. La liste déroulante s'élargit à son
    /// contenu et montre les libellés entiers. `labeled_menu` reste inchangé
    /// pour ses autres appelants.
    ///
    /// `bounds_key` / `label_bounds_key` sont relevés pour le harnais, qui
    /// vérifie que le libellé tient dans le champ.
    pub(super) fn panel_select(
        &self,
        id: &str,
        label: String,
        choices: Vec<(String, UiAction)>,
        label_width: f32,
        bounds_key: &str,
        label_bounds_key: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let view = cx.entity().downgrade();
        let field = Button::new(SharedString::from(id.to_owned()))
            .ghost()
            .xsmall()
            .w_full()
            .h(px(36.))
            .px(px(10.))
            .rounded(px(12.))
            .border_2()
            .border_color(p.outline_variant)
            .bg(p.high)
            .text_size(px(12.))
            .text_color(p.text)
            .child(
                div()
                    .relative()
                    .w(px(label_width))
                    .flex_shrink_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(label)
                    .child(self.record_bounds(label_bounds_key)),
            )
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                for (label, action) in &choices {
                    let view = view.clone();
                    let action = action.clone();
                    menu = menu.item(PopupMenuItem::new(label.clone()).on_click(
                        move |_, window, cx| {
                            let _ =
                                view.update(cx, |this, cx| this.act(action.clone(), window, cx));
                        },
                    ));
                }
                menu
            });
        div()
            .relative()
            .w_full()
            .h(px(36.))
            .child(field)
            .child(self.record_bounds(bounds_key))
            .into_any_element()
    }
    /// Voile commun à toutes les fenêtres modales.
    ///
    /// Un simple `absolute().inset_0()` ne bloque rien : GPUI ne livre le
    /// survol, les clics et la molette qu'aux hitboxes, et celles du contenu
    /// peint dessous restaient actives (le fil du salon défilait sous les
    /// Paramètres du salon). Le voile possède donc toute la fenêtre
    /// (`occlude`) et absorbe la molette ; un clic sur le fond ferme la
    /// modale quand `on_close` est fourni. Le panneau appelant doit stopper la
    /// propagation de ses propres `on_mouse_down` pour ne pas se refermer, et
    /// laisser ses zones défilantes traiter la molette avant ce voile (phase
    /// bulle : le plus profond d'abord).
    pub(super) fn modal_backdrop(
        &self,
        id: impl Into<ElementId>,
        tint: impl Into<gpui::Fill>,
        on_close: Option<fn(&mut Self, &mut Window, &mut Context<Self>)>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let mut backdrop = div()
            .id(id)
            .absolute()
            .inset_0()
            .bg(tint)
            .occlude()
            .on_scroll(|_, _, cx| cx.stop_propagation());
        if let Some(close) = on_close {
            backdrop = backdrop.on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                    close(this, window, cx);
                    cx.notify();
                }),
            );
        }
        backdrop
    }
    pub(super) fn icon_control(
        &self,
        id: impl Into<ElementId>,
        icon: IconName,
        action: UiAction,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        self.control(id, action, cx)
            .p(px(8.))
            .child(Icon::new(icon).size(px(icon.pixels())))
    }
    pub(super) fn panel_tab(
        &self,
        id: &'static str,
        title: &'static str,
        icon: IconName,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        self.control(id, UiAction::Panel(id), cx)
            .px(px(10.))
            .py(px(7.))
            .gap(px(6.))
            .text_size(px(11.))
            .when(self.preferences.panels.iter().any(|key| key == id), |d| {
                d.bg(self.palette.high).text_color(self.palette.accent)
            })
            .child(Icon::new(icon).size(px(16.)))
            .child(title)
    }
    pub(super) fn avatar_tile(
        &mut self,
        url: Option<&str>,
        name: &str,
        dimension: f32,
        round: bool,
    ) -> AnyElement {
        self.tile(url, name, dimension, round, true)
    }
    /// Même tuile sans fond : une icône de salon ou d'espace ne doit pas
    /// s'afficher sur un carré gris, contrairement aux avatars à initiales.
    pub(super) fn bare_tile(
        &mut self,
        url: Option<&str>,
        name: &str,
        dimension: f32,
        round: bool,
    ) -> AnyElement {
        self.tile(url, name, dimension, round, false)
    }
    fn tile(
        &mut self,
        url: Option<&str>,
        name: &str,
        dimension: f32,
        round: bool,
        fond: bool,
    ) -> AnyElement {
        let p = self.palette;
        let mut tile = div()
            .relative()
            .size(px(dimension))
            .flex_shrink_0()
            .overflow_hidden()
            .when(fond, |d| d.bg(p.highest))
            .text_color(p.muted)
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(if dimension >= 32. {
                14.
            } else {
                dimension * 0.5
            }))
            .font_weight(FontWeight::SEMIBOLD)
            .when(round, |d| d.rounded_full())
            .when(!round, |d| d.rounded(px(6.)));
        if let Some(url) = url {
            tile = tile.child(self.watch_image(url, 128));
            if let Some(image) = self.images.get(url) {
                return tile
                    .child(
                        img(image.clone())
                            .size_full()
                            .object_fit(ObjectFit::Cover)
                            .when(round, |d| d.rounded_full())
                            .when(!round, |d| d.rounded(px(6.))),
                    )
                    .into_any_element();
            }
        }
        tile = tile.child(
            name.chars()
                .next()
                .unwrap_or('?')
                .to_uppercase()
                .to_string(),
        );
        tile.into_any_element()
    }
    pub(super) fn channel_icon(&mut self, room: &Salon, compact: bool, probe: bool) -> AnyElement {
        if self.admin_room() == Some(room.id.as_str()) {
            return Icon::new(IconName::Shield)
                .size(px(if compact { 20. } else { 16. }))
                .text_color(self.palette.accent)
                .into_any_element();
        }
        // MP : rond à l'initiale colorée, ou l'avatar du correspondant quand
        // le cœur l'a trouvé dans le profil local. Les dimensions restent
        // celles des MP existantes (20 px en rail, 18 px en liste large).
        if room.is_dm {
            let taille = if compact { 20. } else { 18. };
            return self.dm_tile(room, taille, probe, compact);
        }
        // Un salon vocal se repère à son haut-parleur : c'est le glyphe de la
        // liste Tauri, et il remplace le `#` des salons textuels.
        // Rail réduit, salon sans logo : le haut-parleur ou l'initiale seule
        // ne distinguaient pas les salons entre eux. Pastille colorée à
        // l'initiale, couleur stable tirée de l'identifiant (ajout GPUI).
        if compact && !room.is_dm && room.icon.is_none() {
            let taille = 22.;
            let tile = div()
                .size(px(taille))
                .rounded(px(6.))
                .bg(initial_color(&room.id))
                .text_color(gpui::white())
                .text_size(px(12.))
                .font_weight(FontWeight::BOLD)
                .flex()
                .items_center()
                .justify_center()
                .child(room_initial(&room.name));
            if !room.has_voice {
                return tile.into_any_element();
            }
            return div()
                .relative()
                .size(px(taille))
                .child(tile)
                .child(
                    div()
                        .absolute()
                        .bottom(px(-3.))
                        .right(px(-4.))
                        .size(px(14.))
                        .rounded_full()
                        .bg(self.palette.surface)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            Icon::new(IconName::Volume2)
                                .size(px(10.))
                                .text_color(self.palette.outline),
                        ),
                )
                .into_any_element();
        }
        // Salon vocal qui a sa propre icône : on garde l'icône et on pose le
        // haut-parleur en badge — l'emoji identifie le salon, le haut-parleur
        // dit qu'il est vocal.
        if room.has_voice && !room.is_dm && room.icon.is_some() {
            let taille = if compact { 22. } else { 18. };
            return div()
                .relative()
                .size(px(taille))
                .child(self.bare_tile(room.icon.as_deref(), &room.name, taille, false))
                .child(
                    div()
                        .absolute()
                        .bottom(px(-3.))
                        .right(px(-4.))
                        .size(px(14.))
                        .rounded_full()
                        .bg(self.palette.surface)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            // Même couleur que les autres glyphes de salon : un
                            // badge en accent attirait l'œil plus que le salon.
                            Icon::new(IconName::Volume2)
                                .size(px(10.))
                                .text_color(self.palette.outline),
                        ),
                )
                .into_any_element();
        }
        if room.has_voice && !room.is_dm {
            return Icon::new(IconName::Volume2)
                .size(px(if compact { 18. } else { 14. }))
                .text_color(self.palette.outline)
                .into_any_element();
        }
        if room.icon.is_some() || compact {
            self.bare_tile(
                room.icon.as_deref(),
                &room.name,
                if compact { 20. } else { 18. },
                false,
            )
        } else {
            Icon::new(IconName::Hash)
                .size(px(14.))
                .text_color(self.palette.outline)
                .into_any_element()
        }
    }
    /// Pastille ronde d'un MP. L'avatar du correspondant (ou le logo explicite
    /// du salon) est peint sans fond dès qu'il est chargé ; tant qu'il ne
    /// l'est pas — ou s'il n'existe pas — l'initiale blanche reste lisible sur
    /// la teinte stable de la personne.
    fn dm_tile(&mut self, room: &Salon, dimension: f32, probe: bool, compact: bool) -> AnyElement {
        let teinte = initial_color(dm_avatar_key(room));
        // Sonde de géométrie du vérificateur : le rectangle réel de la tuile,
        // pas un décalage supposé depuis la ligne. La clé porte la surface :
        // la liste large et le rail compact peignent la même pastille, et
        // l'en-tête du salon actif la repeint aussi ; une clé commune faisait
        // gagner le dernier peint et le harnais lisait une géométrie d'une
        // autre surface (18 px de la liste pendant le contrôle du rail).
        let probe = (self.preview_mode && probe).then(|| {
            self.record_bounds(&format!(
                "dm-tile-{}-{}",
                if compact { "rail" } else { "list" },
                room.id
            ))
        });
        let mut tile = div()
            .relative()
            .size(px(dimension))
            .flex_shrink_0()
            .overflow_hidden()
            .rounded_full()
            .text_color(gpui::white())
            .flex()
            .items_center()
            .justify_center()
            .text_size(px((dimension * 0.5).round()))
            .font_weight(FontWeight::BOLD);
        if let Some(url) = dm_avatar_url(room) {
            // Même cache que les autres avatars : aucune requête de profil au
            // rendu, l'image n'est demandée que si la tuile est visible.
            tile = tile.child(self.watch_image(url, 128));
            if let Some(image) = self.images.get(url) {
                return tile
                    .when_some(probe, |tile, probe| tile.child(probe))
                    .child(
                        img(image.clone())
                            .size_full()
                            .object_fit(ObjectFit::Cover)
                            .rounded_full(),
                    )
                    .into_any_element();
            }
        }
        tile.bg(teinte)
            .when_some(probe, |tile, probe| tile.child(probe))
            .child(room_initial(&room.name))
            .into_any_element()
    }
}

/// Avatar d'un MP : le logo explicite du salon d'abord, comme
/// `ChannelIcon.tsx`, puis l'avatar du correspondant résolu par le cœur.
pub(super) fn dm_avatar_url(room: &Salon) -> Option<&str> {
    room.icon.as_deref().or(room.dm_avatar_url.as_deref())
}

/// Clé de teinte d'un MP : la personne elle-même, pour qu'un même
/// correspondant garde sa couleur d'un salon à l'autre ; à défaut, le salon.
pub(super) fn dm_avatar_key(room: &Salon) -> &str {
    room.dm_user_id.as_deref().unwrap_or(&room.id)
}

/// Première lettre ou chiffre du nom (emoji et ponctuation ignorés), en
/// majuscule ; « # » si le nom n'en a pas.
pub(super) fn room_initial(name: &str) -> String {
    name.chars()
        .find(|c| c.is_alphanumeric())
        .map(|c| c.to_uppercase().collect())
        .unwrap_or_else(|| "#".into())
}

/// Couleur stable par salon : FNV-1a de l'identifiant vers une teinte
/// d'une palette de huit, assez sombre pour une initiale blanche.
pub(super) fn initial_color(id: &str) -> Hsla {
    const HUES: [f32; 8] = [0.0, 0.08, 0.15, 0.33, 0.47, 0.58, 0.72, 0.85];
    let hash = id.bytes().fold(0x811c_9dc5u32, |h, b| {
        (h ^ b as u32).wrapping_mul(0x0100_0193)
    });
    gpui::hsla(HUES[(hash % 8) as usize], 0.55, 0.42, 1.)
}

#[cfg(test)]
mod initial_tests {
    use super::{dm_avatar_key, dm_avatar_url, initial_color, room_initial};
    use sion_matrix::Salon;

    #[test]
    fn initial_skips_emoji_and_punctuation() {
        assert_eq!(room_initial("test"), "T");
        assert_eq!(room_initial("🎮 jeux"), "J");
        assert_eq!(room_initial("--"), "#");
    }

    #[test]
    fn color_is_stable_per_room_and_varies_between_rooms() {
        assert_eq!(initial_color("!a:hs"), initial_color("!a:hs"));
        let distinct: std::collections::HashSet<String> =
            ["!a:hs", "!b:hs", "!c:hs", "!d:hs", "!e:hs"]
                .iter()
                .map(|id| format!("{:?}", initial_color(id)))
                .collect();
        assert!(distinct.len() > 1);
    }

    fn mp(
        id: &str,
        nom: &str,
        user: Option<&str>,
        logo: Option<&str>,
        avatar: Option<&str>,
    ) -> Salon {
        Salon {
            id: id.into(),
            name: nom.into(),
            topic: None,
            icon: logo.map(str::to_owned),
            has_voice: false,
            voice_users: vec![],
            created_at: 0,
            last_activity: 0,
            is_dm: true,
            dm_user_id: user.map(str::to_owned),
            dm_avatar_url: avatar.map(str::to_owned),
            is_soundboard: false,
            is_space: false,
            space_children: vec![],
            common_room_ids: vec![],
            membership: "join".into(),
            board_room_id: None,
            is_transcript: false,
            transcript_parent: None,
            knock_requests: 0,
            invited_by: None,
        }
    }

    /// Comme `ChannelIcon.tsx` : le logo explicite du salon prime, puis
    /// l'avatar du correspondant résolu par le cœur, sinon l'initiale.
    #[test]
    fn mp_logo_explicite_puis_avatar_puis_initiale() {
        let mut room = mp("!mp:hs", "Alice", Some("@alice:hs"), Some("mxc://logo"), Some("mxc://alice"));
        assert_eq!(dm_avatar_url(&room), Some("mxc://logo"));
        room.icon = None;
        assert_eq!(dm_avatar_url(&room), Some("mxc://alice"));
        room.dm_avatar_url = None;
        assert_eq!(dm_avatar_url(&room), None, "sans logo ni profil : initiale");
    }

    /// La teinte suit la personne : le même correspondant garde sa couleur
    /// d'un MP à l'autre ; un MP sans correspondant connu retombe sur le salon.
    #[test]
    fn mp_couleur_stable_par_personne_entre_salons() {
        let a = mp("!a:hs", "Alice", Some("@alice:hs"), None, None);
        let b = mp("!b:hs", "Alice (autre salon)", Some("@alice:hs"), None, None);
        assert_eq!(dm_avatar_key(&a), "@alice:hs");
        assert_eq!(dm_avatar_key(&a), dm_avatar_key(&b));
        assert_eq!(
            format!("{:?}", initial_color(dm_avatar_key(&a))),
            format!("{:?}", initial_color(dm_avatar_key(&b)))
        );
        let orphelin = mp("!c:hs", "...", None, None, None);
        assert_eq!(dm_avatar_key(&orphelin), "!c:hs");
    }

    #[test]
    fn mp_sans_avatar_quatre_personnes_ont_des_teintes_distinctes() {
        let teintes: std::collections::HashSet<String> =
            ["@alice:hs", "@bruno:hs", "@chloe:hs", "@david:hs"]
                .iter()
                .map(|user| format!("{:?}", initial_color(user)))
                .collect();
        assert!(teintes.len() >= 2, "quatre MP doivent au moins se distinguer");
    }
}

impl SionApp {
    /// Handle de défilement d'une surface, créé une fois puis réutilisé : un
    /// handle neuf à chaque rendu perdrait l'offset et ferait sauter le pouce.
    pub(super) fn scroll_handle(&self, key: &str) -> ScrollHandle {
        let mut scrolls = self.scrolls.borrow_mut();
        scrolls.entry(key.to_owned()).or_default().clone()
    }

    /// Pose la barre sur une zone déjà défilante. Le pouce est un overlay
    /// absolu : il ne réserve aucune largeur, s'efface deux secondes après le
    /// dernier défilement et revient au survol de la zone.
    ///
    /// Le pouce vit dans une boîte de taille nulle ancrée sur l'offset
    /// courant. GPUI mesure la zone défilable sur les bornes de mise en page
    /// des enfants *directs* (`vendor/gpui/src/elements/div.rs`, `content_size`
    /// puis `scroll_max`) : une barre posée directement à `top(-offset)`
    /// ajoutait au contenu tout ce qui avait déjà été défilé, donc le maximum
    /// de défilement suivait l'offset — la molette descendait sans fin et la
    /// barre apparaissait sur du contenu qui tenait. La boîte nulle ne compte
    /// pas ; la barre qu'elle contient déborde sans rallonger le contenu.
    pub(super) fn with_scrollbar(
        &self,
        key: &str,
        axis: ScrollbarAxis,
        mut area: Stateful<Div>,
    ) -> Stateful<Div> {
        let handle = self.scroll_handle(key);
        // GPUI mesure la zone défilable depuis l'enfant direct le plus haut,
        // puis y rajoute la marge intérieure : une boîte posée au bord de la
        // marge (`top_0`) la comptait deux fois et la zone défilait d'autant
        // (menu utilisateur : 4 px). La boîte nulle se pose donc au début du
        // contenu, et ses enfants remontent d'autant.
        let marge = |longueur: Option<DefiniteLength>| match longueur {
            Some(DefiniteLength::Absolute(AbsoluteLength::Pixels(valeur))) => valeur,
            // Rem par défaut de GPUI : l'application ne le change pas.
            Some(DefiniteLength::Absolute(AbsoluteLength::Rems(rems))) => px(rems.0 * 16.),
            _ => px(0.),
        };
        let padding = &area.style().padding;
        let ancre = if axis.is_vertical() {
            point(px(0.), marge(padding.top))
        } else {
            point(marge(padding.left), px(0.))
        };
        // Un enfant absolu d'une zone défilante est translaté avec le contenu :
        // on l'ancre d'avance sur l'offset courant pour qu'il reste collé au
        // bord de la fenêtre de défilement au lieu de partir avec le texte.
        let bounds = handle.bounds();
        let vertical = axis.is_vertical();
        let offset = handle.offset();
        let course = if vertical {
            f32::from(handle.max_offset().y)
        } else {
            f32::from(handle.max_offset().x)
        };
        // L'offset est ramené à la course connue : au-delà, le prepaint le
        // borne sans redessiner, et la barre resterait décalée d'un cran.
        let avance = (if vertical {
            f32::from(offset.y)
        } else {
            f32::from(offset.x)
        })
        .min(0.)
        .abs()
        .min(course.max(0.));
        let decalage = if vertical {
            point(px(0.), px(avance))
        } else {
            point(px(avance), px(0.))
        };
        let fenetre = if vertical {
            px(f32::from(bounds.size.height).max(1.))
        } else {
            px(f32::from(bounds.size.width).max(1.))
        };
        let probe = self
            .preview_mode
            .then(|| self.scroll_probe(key, axis, &handle, decalage - ancre));
        let live = self.preview_mode.then(|| {
            let handle = handle.clone();
            let directory = self.backend.directory.clone();
            let key = key.to_owned();
            div()
                .absolute()
                .top_0()
                .left_0()
                .w(px(1.))
                .h(px(1.))
                .child(
                    canvas(
                        move |_, _, _| {
                            if key != "message-preview-content" {
                                return;
                            }
                            let bounds = handle.bounds();
                            let maximum = handle.max_offset();
                            let offset = handle.offset();
                            let value = json!({
                                "key": key,
                                "view": [f32::from(bounds.size.width), f32::from(bounds.size.height)],
                                "max": [f32::from(maximum.x), f32::from(maximum.y)],
                                "offset": [f32::from(offset.x), f32::from(offset.y)],
                            });
                            let _ = crate::config::private_write(
                                &directory.join("preview-scroll.json"),
                                value.to_string().as_bytes(),
                            );
                        },
                        |_, _, _, _| {},
                    )
                    .size_full(),
                )
        });
        // La barre garde la taille de la fenêtre de défilement ; elle est
        // seulement décalée pour compenser la translation du contenu.
        let barre = div()
            .absolute()
            .top(decalage.y - ancre.y)
            .left(decalage.x - ancre.x)
            .when(vertical, |d| d.left_0().right_0().h(fenetre))
            .when(!vertical, |d| d.top_0().bottom_0().w(fenetre))
            .child(
                Scrollbar::new(&handle)
                    .id(ElementId::Name(format!("scrollbar-{key}").into()))
                    .axis(axis)
                    .mode(ScrollbarMode::Hover),
            );
        area.track_scroll(&handle).child(
            // Boîte nulle : elle ne rallonge pas le contenu (voir ci-dessus),
            // ses enfants absolus débordent librement vers le bas.
            div()
                .absolute()
                .top(ancre.y)
                .left(ancre.x)
                .when(vertical, |d| d.w_full().h(px(0.)))
                .when(!vertical, |d| d.h_full().w(px(0.)))
                .children(probe)
                .children(live)
                .child(barre),
        )
    }

    /// Même barre, pour les zones qui défilent par une liste virtualisée
    /// (`ListState`, `UniformListScrollHandle`) au lieu d'un `ScrollHandle`.
    pub(super) fn scrollbar_over<H>(&self, key: &str, axis: ScrollbarAxis, handle: &H) -> AnyElement
    where
        H: gpui_component::scroll::ScrollbarHandle + Clone + 'static,
    {
        Scrollbar::new(handle)
            .id(ElementId::Name(format!("scrollbar-{key}").into()))
            .axis(axis)
            .mode(ScrollbarMode::Hover)
            .into_any_element()
    }

    /// Sonde de vérification : rectangle du pouce tel qu'il est peint, plus la
    /// hauteur de la fenêtre et celle du contenu, pour que les captures
    /// mesurent une barre et la borne de défilement au lieu de les deviner.
    /// Le pouce est absent quand le contenu tient dans la zone, ce qui est
    /// aussi une assertion : `scroll-total-{key}` vaut alors la fenêtre.
    fn scroll_probe(
        &self,
        key: &str,
        axis: ScrollbarAxis,
        handle: &ScrollHandle,
        decalage: Point<Pixels>,
    ) -> AnyElement {
        let bounds = handle.bounds();
        let vertical = axis.is_vertical();
        let visible = f32::from(if vertical {
            bounds.size.height
        } else {
            bounds.size.width
        });
        let total = visible
            + f32::from(if vertical {
                handle.max_offset().y
            } else {
                handle.max_offset().x
            });
        // `offset` est négatif quand on descend : la course du pouce, elle,
        // se compte en positif depuis le haut.
        let offset = -f32::from(if vertical {
            handle.offset().y
        } else {
            handle.offset().x
        });
        let mut probe = div()
            .absolute()
            .top(decalage.y)
            .left(decalage.x)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w(px(1.))
                    .h(px(visible))
                    .child(self.record_bounds(&format!("scroll-view-{key}"))),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w(px(1.))
                    .h(px(total))
                    .child(self.record_bounds(&format!("scroll-total-{key}"))),
            )
            // Hauteurs pures, insensibles à la translation du contenu : la
            // course disponible et l'offset courant, pour que le harnais
            // vérifie la borne (offset maximal = contenu − fenêtre).
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w(px(1.))
                    .h(px((total - visible).max(0.)))
                    .child(self.record_bounds(&format!("scroll-max-{key}"))),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w(px(1.))
                    .h(px(offset.clamp(0., (total - visible).max(0.))))
                    .child(self.record_bounds(&format!("scroll-offset-{key}"))),
            );
        if let Some(rect) = scroll::pouce(total, visible, offset) {
            probe = probe.child(
                div()
                    .absolute()
                    .when(vertical, |d| {
                        d.top(px(rect.top))
                            .right(px(2.))
                            .w(px(6.))
                            .h(px(rect.height))
                    })
                    .when(!vertical, |d| {
                        d.left(px(rect.top))
                            .bottom(px(2.))
                            .w(px(rect.height))
                            .h(px(6.))
                    })
                    .child(self.record_bounds(&format!("scroll-thumb-{key}"))),
            );
        }
        probe.into_any_element()
    }
}

#[cfg(test)]
mod image_request_tests {
    use super::SionApp;

    #[test]
    fn une_image_chargee_ou_en_vol_n_est_jamais_redemandee() {
        assert!(!SionApp::should_request_image(true, false, true));
        assert!(!SionApp::should_request_image(false, true, true));
    }

    #[test]
    fn un_echec_recent_bloque_la_requete_jusqu_au_cooldown() {
        // `failure_ready` vient de `Failures::ready` : faux pendant tout le
        // cooldown, donc au plus une requête par fenêtre et jamais par frame.
        assert!(!SionApp::should_request_image(false, false, false));
        assert!(SionApp::should_request_image(false, false, true));
    }
}

/// Rôle d'un bouton de pied de dialogue (`SionApp::dialog_button`).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum DialogButton {
    Secondary,
    Primary,
    Danger,
}

/// Champ de saisie d'une ligne ou multiligne : GPUI Kit les sépare en deux
/// types, nos formulaires les présentent de la même façon.
pub(super) enum TextEntry<'a> {
    Line(&'a Entity<InputState>),
    Area(&'a Entity<TextareaState>),
}

impl<'a> From<&'a Entity<InputState>> for TextEntry<'a> {
    fn from(state: &'a Entity<InputState>) -> Self {
        Self::Line(state)
    }
}

impl<'a> From<&'a Entity<TextareaState>> for TextEntry<'a> {
    fn from(state: &'a Entity<TextareaState>) -> Self {
        Self::Area(state)
    }
}

impl TextEntry<'_> {
    /// Style commun des champs de formulaire : pleine largeur, coins de
    /// 10 px, fond donné.
    pub(super) fn field(self, background: Hsla, disabled: bool) -> AnyElement {
        match self {
            Self::Line(state) => Input::new(state)
                .w_full()
                .rounded(px(10.))
                .bg(background)
                .py(px(5.))
                .disabled(disabled)
                .into_any_element(),
            // Marges internes `xsmall` (4 px, 0) + 8 px ici : les 12 / 5 px
            // d'avant GPUI Kit 0.12, qui n'additionnait pas les deux.
            Self::Area(state) => Textarea::new(state)
                .xsmall()
                .w_full()
                .rounded(px(10.))
                .bg(background)
                .px(px(8.))
                .py(px(5.))
                .disabled(disabled)
                .into_any_element(),
        }
    }
}

/// Saisie d'un champ de formulaire générique : une ligne, ou plusieurs
/// (sujet d'un salon, texte et référence d'une voix générée).
#[derive(Clone)]
pub(super) enum FieldInput {
    Line(Entity<InputState>),
    Area(Entity<TextareaState>),
}

impl FieldInput {
    pub(super) fn value(&self, cx: &App) -> SharedString {
        match self {
            Self::Line(state) => state.read(cx).value(),
            Self::Area(state) => state.read(cx).value(),
        }
    }

    pub(super) fn set_value(
        &self,
        value: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let value = value.into();
        match self {
            Self::Line(state) => state.update(cx, |state, cx| state.set_value(value, window, cx)),
            Self::Area(state) => state.update(cx, |state, cx| state.set_value(value, window, cx)),
        }
    }

    pub(super) fn focus(&self, window: &mut Window, cx: &mut App) {
        match self {
            Self::Line(state) => state.update(cx, |state, cx| state.focus(window, cx)),
            Self::Area(state) => state.update(cx, |state, cx| state.focus(window, cx)),
        }
    }

    /// Champ d'une ligne : les formulaires d'import n'ont que celui-là.
    pub(super) fn line(&self) -> Option<&Entity<InputState>> {
        match self {
            Self::Line(state) => Some(state),
            Self::Area(_) => None,
        }
    }

    /// Champ d'une ligne attendu (imports, compte, administration…) : un
    /// champ multiligne ici serait une erreur de construction du formulaire.
    pub(super) fn line_state(&self) -> &Entity<InputState> {
        self.line()
            .expect("champ multiligne utilisé là où une seule ligne est prévue")
    }

    pub(super) fn insert(&self, text: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
        let text = text.into();
        match self {
            Self::Line(state) => state.update(cx, |state, cx| state.insert(text, window, cx)),
            Self::Area(state) => state.update(cx, |state, cx| state.insert(text, window, cx)),
        }
    }

    pub(super) fn set_placeholder(
        &self,
        text: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let text = text.into();
        match self {
            Self::Line(state) => {
                state.update(cx, |state, cx| state.set_placeholder(text, window, cx))
            }
            Self::Area(state) => {
                state.update(cx, |state, cx| state.set_placeholder(text, window, cx))
            }
        }
    }

    #[cfg(debug_assertions)]
    pub(super) fn focus_handle(&self, cx: &App) -> FocusHandle {
        match self {
            Self::Line(state) => state.read(cx).focus_handle(cx),
            Self::Area(state) => state.read(cx).focus_handle(cx),
        }
    }

    pub(super) fn subscribe<T: 'static>(
        &self,
        cx: &mut Context<T>,
        mut on_event: impl FnMut(&mut T, &InputEvent, &mut Context<T>) + 'static,
    ) -> Subscription {
        match self {
            Self::Line(state) => {
                cx.subscribe(state, move |this, _, event: &InputEvent, cx| on_event(this, event, cx))
            }
            Self::Area(state) => {
                cx.subscribe(state, move |this, _, event: &InputEvent, cx| on_event(this, event, cx))
            }
        }
    }

    pub(super) fn subscribe_in<T: 'static>(
        &self,
        window: &Window,
        cx: &mut Context<T>,
        mut on_event: impl FnMut(&mut T, &InputEvent, &mut Window, &mut Context<T>) + 'static,
    ) -> Subscription {
        match self {
            Self::Line(state) => cx.subscribe_in(state, window, move |this, _, event, window, cx| {
                on_event(this, event, window, cx)
            }),
            Self::Area(state) => cx.subscribe_in(state, window, move |this, _, event, window, cx| {
                on_event(this, event, window, cx)
            }),
        }
    }
}
