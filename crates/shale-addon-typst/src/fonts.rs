//! The fonts of a compile (ADR-0073, TYP-008): the files of `fonts/` in the input folder come first (the host puts the fonts the person
//! chose there), then the few fonts every compile has: Libertinus Serif, the face of Typst's own defaults, STIX Two Math and Hack. The 17
//! fonts of `typst-assets` (9.6 MB) are not embedded.
//!
//! The bundled files are the ones the core keeps in `assets/fonts/`: the crate embeds them from there (`include_bytes!`), it has no copy
//! of its own in the repository (ADR-0073, "Costs": the add-on's binary carries the bytes, nothing is stored twice in the tree).

use crate::folder::Folder;
use typst::foundations::Bytes;
use typst::text::Font;

/// The most font files of `fonts/` a compile loads.
pub const MAX_FONT_FILES: usize = 512;

/// The folder of the input folder that holds the chosen fonts (EXT-223).
pub const FONTS_DIR: &str = "fonts";

const LIBERTINUS: [&[u8]; 4] = [
    include_bytes!("../../../assets/fonts/LibertinusSerif-Regular.otf"),
    include_bytes!("../../../assets/fonts/LibertinusSerif-Bold.otf"),
    include_bytes!("../../../assets/fonts/LibertinusSerif-Italic.otf"),
    include_bytes!("../../../assets/fonts/LibertinusSerif-BoldItalic.otf"),
];
const MATH: &[u8] = include_bytes!("../../../assets/fonts/STIXTwoMath-Regular.otf");

/// The fonts every compile has: Libertinus Serif (four faces), STIX Two Math (the math font) and Hack for code.
pub fn bundled() -> Vec<Font> {
    let mut data: Vec<&'static [u8]> = LIBERTINUS.to_vec();
    data.push(MATH);
    data.push(epaint_default_fonts::HACK_REGULAR);
    data.into_iter().flat_map(|d| Font::iter(Bytes::new(d.to_vec()))).collect()
}

/// The fonts of a compile: those of `fonts/` in `folder` (at most [`MAX_FONT_FILES`] files; a file that is no font gives none) and then
/// the bundled ones. A face the person chose comes first, so Typst prefers it when two have the same family and style.
pub fn all(folder: &Folder) -> Vec<Font> {
    let chosen = folder.list(FONTS_DIR).into_iter().take(MAX_FONT_FILES).filter_map(|name| folder.read(&name).ok());
    chosen.flat_map(|data| Font::iter(Bytes::new(data)).collect::<Vec<_>>()).chain(bundled()).collect()
}

/// The families of the bundled fonts, sorted, each once: what `engine/check` lists (EXT-221).
pub fn bundled_families() -> Vec<String> {
    let mut families: Vec<String> = bundled().iter().map(|f| f.info().family.clone()).collect();
    families.sort();
    families.dedup();
    families
}
