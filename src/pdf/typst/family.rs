//! The family name of a font file as Typst matches it (TYP-008): the rules of a Typst export name the family in `#set text(font: …)`, and
//! Typst finds it by the name it makes of the font file itself. The compiler is in the add-on now (ADR-0073), so Shale makes that name too: the
//! name with the id 1 of the font's name table, with the words that only say the style (Light, Bold, Condensed…) cut off, as `typst-library`
//! does it (`FontInfo::from_ttf`, Apache-2.0 / MIT; the list of words is the same).

use skrifa::string::StringId;
use skrifa::MetadataProvider;

/// The family of face `index` of the font data, as Typst names it; none when the data is no font or has no name.
pub fn of(data: &[u8], index: u32) -> Option<String> {
    let font = skrifa::FontRef::from_index(data, index).ok()?;
    let name = font.localized_strings(StringId::FAMILY_NAME).english_or_first()?.to_string();
    Some(typographic(&name).to_string())
}

/// `family` without the words that only describe the style, and without spaces and leading dots (Apple's fonts have them).
fn typographic(family: &str) -> &str {
    // Separators between names, modifiers and styles.
    const SEPARATORS: [char; 3] = [' ', '-', '_'];
    // Modifiers that can appear in combination with suffixes.
    const MODIFIERS: &[&str] = &["extra", "ext", "ex", "x", "semi", "sem", "sm", "demi", "dem", "ultra"];
    // Style suffixes.
    const SUFFIXES: &[&str] = &[
        "normal",
        "italic",
        "oblique",
        "slanted",
        "thin",
        "th",
        "hairline",
        "light",
        "lt",
        "regular",
        "medium",
        "med",
        "md",
        "bold",
        "bd",
        "demi",
        "extb",
        "black",
        "blk",
        "bk",
        "heavy",
        "narrow",
        "condensed",
        "cond",
        "cn",
        "cd",
        "compressed",
        "expanded",
        "exp",
        "vf",
        "var",
        "variable",
    ];
    let family = family.trim().trim_start_matches('.');
    // lower case, so that the suffixes match whatever the case; the lengths are those of the original (ASCII lower case keeps them)
    let lower = family.to_ascii_lowercase();
    let mut len = usize::MAX;
    let mut trimmed = lower.as_str();
    // trim the style suffixes again and again
    while trimmed.len() < len {
        len = trimmed.len();
        let mut t = trimmed;
        let mut shortened = false;
        while let Some(s) = SUFFIXES.iter().find_map(|s| t.strip_suffix(s)) {
            shortened = true;
            t = s;
        }
        if !shortened {
            break;
        }
        // an optional separator
        if let Some(s) = t.strip_suffix(SEPARATORS) {
            trimmed = s;
            t = s;
        }
        // a modifier, only when a separator is before it (so that no name is cut by chance)
        if let Some(t) = MODIFIERS.iter().find_map(|s| t.strip_suffix(s)) {
            if let Some(stripped) = t.strip_suffix(SEPARATORS) {
                trimmed = stripped;
            }
        }
    }
    &family[..len.min(family.len())]
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: TYP-008
    #[test]
    fn typ_008_the_words_that_only_say_the_style_are_cut_off_a_family_name_like_typst_does() {
        for (name, family) in
            [("Ubuntu Light", "Ubuntu"), ("Source Sans Pro SemiBold", "Source Sans Pro"), ("Hack", "Hack"), ("Liberation Serif", "Liberation Serif"), ("  .SF Pro Text Bold", "SF Pro Text"), ("Fira Sans Extra Condensed", "Fira Sans")]
        {
            assert_eq!(typographic(name), family, "{name}");
        }
    }

    // spec: TYP-008
    #[test]
    fn typ_008_the_bundled_fonts_have_the_family_names_the_rules_of_the_export_use() {
        assert_eq!(of(include_bytes!("../../../assets/fonts/LiberationSerif-Regular.ttf"), 0).as_deref(), Some("Liberation Serif"));
        assert_eq!(of(epaint_default_fonts::HACK_REGULAR, 0).as_deref(), Some("Hack"));
        assert_eq!(of(epaint_default_fonts::UBUNTU_LIGHT, 0).as_deref(), Some("Ubuntu"));
        assert_eq!(of(b"no font", 0), None);
    }
}
