//! Mermaid diagrams in a site (MERM-014): an SVG file below `media/diagrams/` and an image of it in the page.

use super::test_support::{has, paths, text, Fixture};
use crate::mermaid::export::{file_name, InProcess};

const FLOW: &str = "flowchart TD\n    A[Start] --> B{Choose}\n    B -->|yes| C[Done]";

fn vault(tag: &str, note: &str) -> Fixture {
    Fixture::with(tag, "\"all_notes\": true", &[("N.md", note), ("Other.md", "other")])
}

// spec: MERM-014
#[test]
fn merm_014_a_diagram_is_an_svg_file_in_the_media_and_an_image_in_the_page_with_its_code_as_alt_text() {
    let _in_process = InProcess::on();
    let f = vault("m014", &format!("Before\n\n```mermaid\n{FLOW}\n```\n\nAfter $5\n"));
    let e = f.export();
    let name = file_name(FLOW);
    let path = format!("static/media/diagrams/{name}");
    assert!(has(&e, &path) && e.media.contains(&path), "{:?}", paths(&e));
    let svg = text(&e, &path);
    assert!(svg.starts_with("<svg ") && svg.contains(">Start</text>") && svg.contains(">Choose</text>"), "{svg}");
    let page = text(&e, "content/n.md");
    let width: f32 = svg.split("width=\"").nth(1).and_then(|s| s.split('"').next()).unwrap().parse().unwrap();
    let size = width.ceil() as u32;
    assert!(page.contains(&format!("](/media/diagrams/{name} \"shale:diagram={size}x")), "{page}");
    assert!(page.contains("![flowchart TD&#10;    A\\[Start\\] --> B{Choose}&#10;"), "the code is the alt text, escaped for Markdown: {page}");
    assert!(!page.contains("```mermaid"), "the block is replaced: {page}");
    assert!(page.contains("Before") && page.contains("After \\$5"), "the text around it is the page's: {page}");
    assert!(!svg.contains("<script") && !svg.contains("href"), "no script, no link");
}

// spec: MERM-014
#[test]
fn merm_014_the_file_is_the_same_for_two_equal_diagrams_and_another_for_another_text() {
    let _in_process = InProcess::on();
    let other = FLOW.replace("Done", "Finished");
    let f = vault("m014-same", &format!("```mermaid\n{FLOW}\n```\n\n```mermaid\n{FLOW}\n```\n\n~~~mermaid\n{other}\n~~~\n"));
    let e = f.export();
    let files: Vec<&str> = paths(&e).into_iter().filter(|p| p.starts_with("static/media/diagrams/")).collect();
    assert_eq!(files.len(), 2, "{files:?}");
    assert!(files.contains(&format!("static/media/diagrams/{}", file_name(FLOW)).as_str()));
    assert!(files.contains(&format!("static/media/diagrams/{}", file_name(&other)).as_str()));
    // exported again, the same tree
    let again = f.export();
    assert_eq!(paths(&e), paths(&again));
}

// spec: MERM-014, MERM-003
#[test]
fn merm_014_a_diagram_that_cannot_be_drawn_stays_its_code_block_and_the_summary_says_why() {
    let _in_process = InProcess::on();
    let f = vault("m014-fail", "```mermaid\nsequenceDiagram\nA-xB: hi\n```\n\n```mermaid\nnot a diagram\n```\n\n```js\nlet a = 1;\n```\n");
    let e = f.export();
    let page = text(&e, "content/n.md");
    assert!(page.contains("```mermaid\nsequenceDiagram\nA-xB: hi\n```") && page.contains("```mermaid\nnot a diagram\n```") && page.contains("```js"), "{page}");
    assert!(!paths(&e).iter().any(|p| p.contains("media/diagrams")), "{:?}", paths(&e));
    let said: Vec<&String> = e.warnings.iter().filter(|w| w.contains("a diagram is published as its code")).collect();
    assert_eq!(said.len(), 2, "{:?}", e.warnings);
    assert!(said.iter().all(|w| w.starts_with("N.md: ")), "{said:?}");
}

// spec: MERM-014
#[test]
fn merm_014_hostile_labels_and_links_of_a_diagram_never_reach_the_page_or_the_file_as_markup() {
    let _in_process = InProcess::on();
    let code = "flowchart TD\n    A[\"<script>alert(1)</script> & Secret\"] --> B[x]\n    click A \"https://evil.example\"";
    let f = vault("m014-evil", &format!("```mermaid\n{code}\n```\n"));
    let e = f.export();
    let page = text(&e, "content/n.md");
    assert!(!page.contains("media/diagrams") || !page.replace("\\<", "").contains("<script"), "a drawn diagram is an image whose alt text is escaped: {page}");
    for file in e.files.iter().filter(|f| f.path.ends_with(".svg") && f.path.contains("diagrams")) {
        let svg = text(&e, &file.path);
        assert!(!svg.contains("href") && !svg.contains("https://evil.example"), "a click is never followed: {svg}");
    }
}
