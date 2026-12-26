//! Patch `cosmic-text/0001`: a character missing from the expected fonts.
//!
//! Without the patch, cosmic-text then tries every font of the system, and
//! keeps them all loaded: 245 fonts and ~37 MB (mapped files and shaping
//! tables) in a real session, 930 mapped files in this test. Each new layout of
//! the character scans them again.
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
    // U+0378: never assigned, no font. U+1BC00 (Duployan), U+E0A0 and U+F09B
    // (Powerline and Nerd Font icons): only present in fonts that the expected
    // fallbacks do not list, when they are installed.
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
        // Same character in another text: neither a scan nor a reload.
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
