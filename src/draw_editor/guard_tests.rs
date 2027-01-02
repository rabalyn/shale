use std::path::Path;

// spec: DRAW-029
#[test]
fn draw_029_the_editor_names_no_file_format() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("draw_editor");
    let mut checked = 0;
    let mut folders = vec![dir];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).expect("an editor folder") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
            if !name.ends_with(".rs") || name.ends_with("_tests.rs") {
                continue;
            }
            checked += 1;
            let text = std::fs::read_to_string(&path).expect("a source file");
            for (i, line) in text.lines().enumerate() {
                let lower = line.to_lowercase();
                let bad = line.contains("crate::drawing") || line.contains("crate::diagram::") || line.contains("Scene") || line.contains("Element") || line.contains("DrawingDoc") || lower.contains("excalidraw");
                assert!(!bad, "{name}:{}: names a file format: {line}", i + 1);
            }
        }
    }
    assert!(checked >= 9, "the editor files were found: {checked}");
}

// spec: SHAPE-101
#[test]
fn shape_101_the_editor_names_no_drawing_format() {
    let mut folders = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("draw_editor")];
    let mut checked = 0;
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).expect("an editor folder") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
            if !name.ends_with(".rs") || name.ends_with("_tests.rs") {
                continue;
            }
            checked += 1;
            let text = std::fs::read_to_string(&path).expect("a source file");
            for (i, line) in text.lines().enumerate() {
                let lower = line.to_lowercase();
                let bad = ["excalidraw", "drawio", "draw.io", "mxcell", "customdata"].iter().any(|word| lower.contains(word));
                assert!(!bad, "{name}:{}: names a drawing format: {line}", i + 1);
            }
        }
    }
    assert!(checked >= 9, "the editor files were found: {checked}");
}
