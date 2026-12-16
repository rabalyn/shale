//! A diagram of an add-on's file format in the built-in PDF export (EXT-393): its page is a picture in the column at the size the editor gives it, a diagram that cannot be had is a sentence in
//! the report and the export goes on, a file no add-on claims is what it always was, and the file is never touched.

use crate::diagram_embed::test_source::{FakeSource, Mode};
use crate::diagram_embed::{use_service, Service};
use crate::pdf::export::{export_note_until, ExportOptions};
use crate::vault::{FileStamp, Vault};
use std::path::Path;
use test_dir::TestDir;

fn images(bytes: &[u8]) -> usize {
    bytes.windows(b"/Subtype /Image".len()).filter(|w| *w == b"/Subtype /Image").count()
}

fn vault() -> (Vault, TestDir) {
    let d = TestDir::new("pdf-diagram");
    std::fs::write(d.join("a.fake"), b"abcd").unwrap();
    std::fs::write(d.join("N.md"), "x").unwrap();
    (Vault::open(&d).unwrap(), d)
}

// spec: EXT-393, EXT-362, EXT-394
#[test]
fn ext_393_a_diagram_is_a_picture_in_the_pdf_and_a_diagram_that_failed_is_a_sentence_in_the_report() {
    let (v, d) = vault();
    let before = (std::fs::read(d.join("a.fake")).unwrap(), FileStamp::of(&d.join("a.fake")));
    let source = FakeSource::new();
    let own = Service::standard();
    own.set_source(Some(source.clone()));
    let _use = use_service(own);
    let export = |text: &str| export_note_until(&v, Path::new("N.md"), text, &ExportOptions::for_note(), None).unwrap();
    let made = export("before\n\n![[a.fake]]\n\n![[a.fake#Second|200]]\n\nafter\n");
    assert_eq!(images(&made.bytes), 2, "one picture for each page");
    assert!(made.warnings.is_empty(), "{:?}", made.warnings);
    assert_eq!(source.fetched(), 2);
    let failed = export("before\n\n![[a.fake#Nope]]\n\nafter\n");
    assert_eq!(images(&failed.bytes), 0);
    assert!(failed.warnings.iter().any(|w| w.contains("The diagram a.fake is not in the export: There is no page named Nope.")), "{:?}", failed.warnings);
    source.set(Mode::Absent);
    let plain = export("![[a.fake]]\n");
    assert_eq!(images(&plain.bytes), 0, "without the add-on it is what an unknown file is");
    assert!(!plain.warnings.iter().any(|w| w.contains("diagram")), "{:?}", plain.warnings);
    assert_eq!((std::fs::read(d.join("a.fake")).unwrap(), FileStamp::of(&d.join("a.fake"))), before, "the file is as it was");
}
