//! OWN-020: the built-in PDF of a note draws no version of the person's, not even through a note that embeds it, and a note with a marker without a partner is not exported.

use super::export::{export_note, ExportOptions};
use super::thesis_tests::drawn;
use crate::vault::Vault;
use std::path::Path;

// spec: OWN-020, PDF-001
#[test]
fn own_020_the_built_in_pdf_draws_no_version_of_the_person_and_a_marker_without_a_partner_ends_the_export() {
    let dir = test_dir::TestDir::with_name("pdf-own020", "vault");
    std::fs::write(dir.join("A.md"), "# A\n\ntext of a\n\n<!-- shale: mine -->\n## h\nSECRET\n<!-- /shale: mine -->\n\n<!-- shale: check 1 sha256-64 a=0123456789abcdef -->\n").unwrap();
    std::fs::write(dir.join("B.md"), "# B\n\n![[A#h]]\n\n![[A]]\n").unwrap();
    std::fs::write(dir.join("C.md"), "# C\n\n<!-- shale: mine -->\nSECRET\n").unwrap();
    let v = Vault::open(&dir).unwrap();
    for rel in ["A.md", "B.md"] {
        let rel = Path::new(rel);
        let bytes = export_note(&v, rel, &v.notes[rel].text, &ExportOptions::for_note()).unwrap();
        let text = drawn(&bytes);
        assert!(!text.contains("SECRET") && !text.contains("shale"), "{rel:?}: {text}");
        assert!(text.contains("text of a"), "{rel:?}: {text}");
    }
    let err = export_note(&v, Path::new("C.md"), &v.notes[Path::new("C.md")].text, &ExportOptions::for_note()).unwrap_err();
    assert!(err.contains("line 3"), "{err}");
}
