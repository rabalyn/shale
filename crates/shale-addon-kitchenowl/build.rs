//! Puts beside the helper what the host reads of a shipped add-on (EXT-106, EXT-083), in `target/<profile>/`, the folder the host
//! looks in during development and the one the packaging scripts copy from: `shale-source-kitchenowl.toml` (the manifest), and, under
//! the helper's name because a shipped helper shares its folder with the program, `shale-source-kitchenowl.i18n/` (the language
//! files, EXT-581), `shale-source-kitchenowl.icons.json` and `shale-source-kitchenowl.LICENSES.txt` (the icon pack and the licences
//! of its pictures, EXT-572). No dependency: only the standard library.

use std::path::PathBuf;

/// (the file of the crate, its name beside the helper)
const SHIPPED: [(&str, &str); 5] = [
    ("manifest.toml", "shale-source-kitchenowl.toml"),
    ("i18n/en.ftl", "shale-source-kitchenowl.i18n/en.ftl"),
    ("i18n/de.ftl", "shale-source-kitchenowl.i18n/de.ftl"),
    ("icons/pack/icons.json", "shale-source-kitchenowl.icons.json"),
    ("icons/pack/LICENSES.txt", "shale-source-kitchenowl.LICENSES.txt"),
];

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let dir = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"));
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));
    // `OUT_DIR` is `<profile>/build/<crate>-<hash>/out`, or deeper in a newer cargo layout: the profile folder is the one above `build`
    let profile = out.ancestors().find(|a| a.file_name().is_some_and(|n| n == "build")).and_then(|b| b.parent()).expect("OUT_DIR is below the profile folder");
    // the old copy goes first, so that a language that was removed does not stay
    let languages = profile.join("shale-source-kitchenowl.i18n");
    if languages.exists() {
        std::fs::remove_dir_all(&languages).expect("remove the old copy of the language files");
    }
    std::fs::create_dir_all(&languages).expect("the folder of the language files");
    for (from, to) in SHIPPED {
        println!("cargo:rerun-if-changed={from}");
        std::fs::copy(dir.join(from), profile.join(to)).unwrap_or_else(|e| panic!("copy {from} next to the helper: {e}"));
    }
}
