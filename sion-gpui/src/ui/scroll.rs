//! Scrollbars: geometry of the thumb and check probe.
//!
//! The render comes from `gpui_component::scroll::Scrollbar` (already a
//! dependency): rounded thumb, fading after two seconds, drag to scroll. This
//! module only computes what the capture must be able to measure.

/// Rectangle of the thumb, along the scrolled axis: position from the top of
/// the visible area and height of the thumb.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Pouce {
    pub top: f32,
    pub height: f32,
}

/// Minimum height of the thumb: below it, it becomes impossible to grab in a
/// very long list.
const MIN: f32 = 28.;

/// Computes the thumb of an area that contains `total` pixels for `visible`
/// displayed ones, shifted by `offset`. Returns `None` when everything fits: an
/// area without a scroll must not show a bar.
pub(super) fn pouce(total: f32, visible: f32, offset: f32) -> Option<Pouce> {
    if visible <= 0. || total <= visible + 0.5 {
        return None;
    }
    let height = (visible * visible / total).clamp(MIN.min(visible), visible);
    let course = total - visible;
    let avance = (offset / course).clamp(0., 1.);
    Some(Pouce {
        top: (visible - height) * avance,
        height,
    })
}

#[cfg(test)]
mod tests {
    use super::{Pouce, pouce};

    #[test]
    fn nothing_when_the_content_fits() {
        assert_eq!(pouce(400., 400., 0.), None);
        assert_eq!(pouce(300., 400., 0.), None);
        assert_eq!(pouce(400., 0., 0.), None);
    }

    #[test]
    fn the_thumb_is_proportional_and_stays_on_screen() {
        // Content twice as high as the area: thumb of half of it.
        let haut = pouce(800., 400., 0.).unwrap();
        assert_eq!(
            haut,
            Pouce {
                top: 0.,
                height: 200.
            }
        );
        // At the end of its travel, the thumb touches the bottom of the area.
        let bas = pouce(800., 400., 400.).unwrap();
        assert_eq!(bas.height, 200.);
        assert_eq!(bas.top, 200.);
        // Halfway, it is in the middle.
        let milieu = pouce(800., 400., 200.).unwrap();
        assert_eq!(milieu.top, 100.);
    }

    #[test]
    fn a_huge_list_keeps_a_grabbable_thumb() {
        // 10,000 px of content: the proportion would give 16 px, 28 is kept.
        let petit = pouce(10_000., 400., 0.).unwrap();
        assert_eq!(petit.height, 28.);
        // The thumb stays in the area even at the end.
        let fin = pouce(10_000., 400., 9_600.).unwrap();
        assert_eq!(fin.top, 372.);
        assert_eq!(fin.top + fin.height, 400.);
    }

    #[test]
    fn offsets_outside_the_range_are_clamped() {
        let trop = pouce(800., 400., 5_000.).unwrap();
        assert_eq!(trop.top, 200.);
        let negatif = pouce(800., 400., -50.).unwrap();
        assert_eq!(negatif.top, 0.);
    }
}
