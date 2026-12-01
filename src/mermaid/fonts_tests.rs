use super::*;
use crate::mermaid::helper::{layout_with, Request, Response};
use crate::mermaid::paint::Item;
use crate::mermaid::theme::Colors;

/// The widths of the boxes of a one-node diagram whose label is `Mmmmmmmmmm`, measured with the font that `font` is
/// (placed in the crate's cache as `family`, so the machine's own fonts are not looked at).
fn box_width(home: &Path, family: &str, font: &[u8]) -> f32 {
    seed(home, family, font).expect("the font is seeded");
    std::env::set_var(CACHE_ENV, home);
    let req = Request { text: "flowchart TD\n  A[Mmmmmmmmmm]\n".to_string(), colors: Colors::light() };
    let family = family.to_string();
    let Response::Drawn(list) = layout_with(&req, move |t| t.font_family = family) else { panic!("drawn") };
    list.items
        .iter()
        .find_map(|i| match i {
            Item::Rect { w, .. } => Some(*w),
            _ => None,
        })
        .expect("the node box")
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
