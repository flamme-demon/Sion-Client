//! Barres de défilement : géométrie du pouce et sonde de vérification.
//!
//! Le rendu vient de `gpui_component::scroll::Scrollbar` (déjà en dépendance) :
//! pouce arrondi, effacement après deux secondes, glisser pour défiler. Ce
//! module ne calcule que ce que la capture doit pouvoir mesurer.

/// Rectangle du pouce, dans l'axe défilé : position depuis le haut de la zone
/// visible et hauteur du pouce.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Pouce {
    pub top: f32,
    pub height: f32,
}

/// Hauteur minimale du pouce : en dessous, il devient impossible à attraper
/// dans une très longue liste.
const MIN: f32 = 28.;

/// Calcule le pouce d'une zone qui contient `total` pixels pour `visible`
/// pixels affichés, décalée de `offset`. Renvoie `None` quand tout tient : une
/// zone sans défilement ne doit pas montrer de barre.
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
        // Contenu deux fois plus haut que la zone : pouce de la moitié.
        let haut = pouce(800., 400., 0.).unwrap();
        assert_eq!(
            haut,
            Pouce {
                top: 0.,
                height: 200.
            }
        );
        // En bas de course, le pouce touche le bas de la zone.
        let bas = pouce(800., 400., 400.).unwrap();
        assert_eq!(bas.height, 200.);
        assert_eq!(bas.top, 200.);
        // À mi-course, il est au milieu.
        let milieu = pouce(800., 400., 200.).unwrap();
        assert_eq!(milieu.top, 100.);
    }

    #[test]
    fn a_huge_list_keeps_a_grabbable_thumb() {
        // 10 000 px de contenu : proportionnel donnerait 16 px, on garde 28.
        let petit = pouce(10_000., 400., 0.).unwrap();
        assert_eq!(petit.height, 28.);
        // Le pouce reste dans la zone même à la fin.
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
