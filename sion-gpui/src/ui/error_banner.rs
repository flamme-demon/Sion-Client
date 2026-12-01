use super::*;

impl SionApp {
    /// Géométrie commune à la carte et à son témoin de clic (aperçu) : centre
    /// de la zone de contenu, sous l'en-tête du salon, largeur bornée.
    pub(super) fn error_banner_geometry(&self, window: &Window) -> (f32, f32, f32) {
        let viewport = window.viewport_size();
        let viewport_width = f32::from(viewport.width);
        let viewport_height = f32::from(viewport.height);
        let (main, header) = {
            let bounds = self.module_bounds.borrow();
            (bounds.get("main").copied(), bounds.get("header").copied())
        };
        let (content_left, content_width, content_top) = main
            .map(|area| {
                (
                    f32::from(area.left()),
                    f32::from(area.size.width),
                    f32::from(area.top()),
                )
            })
            .unwrap_or((0., viewport_width, 0.));
        // Carte au centre de la zone de contenu, jamais une bande pleine
        // largeur : 78 % au plus, 520 px au plus, avec 12 px de marge de
        // chaque côté même dans une fenêtre étroite.
        let width = (content_width * 0.78)
            .clamp(240., 520.)
            .min((content_width - 24.).max(180.));
        let left = (content_left + (content_width - width) / 2.)
            .clamp(8., (viewport_width - width - 8.).max(8.));
        // Sous l'en-tête du salon (donc sous la barre de titre de la fenêtre),
        // pour ne pas recouvrir ses commandes ; repli sur le haut de la zone
        // de contenu quand aucun en-tête n'est peint (connexion).
        let top = header
            .map(|area| f32::from(area.bottom()) + 8.)
            .unwrap_or(content_top + 8.)
            .max(8.)
            .min((viewport_height - 96.).max(8.));
        (left, top, width)
    }

    /// Bandeau d'erreur global : une carte compacte, opaque et non modale,
    /// posée en haut de la zone de contenu sous l'en-tête du salon.
    ///
    /// Pose le message du bandeau. Chaque appel ouvre une génération : un
    /// même message reposé (deuxième clic trop tôt) repart pour un délai
    /// complet au lieu d'hériter du reste de l'ancien.
    pub(super) fn set_error(&mut self, message: String) {
        self.error = Some(message);
        self.error_generation += 1;
    }

    /// Retire le bandeau (Fermer ou fin du délai) et ses sondes d'aperçu.
    pub(super) fn dismiss_error(&mut self) {
        self.error = None;
        self.error_hovered = false;
        self.forget_preview_bounds("global-error");
        self.forget_preview_bounds("error-message");
        self.forget_preview_bounds("dismiss-error");
        self.forget_preview_bounds("error-banner-witness");
    }

    /// Minuteur de disparition, armé une fois par message affiché. Il
    /// décompte par pas de 100 ms hors survol et s'arrête de lui-même si le
    /// message change ou est fermé entre-temps.
    fn schedule_error_dismissal(&mut self, error: &str, window: &mut Window, cx: &mut Context<Self>) {
        let key = (self.error_generation, error.to_owned());
        if self.error_timer.as_ref() == Some(&key) {
            return;
        }
        self.error_timer = Some(key);
        let delay = error_display_time(error);
        #[cfg(debug_assertions)]
        let delay = match (self.preview_mode, self.error_dismiss_ms) {
            (false, _) => delay,
            (true, Some(ms)) => Duration::from_millis(ms),
            (true, None) => return,
        };
        let generation = self.error_generation;
        let message = error.to_owned();
        cx.spawn_in(window, async move |view, cx| {
            let step = Duration::from_millis(100);
            let mut remaining = delay;
            loop {
                cx.background_executor().timer(step).await;
                let alive = view.update(cx, |this, cx| {
                    if this.error_generation != generation
                        || this.error.as_deref() != Some(message.as_str())
                    {
                        return false;
                    }
                    if this.error_hovered {
                        return true;
                    }
                    remaining = remaining.saturating_sub(step);
                    if !remaining.is_zero() {
                        return true;
                    }
                    this.dismiss_error();
                    cx.notify();
                    false
                });
                if !matches!(alive, Ok(true)) {
                    return;
                }
            }
        })
        .detach();
    }

    /// Le clic dans la carte est intercepté au `mouse_down` avant le
    /// gestionnaire racine qui referme l'administration hors de son panneau :
    /// fermer l'erreur ne doit ni fermer une surface ouverte ni annuler une
    /// requête. `DismissError` n'efface que `self.error`.
    pub(super) fn render_error_banner(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(error) = self.error.clone() else {
            return div().into_any_element();
        };
        self.schedule_error_dismissal(&error, window, cx);
        let p = self.palette;
        let (left, top, width) = self.error_banner_geometry(window);
        div()
            .id("global-error-card")
            .absolute()
            .top(px(top))
            .left(px(left))
            .w(px(width))
            .p(px(12.))
            .rounded(px(14.))
            .border_1()
            .border_color(p.on_error.opacity(0.22))
            .bg(p.error)
            .text_color(p.on_error)
            .shadow_lg()
            .occlude()
            // Le gestionnaire racine ferme l'administration sur le
            // `mouse_down` en phase bubble : l'arrêter ici empêche le clic
            // dans la carte d'atteindre ce listener ou un ancêtre équivalent.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
            .on_hover(cx.listener(|this, hovered: &bool, _, _| this.error_hovered = *hovered))
            .flex()
            .items_start()
            .gap_3()
            .child(
                div()
                    .id("global-error-message")
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .max_h(px(132.))
                    .overflow_y_scroll()
                    .text_size(px(13.))
                    .line_height(relative(1.35))
                    .child(error)
                    .child(self.record_bounds("error-message")),
            )
            .child(
                self.bare_control("dismiss-error", UiAction::DismissError, cx)
                    .relative()
                    .flex_shrink_0()
                    .px(px(12.))
                    .py(px(6.))
                    .min_h(px(32.))
                    .rounded(px(10.))
                    .bg(p.on_error)
                    .text_color(p.error)
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .hover(move |style| style.bg(p.on_error.opacity(0.88)))
                    .child(t("update.close"))
                    .child(self.record_bounds("dismiss-error")),
            )
            .child(self.record_bounds("global-error"))
            .into_any_element()
    }

    /// Témoin d'aperçu : bouton normal au même z, peint sous la carte. Le
    /// harnais vérifie qu'aucun clic dans la carte ne l'atteint, donc qu'un
    /// contrôle interactif placé dessous reste intact.
    #[cfg(debug_assertions)]
    pub(super) fn render_error_witness(&mut self, window: &mut Window) -> AnyElement {
        if !self.preview_mode || self.error.is_none() {
            return div().into_any_element();
        }
        let (left, top, width) = self.error_banner_geometry(window);
        let path = self.backend.directory.join("preview-error-witness.json");
        div()
            .id("error-banner-witness")
            .absolute()
            .top(px(top))
            .left(px(left))
            .w(px(width))
            .h(px(48.))
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |_, _, _| {
                let _ = std::fs::write(&path, "clicked");
            })
            .child(self.record_bounds("error-banner-witness"))
            .into_any_element()
    }
}

/// Temps de lecture du bandeau : 6 s pour un message court, 60 ms par
/// caractère au-delà, 15 s au plus. Le survol suspend le décompte.
pub(super) fn error_display_time(message: &str) -> Duration {
    let chars = message.chars().count() as u64;
    Duration::from_millis((4_000 + chars * 60).clamp(6_000, 15_000))
}

#[cfg(test)]
mod tests {
    use super::error_display_time;
    use std::time::Duration;

    #[test]
    fn short_messages_stay_six_seconds_and_long_ones_at_most_fifteen() {
        assert_eq!(error_display_time("Erreur."), Duration::from_secs(6));
        let cooldown = "Attends quelques secondes avant de relancer un mème.";
        let time = error_display_time(cooldown);
        assert!(time > Duration::from_secs(6) && time < Duration::from_secs(8), "{time:?}");
        assert_eq!(error_display_time(&"x".repeat(2_000)), Duration::from_secs(15));
    }
}
