//! Patch `cosmic-text/0001` : un caractère absent des polices prévues.
//!
//! Sans le patch, cosmic-text essaie alors chaque police du système, puis les
//! garde toutes chargées : 245 polices et ~37 Mo (fichiers projetés et tables
//! de mise en forme) dans une session réelle, 930 fichiers projetés dans ce
//! test. Chaque nouvelle mise en page du caractère refait le balayage.
use cosmic_text::{Attrs, Buffer, FontSystem, Metrics, Shaping, Weight};

fn shape(fonts: &mut FontSystem, text: &str) {
    let mut buffer = Buffer::new(fonts, Metrics::new(14.0, 18.0));
    buffer.set_text(text, &Attrs::new().weight(Weight::BOLD), Shaping::Advanced, None);
    buffer.shape_until_scroll(fonts, false);
}

#[test]
fn a_rare_character_loads_the_system_fonts_once_and_keeps_only_useful_ones() {
    let mut fonts = FontSystem::new();
    let installed = fonts.db().len();
    if installed < 20 {
        eprintln!("seulement {installed} polices système : rien à balayer");
        return;
    }
    shape(&mut fonts, "Sion");
    let baseline = fonts.loaded_font_count();
    // U+0378 : jamais attribué, aucune police. U+1BC00 (duployé), U+E0A0 et
    // U+F09B (icônes Powerline et Nerd Font) : présents seulement dans des
    // polices que les replis prévus ne citent pas, quand elles sont installées.
    for (rank, rare) in ['\u{378}', '\u{1BC00}', '\u{E0A0}', '\u{F09B}'].into_iter().enumerate() {
        let before = fonts.font_load_count();
        shape(&mut fonts, &format!("Sion {rare}"));
        let scanned = fonts.font_load_count() - before;
        let kept = fonts.loaded_font_count();
        assert!(
            kept <= baseline + 8 + rank,
            "U+{:04X} : {kept} polices gardées ({baseline} avant, {scanned} essayées)",
            rare as u32
        );
        // Même caractère dans un autre texte : ni balayage ni rechargement.
        let loads = fonts.font_load_count();
        shape(&mut fonts, &format!("Encore {rare} ici"));
        assert_eq!(
            fonts.font_load_count(),
            loads,
            "U+{:04X} : polices rechargées à la mise en page suivante",
            rare as u32
        );
        eprintln!("U+{:04X} : {scanned} polices essayées, {kept} gardées", rare as u32);
    }
}
