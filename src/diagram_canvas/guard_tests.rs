use std::path::Path;

// spec: DRAW-022, DRAW-023
#[test]
fn draw_022_the_canvas_names_no_excalidraw_type() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("diagram_canvas");
    let mut checked = 0;
    for entry in std::fs::read_dir(&dir).expect("the canvas folder") {
        let path = entry.expect("an entry").path();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
        if !name.ends_with(".rs") || name.ends_with("_tests.rs") {
            continue;
        }
        checked += 1;
        let text = std::fs::read_to_string(&path).expect("a source file");
        for (i, line) in text.lines().enumerate() {
            let lower = line.to_lowercase();
            let bad = line.contains("crate::drawing") || line.contains("Scene") || line.contains("Element") || line.contains("DrawingDoc") || line.contains("Tool::") || lower.contains("excalidraw");
            assert!(!bad, "{name}:{}: names a type of the drawing editor: {line}", i + 1);
        }
    }
    assert!(checked >= 10, "the canvas files were found: {checked}");
}
