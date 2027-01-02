//! `src/shapes/` names no file format, no window and no JSON (SHAPE-101), in comments too. This file, which holds the words, is
//! the one that is not read.

use std::path::Path;

const WORDS: [&str; 10] = ["excalidraw", "drawio", "mxcell", "customdata", "egui", "eframe", "serde_json", "crate::drawing", "crate::diagram", "crate::draw_editor"];

/// The add-on that ships sets is named by its folder, to read what it ships: the one mention of a format here.
const ADDON_FOLDER: (&str, &str) = ("shipped_tests.rs", "shale-addon-drawio");

// spec: SHAPE-101
#[test]
fn shape_101_the_shapes_name_no_format_no_window_and_no_json() {
    let mut folders = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("shapes")];
    let mut checked = 0;
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).expect("a folder of the shapes") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
            if !name.ends_with(".rs") || name == "guard_tests.rs" {
                continue;
            }
            checked += 1;
            let text = std::fs::read_to_string(&path).expect("a source file");
            for (i, line) in text.lines().enumerate() {
                let mut line = line.to_lowercase();
                if name == ADDON_FOLDER.0 {
                    line = line.replace(ADDON_FOLDER.1, "");
                }
                let word = WORDS.iter().find(|word| line.contains(*word));
                assert!(word.is_none(), "{name}:{}: names {word:?}: {line}", i + 1);
            }
        }
    }
    assert!(checked >= 30, "the files of the shapes were found: {checked}");
}
