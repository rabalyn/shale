//! The fonts of a Typst export (TYP-008, ADR-0040, #815): the resolver of `fonts::resolve` decides the
//! text, the heading and the code font as it does for the built-in PDF (the note, the vault's settings, the
//! words `sans`, `serif` and `mono`), the files of the chosen families go into the compile, and a few `#set` and
//! `#show` rules after the template's own say which font each part is set in. What Typst needs itself is the few
//! fonts Shale bundles anyway (a math font) and Libertinus Serif, the face of its own defaults: the 17 fonts of
//! `typst-assets` (9.6 MB) are not embedded.

use crate::fonts::resolve::{self, Chosen, Engine, FaceKind, Request, Role, Values};
use crate::pdf::export_fonts::FontsAsk;
use std::path::Path;
use typst::foundations::Bytes;
use typst::text::Font;

const LIBERTINUS: [&[u8]; 4] = [
    include_bytes!("../../../assets/fonts/LibertinusSerif-Regular.otf"),
    include_bytes!("../../../assets/fonts/LibertinusSerif-Bold.otf"),
    include_bytes!("../../../assets/fonts/LibertinusSerif-Italic.otf"),
    include_bytes!("../../../assets/fonts/LibertinusSerif-BoldItalic.otf"),
];
const MATH: &[u8] = include_bytes!("../../../assets/fonts/STIXTwoMath-Regular.otf");
const SERIF: &[u8] = include_bytes!("../../../assets/fonts/LiberationSerif-Regular.ttf");

/// The family Typst's own defaults and the template files of Shale name.
const DEFAULT_TEXT: &str = "Libertinus Serif";
const DEFAULT_MONO: &str = "Hack";
const MATH_FAMILY: &str = "STIX Two Math";

/// The fonts every compile has: Libertinus Serif (four faces), STIX Two Math (the math font, also the one of the
/// editor's formulas) and Hack for code.
pub fn bundled() -> Vec<&'static [u8]> {
    let mut v: Vec<&'static [u8]> = LIBERTINUS.to_vec();
    v.push(MATH);
    v.push(epaint_default_fonts::HACK_REGULAR);
    v
}

/// The fonts an export chose: the files to add to the compile and the family for each role (none: the default).
#[derive(Default, Debug)]
pub struct Selection {
    pub files: Vec<Vec<u8>>,
    pub text: Option<String>,
    pub sans: Option<String>,
    pub mono: Option<String>,
    pub warnings: Vec<String>,
}

/// The family name of the first face of font data, as Typst matches it.
fn family(data: &[u8]) -> Option<String> {
    Font::new(Bytes::new(data.to_vec()), 0).map(|f| f.info().family.clone())
}

impl Selection {
    fn add(&mut self, data: Vec<u8>) {
        if !self.files.contains(&data) {
            self.files.push(data);
        }
    }

    /// The rules that set the document in the chosen fonts, to be written after the template's `#show:` rule (so that they
    /// win over the template's own). `defaults`: a template that is a file of Shale's own (the three of TYP-002) sets code in
    /// Hack; a package of Typst Universe keeps what its authors chose for what no role names.
    pub fn rules(&self, defaults: bool) -> String {
        let list = |name: &str| format!("({}, {})", super::writer::string(name), super::writer::string(DEFAULT_TEXT));
        // the math font is the bundled one (Typst's own default, New Computer Modern Math, is not embedded)
        let mut out = format!("#show math.equation: set text(font: ({}, {}))\n", super::writer::string(MATH_FAMILY), super::writer::string(DEFAULT_TEXT));
        if let Some(t) = &self.text {
            out.push_str(&format!("#set text(font: {})\n", list(t)));
        }
        // the headings follow the text unless the sans role says otherwise (ADR-0040 §1)
        if let Some(s) = &self.sans {
            out.push_str(&format!("#show heading: set text(font: {})\n", list(s)));
        }
        if let Some(m) = &self.mono {
            out.push_str(&format!("#show raw: set text(font: ({}, {}))\n", super::writer::string(m), super::writer::string(DEFAULT_MONO)));
        } else if defaults {
            out.push_str(&format!("#show raw: set text(font: {})\n", super::writer::string(DEFAULT_MONO)));
        }
        out
    }
}

/// Put `rules` behind the template's `#show:` rule, which ends the head of the source (`template::Template::call`).
pub fn insert_rules(source: &str, rules: &str) -> String {
    match source.split_once("\n)\n") {
        Some((head, body)) if !rules.is_empty() => format!("{head}\n)\n{rules}\n{body}"),
        _ => source.to_string(),
    }
}

/// Ask the resolver for the fonts of a note (PDF-034): the note's values (or what the dialog's fields say), the vault's
/// settings and the scan of the installed fonts come in `ask`; without it only the words `sans`, `serif`, `mono` of the note count. A book
/// has one font, its top note's, and a chapter's own is a warning (`chapters`, BOOK-022).
pub fn choose(vault_root: &Path, note: Values, chapters: Option<Vec<(String, Values)>>, ask: Option<&FontsAsk>) -> Selection {
    let mut sel = Selection::default();
    let vault = ask.map(|a| a.vault.clone()).unwrap_or_default();
    let catalogue = ask.map(|a| a.catalogue.clone()).unwrap_or_default();
    let request = Request { engine: Engine::Pdf, vault_root, note, book: chapters.is_some(), chapters: chapters.unwrap_or_default(), set: None, vault };
    let resolved = resolve::resolve(&request, &catalogue);
    sel.warnings = resolved.warnings.clone();
    if ask.is_some_and(|a| a.late) && resolved.pending {
        sel.warnings.push("The installed fonts were not looked up in time: a font that only the system has was not used.".into());
    }
    for role in Role::ALL {
        let name = match &resolved.pick(role).chosen {
            Chosen::Bundled(kind) => {
                let data: &[u8] = match kind {
                    crate::pdf::write::FontKind::Serif => SERIF,
                    crate::pdf::write::FontKind::Mono => epaint_default_fonts::HACK_REGULAR,
                    _ => epaint_default_fonts::UBUNTU_LIGHT,
                };
                let name = family(data);
                sel.add(data.to_vec());
                name
            }
            Chosen::Family(f) => {
                let mut name = None;
                for face in FaceKind::ALL.iter().filter_map(|k| f.face(*k)) {
                    match crate::fsutil::read(&face.path) {
                        Ok(bytes) => {
                            name = name.or_else(|| Font::new(Bytes::new(bytes.clone()), face.index).map(|x| x.info().family.clone()));
                            sel.add(bytes);
                        }
                        Err(e) => sel.warnings.push(format!("`{}`: the font file {} cannot be read ({e}).", role.property(), face.path.display())),
                    }
                }
                if name.is_none() {
                    sel.warnings.push(format!("`{}`: the font “{}” cannot be read; using the default.", role.property(), f.name));
                }
                name
            }
            Chosen::Default(_) | Chosen::TexLive(_) => None,
        };
        match role {
            Role::Text => sel.text = name,
            Role::Sans => sel.sans = name,
            Role::Mono => sel.mono = name,
        }
    }
    sel
}
