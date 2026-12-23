//! Diagrams of an add-on's file format in a site (EXT-393): a diagram a published note embeds is its page as an SVG picture below `media/diagrams/`, once for each page; a diagram that cannot
//! be had is a placeholder and a warning and the export goes on; without the add-on the file is what it always was; the file itself is never touched.

use super::test_support::{paths, text, Fixture};
use crate::diagram_embed::test_source::{FakeSource, Mode};
use crate::diagram_embed::{use_service, Service};

fn vault(tag: &str, note: &str) -> Fixture {
    Fixture::with(tag, "\"include_tags\": [\"pub\"]", &[("N.md", note), ("a.fake", "abcdef"), ("Unused.fake", "unused")])
}

// spec: EXT-393, EXT-362
#[test]
fn ext_393_a_diagram_that_a_published_note_embeds_is_written_as_an_svg_picture_once_for_each_page() {
    let f = vault("diagram-site", "#pub\n![[a.fake#Second|300]]\n\n![[a.fake]] ![[a.fake#Second]]\n");
    let source = FakeSource::new();
    let own = Service::standard();
    own.set_source(Some(source.clone()));
    let _use = use_service(own);
    let e = f.export();
    let b = text(&e, "content/n.md");
    assert!(b.contains("![](/media/diagrams/diagram-") && b.contains(".svg \"shale:drawing=") && b.contains(";width=300\")"), "{b}");
    let pictures: Vec<&str> = paths(&e).into_iter().filter(|p| p.starts_with("static/media/diagrams/")).collect();
    assert_eq!(pictures.len(), 2, "two pages, one file each: {pictures:?}");
    for p in &pictures {
        let svg = text(&e, p);
        assert!(svg.starts_with("<?xml") && svg.contains("<svg ") && !svg.contains("<script"), "{p}");
        assert!(e.media.contains(&p.to_string()));
    }
    assert!(!paths(&e).iter().any(|p| p.contains("a.fake") || p.contains("Unused")), "neither the file nor a diagram no note embeds is written: {:?}", paths(&e));
    assert_eq!(source.fetched(), 2, "each page was had once");
    let again = f.export();
    assert_eq!(text(&again, "content/n.md"), b, "the same export, every time");
    assert_eq!(source.fetched(), 2, "from the cache");
}

// spec: EXT-393, EXT-394
#[test]
fn ext_393_a_diagram_that_failed_is_a_placeholder_and_a_sentence_and_without_the_add_on_the_file_is_what_it_was() {
    let f = vault("diagram-site-failed", "#pub\n![[a.fake#Nope]]\n\nafter\n");
    let source = FakeSource::new();
    let own = Service::standard();
    own.set_source(Some(source.clone()));
    let _use = use_service(own);
    let e = f.export();
    let b = text(&e, "content/n.md");
    assert!(b.contains("*(media not available: a.fake)*") && b.contains("after"), "{b}");
    assert!(e.warnings.iter().any(|w| w.contains("The diagram a.fake is not in the export: There is no page named Nope.")), "{:?}", e.warnings);
    assert!(!paths(&e).iter().any(|p| p.starts_with("static/media/diagrams/")));
    source.set(Mode::Absent);
    let plain = f.export();
    assert!(!paths(&plain).iter().any(|p| p.starts_with("static/media/diagrams/")), "nothing is drawn without the add-on");
    let plain_note = text(&plain, "content/n.md");
    assert!(plain_note.contains("Embedded file not available") && plain_note.contains("after"), "as any embed of a file that the site cannot show: {plain_note}");
    assert_eq!(std::fs::read(f.dir.join("a.fake")).unwrap(), b"abcdef", "the file is as it was");
}
