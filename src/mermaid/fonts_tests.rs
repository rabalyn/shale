use super::*;
use crate::mermaid::helper::{layout_with, Request, Response};
use crate::mermaid::paint::Item;
use crate::mermaid::theme::Colors;

/// The widths of the boxes of a one-node diagram whose label is `Mmmmmmmmmm`, measured with the font that `font` is
/// (placed in the crate's cache as `family`, so the machine's own fonts are not looked at).
fn box_width(home: &Path, family: &str, font: &[u8]) -> f32 {
    label_width(home, family, font, "Mmmmmmmmmm").expect("drawn")
}

/// The cache home is an environment variable of the whole process, and the crate remembers what it found for a family for the
/// life of the process: the measurements take turns, so that no other test's home is in place while a family is first looked up.
static HOME_TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The width of the box of a one-node diagram labelled `label`, measured with `font` (see [`box_width`]); `None` when the
/// diagram is not drawn.
fn label_width(home: &Path, family: &str, font: &[u8], label: &str) -> Option<f32> {
    let _turn = HOME_TURN.lock().unwrap_or_else(|e| e.into_inner());
    seed(home, family, font).expect("the font is seeded");
    std::env::set_var(CACHE_ENV, home);
    let req = Request { text: format!("flowchart TD\n  A[\"{label}\"]\n"), colors: Colors::light() };
    let family = family.to_string();
    let Response::Drawn(list) = layout_with(&req, move |t| t.font_family = family) else { return None };
    list.items.iter().find_map(|i| match i {
        Item::Rect { w, .. } => Some(*w),
        _ => None,
    })
}

fn font(name: &str) -> Vec<u8> {
    std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("assets").join("fonts").join(name)).expect("a font of the repository")
}

// spec: MERM-021
#[test]
fn merm_021_the_cache_home_is_shales_own_folder_below_its_data_folder() {
    let home = cache_home();
    assert!(home.ends_with(Path::new("shale").join("mermaid")), "{}", home.display());
    assert_eq!(font_cache(&home), home.join("mmdr").join("font-cache"));
    assert!(!home.components().any(|c| c.as_os_str() == ".cache"), "not the hidden cache of the crate");
}

// spec: MERM-021
#[test]
fn merm_021_text_is_measured_with_the_font_of_the_cache_whatever_fonts_the_machine_has() {
    let dir = test_dir::TestDir::new("mermaid-fonts");
    let serif = box_width(&dir.path().join("a"), "ShaleTest Serif", &font("LiberationSerif-Regular.ttf"));
    let other = box_width(&dir.path().join("b"), "ShaleTest Other", &font("Virgil.otf"));
    assert!(serif > 20.0 && other > 20.0);
    assert!((serif - other).abs() > 1.0, "two fonts of the cache measure differently: {serif} and {other}");
    // the same font again gives the same width: the measurement does not depend on the machine
    let again = box_width(&dir.path().join("c"), "ShaleTest Serif", &font("LiberationSerif-Regular.ttf"));
    assert_eq!(serif, again);
}

// spec: MERM-021
#[test]
fn merm_021_the_crates_cache_file_names_follow_the_hash_of_its_key() {
    // the seeded file is the one the crate reads back: its name stem is stable for one family and differs between families
    assert_eq!(cache_stem("ShaleTest Serif"), cache_stem(" ShaleTest Serif "));
    assert_ne!(cache_stem("ShaleTest Serif"), cache_stem("ShaleTest Other"));
}

// spec: MERM-021
#[test]
fn merm_021_on_windows_the_cache_home_is_below_the_temporary_folder_and_elsewhere_below_the_cache_folder() {
    let dir = test_dir::TestDir::new("mermaid-cache-home");
    let (cache, temp) = (dir.join("cache"), dir.join("temp"));
    let tail = Path::new("shale").join("mermaid");
    assert_eq!(cache_home_in(true, Some(cache.clone()), temp.clone()), temp.join(&tail));
    assert_eq!(cache_home_in(false, Some(cache.clone()), temp.clone()), cache.join(&tail));
    assert_eq!(cache_home_in(true, None, temp.clone()), temp.join(&tail), "Windows needs no cache folder");
    assert!(cache_home_in(false, None, temp).starts_with(crate::userdirs::no_home_dir()), "no cache folder: an error place, not the temporary folder");
}

/// The labels of the width tests: ASCII only, accents and symbols, CJK (the crate counts one em for it whatever the font
/// has), a script the two fonts lack (the crate counts 0.56 em) and a mix with an emoji sequence.
const LABELS: [&str; 5] = [
    "The quick brown fox jumps over the lazy dog 0123456789",
    "Gr\u{fc}\u{df}e, \u{f1}and\u{fa} \u{2013} caf\u{e9} \u{20ac} \u{fb01}",
    "\u{65e5}\u{672c}\u{8a9e}\u{306e}\u{30c6}\u{30ad}\u{30b9}\u{30c8} text",
    "\u{710}\u{712}\u{713} \u{a669} \u{58e}",
    "ok \u{1f600} \u{1f468}\u{200d}\u{1f469} done",
];

// The widths of the boxes that `LABELS` give, as the code measured them that read the fonts with `ttf-parser` 0.25 and
// `fontdb` 0.23 (BUILD-065): the reading with `skrifa` must give the same bits, because the widths decide the layout of
// every diagram. Taken from the commit before the change (a46d2322e).
const SERIF_WIDTHS: [f32; 5] = [280.6951, 241.28525, 196.49316, 115.173775, 162.46558];
const VIRGIL_WIDTHS: [f32; 5] = [248.06657, 248.06657, 210.34601, 117.237656, 166.2985];

// spec: BUILD-065
#[test]
fn build_065_the_widths_of_fixed_labels_are_the_ones_the_ttf_parser_code_measured() {
    let dir = test_dir::TestDir::new("mermaid-fonts-widths");
    for (font_name, family, expected) in [("LiberationSerif-Regular.ttf", "ShaleTest Serif", SERIF_WIDTHS), ("Virgil.otf", "ShaleTest Other", VIRGIL_WIDTHS)] {
        let bytes = font(font_name);
        for (i, label) in LABELS.iter().enumerate() {
            let home = dir.path().join(format!("{family}-{i}"));
            let width = label_width(&home, family, &bytes, label).expect("drawn");
            assert_eq!(width.to_bits(), expected[i].to_bits(), "{font_name}, {label:?}: {width} and not {}", expected[i]);
        }
    }
}

// spec: BUILD-065
#[test]
fn build_065_a_broken_font_in_the_cache_is_not_a_panic() {
    let dir = test_dir::TestDir::new("mermaid-fonts-broken");
    let whole = font("LiberationSerif-Regular.ttf");
    let broken: [(&str, Vec<u8>); 5] = [
        ("cut in the middle", whole[..whole.len() / 2].to_vec()),
        ("cut in the table directory", whole[..40].to_vec()),
        ("only the magic", whole[..4].to_vec()),
        ("zeros", vec![0; 4096]),
        ("the tables overwritten", whole.iter().enumerate().map(|(i, b)| if i > 300 { 0xff } else { *b }).collect()),
    ];
    for (i, (what, bytes)) in broken.into_iter().enumerate() {
        let home = dir.path().join(format!("broken-{i}"));
        // the crate remembers a family for the life of the process, so each broken font has a family of its own;
        // whether it is drawn with the machine's own font or with the crate's estimate, the diagram is answered
        assert!(label_width(&home, &format!("ShaleTest Broken {i}"), &bytes, LABELS[0]).is_some(), "{what}");
    }
}
