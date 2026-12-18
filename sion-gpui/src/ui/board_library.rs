//! La bibliothèque occupe le seul rectangle du chat. La bande du haut garde
//! ses outils : une seule recherche, une seule catégorie et un seul TOP.
use super::*;

const OPEN: Duration = Duration::from_millis(900);
const CLOSE: Duration = Duration::from_millis(555);

pub(super) struct Library {
    meme: bool,
    room: Option<String>,
    space: Option<String>,
    start: Instant,
    from: f32,
    opening: bool,
}

fn panel(meme: bool) -> &'static str {
    if meme { "memeboard" } else { "soundboard" }
}

// Courbes de la maquette : le temps est l'abscisse de la Bézier, pas son paramètre.
fn ease(time: f32, opening: bool) -> f32 {
    if time <= 0. || time >= 1. {
        return time.clamp(0., 1.);
    }
    let (x1, y1, x2, y2) = if opening {
        (0.22, 0.75, 0.22, 1.)
    } else {
        (0.4, 0., 0.7, 0.5)
    };
    let cubic = |t: f32, a: f32, b: f32| {
        let u = 1. - t;
        3. * u * t * (u * a + t * b) + t * t * t
    };
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..14 {
        let mid = (lo + hi) / 2.;
        if cubic(mid, x1, x2) < time {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    cubic((lo + hi) / 2., y1, y2)
}

impl Library {
    pub(super) fn search_index(&self) -> usize {
        usize::from(self.meme)
    }

    pub(super) fn is_open(&self, meme: bool) -> bool {
        self.opening && self.meme == meme
    }

    fn progress(&self, now: Instant, reduced: bool) -> f32 {
        let (target, duration) = if self.opening {
            (1., OPEN)
        } else {
            (0., CLOSE)
        };
        let distance = target - self.from;
        if reduced || distance == 0. {
            return target;
        }
        let time = now.saturating_duration_since(self.start).as_secs_f32()
            / (duration.as_secs_f32() * distance.abs());
        self.from + distance * ease(time, self.opening)
    }
}

/// Intervalle visible dans les coordonnées locales du chat. Les colonnes
/// latérales peuvent placer le centre de la board hors de ce rectangle.
fn aperture(width: f32, center: f32, source_width: f32, progress: f32) -> (f32, f32) {
    let half = (source_width * 0.32).min(62.).min(width / 2.);
    let center = center.clamp(half, width - half);
    let left = (center - half) * (1. - progress);
    let right = (width - center - half) * (1. - progress);
    (left, width - left - right)
}

impl SionApp {
    pub(super) fn toggle_board_library(
        &mut self,
        meme: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .board_library
            .as_ref()
            .is_some_and(|lib| lib.is_open(meme))
        {
            self.close_board_library(window, cx);
            return;
        }
        let start = Instant::now();
        let from = self
            .board_library
            .as_ref()
            .filter(|lib| lib.meme == meme)
            .map_or(0., |lib| lib.progress(start, cx.reduce_motion()));
        self.forget_preview_bounds("library-open-");
        self.board_library = Some(Library {
            meme,
            room: self.preferences.active_room.clone(),
            space: self.preferences.active_space.clone(),
            start,
            from,
            opening: true,
        });
        self.board_search[usize::from(meme)].update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    pub(super) fn close_board_library(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = &mut self.board_library else {
            return;
        };
        if !lib.opening {
            return;
        }
        let now = Instant::now();
        lib.from = lib.progress(now, cx.reduce_motion());
        lib.start = now;
        lib.opening = false;
        let key = format!("browse-{}", panel(lib.meme));
        self.disposition_focus(&key, cx).focus(window, cx);
        self.forget_preview_bounds("library-open-");
        cx.notify();
    }

    pub(super) fn render_chat_or_library(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(lib) = &self.board_library else {
            return self.render_chat(window, cx);
        };
        let meme = lib.meme;
        let key = panel(meme);
        let progress = lib.progress(Instant::now(), cx.reduce_motion());
        if (!lib.opening && progress <= 0.)
            || lib.room != self.preferences.active_room
            || lib.space != self.preferences.active_space
            || !self.panel_visible(key)
            || !self.preferences.panels.iter().any(|name| name == key)
            || !self
                .preferences
                .panel_positions
                .get(key)
                .is_some_and(|zone| zone == "top")
            || (!meme && self.board_can_upload && self.board_voice_tab)
        {
            self.board_library = None;
            self.forget_preview_bounds("library-");
            self.module_bounds.borrow_mut().remove("library-stage");
            return self.render_chat(window, cx);
        }
        let (target, source) = {
            let bounds = self.module_bounds.borrow();
            // La sonde du chat est à l'intérieur de sa bordure d'un pixel.
            // Corriger cet écart dès la première frame évite de réinitialiser
            // la liste (et sa position) à chaque réouverture.
            let target = bounds.get("library-stage").copied().or_else(|| {
                bounds.get("chat").map(|b| Bounds {
                    origin: point(b.origin.x - px(1.), b.origin.y - px(1.)),
                    size: size(b.size.width + px(2.), b.size.height + px(2.)),
                })
            });
            (target, bounds.get(key).copied())
        };
        let mut stage = div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .overflow_hidden()
            .child(self.record_bounds("library-stage"));
        let Some(target) = target else {
            window.request_animation_frame();
            return stage.child(self.render_chat(window, cx)).into_any_element();
        };
        let width = f32::from(target.size.width);
        let (center, span) = source.map_or((width / 2., width), |b| {
            (
                f32::from(b.origin.x - target.origin.x + b.size.width / 2.),
                f32::from(b.size.width),
            )
        });
        let (left, visible) = aperture(width, center, span, progress);
        let moving = progress < 1. || !lib.opening;
        if moving {
            window.request_animation_frame();
            stage = stage
                .child(self.render_chat(window, cx))
                .child(div().absolute().inset_0().occlude());
        }
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .flex_shrink_0()
            .px(px(16.))
            .py(px(10.))
            .border_b_1()
            .border_color(self.palette.border)
            .child(self.heading(panels::panel_title(key)))
            .child(
                self.control("library-return", UiAction::BrowseBoard(meme), cx)
                    .relative()
                    .px(px(10.))
                    .py(px(4.))
                    .text_size(px(12.))
                    .text_color(self.palette.accent)
                    .child(t("gpui.boardLibrary.back"))
                    .child(self.record_bounds("library-return")),
            );
        // Largeur interne fixe pendant l'animation : le masque seul bouge.
        // Sinon ListState changerait de nombre de colonnes à chaque frame.
        let content = div()
            .id("board-library")
            .absolute()
            .top_0()
            .left(px(-left))
            .w(target.size.width)
            .h(target.size.height)
            .rounded(px(20.))
            .overflow_hidden()
            .occlude()
            .bg(self.palette.surface)
            .flex()
            .flex_col()
            .child(header)
            .when(!moving && self.preview_mode, |d| {
                d.child(self.record_bounds(&format!("library-open-{key}")))
            })
            .child(self.render_library_grid(meme, width, cx));
        stage
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left(px(left))
                    .w(px(visible))
                    .h(target.size.height * progress)
                    .overflow_hidden()
                    .opacity(0.6 + 0.4 * progress)
                    .child(content),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{CLOSE, Library, OPEN, aperture};
    use std::time::{Duration, Instant};

    #[test]
    fn mask_tracks_actual_source_and_converges_on_the_same_chat() {
        assert_eq!(aperture(800., 200., 400., 0.), (138., 124.));
        assert_eq!(aperture(800., 600., 400., 0.), (538., 124.));
        assert_eq!(aperture(800., 600., 400., 0.5), (269., 462.));
        assert_eq!(aperture(800., -40., 400., 1.), (0., 800.));
        assert_eq!(aperture(60., 250., 400., 0.), (0., 60.));
    }

    #[test]
    fn interrupted_anchor_resumes_without_jump_and_reduced_motion_skips_it() {
        let start = Instant::now();
        let mut lib = Library {
            meme: true,
            room: None,
            space: None,
            start,
            from: 0.,
            opening: true,
        };
        assert_eq!(OPEN, Duration::from_millis(900));
        assert_eq!(CLOSE, Duration::from_millis(555));
        assert_eq!(lib.progress(start, true), 1.);
        let now = start + Duration::from_millis(210);
        let p = lib.progress(now, false);
        assert!((0.69..0.71).contains(&p));
        lib.start = now;
        lib.from = p;
        lib.opening = false;
        assert_eq!(lib.progress(now, false), p);
        assert_eq!(lib.progress(now, true), 0.);
        assert_eq!(lib.progress(now + CLOSE, false), 0.);
    }
}
