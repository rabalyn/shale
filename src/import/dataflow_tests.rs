//! The dataflow diagrams of the Word import and of an imported e-mail (DEV-030, `docs/dataflow/`):
//! each test runs the flow under the recorder and compares the diagram with the committed one.
//! The other two flows of the import (the Thunderbird store, a drop from another program) have
//! their tests next to the code they drive, because that code is private.

use super::*;

fn temp_dir(tag: &str) -> test_dir::TestDir {
    test_dir::TestDir::new(&format!("import-flow-{tag}"))
}

fn doc(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("docs/dataflow").join(name)
}

// spec: DEV-030
#[test]
fn dev_030_an_imported_email_is_a_dataflow_diagram() {
    let dir = temp_dir("mail");
    let mut vault = Vault::open(&dir.join("vault")).unwrap();
    let raw = crate::mail::tests::sample_eml();
    let items = vec![email_item(mail::parse(&raw), ("Neubau.eml".to_string(), raw))];
    let o = Options {
        folder: PathBuf::from("In"),
        tags: vec![],
        keep_original: true,
        keep_docx: true,
        people_dir: "Adressbuch".into(),
        other_books: vec![],
        header_list: false,
        cut: Default::default(),
        addons_folder: "addons".into(),
        ..Default::default()
    };
    let mut done = None;
    let flow = crate::dataflow::record(|| done = Some(import(crate::git::TreeGuard::shared_test(), &mut vault, &items, &o)));
    let done = done.expect("the import ran");
    assert!(done.errors.is_empty(), "{:?}", done.errors);
    assert_eq!(done.notes.len(), 1);
    crate::dataflow::verify(&doc("import-mail-text.md"), "import_mail_text", &crate::dataflow::render_mermaid(&flow));
}

/// A stand-in for pandoc that follows its contract: a picture next to where it runs, the note to
/// the file after `-o`.
#[cfg(unix)]
const PANDOC: &str = r#"
while [ $# -gt 0 ]; do case "$1" in -o) out="$2"; shift;; --lua-filter=*) cat "${1#--lua-filter=}" > /dev/null;; -M) meta="$2"; shift;; esac; shift; done
mkdir -p media; printf 'PNG' > media/image1.png
printf '## Fake\n\n![[%s/media/image1.png]]\n' "${meta#shale-media=}" > "$out""#;

// spec: DEV-030
#[cfg(unix)]
#[test]
fn dev_030_a_word_import_is_a_dataflow_diagram() {
    let dir = temp_dir("docx");
    let pandoc = dir.join("pandoc");
    crate::test_exec::write_script(&pandoc, &format!("#!/bin/sh\n{PANDOC}\n"));
    let word = dir.join("Report.docx");
    crate::fsutil::create_new(&word, b"PK fake docx").unwrap();
    let mut vault = Vault::open(&dir.join("vault")).unwrap();
    let items = vec![docx::docx_item(word, Some(pandoc))];
    let o = Options {
        folder: PathBuf::from("In"),
        tags: vec![],
        keep_original: false,
        keep_docx: true,
        people_dir: "Adressbuch".into(),
        other_books: vec![],
        header_list: false,
        cut: Default::default(),
        addons_folder: "addons".into(),
        ..Default::default()
    };
    let mut done = None;
    let flow = crate::dataflow::record(|| done = Some(import(crate::git::TreeGuard::shared_test(), &mut vault, &items, &o)));
    let done = done.expect("the import ran");
    assert!(done.errors.is_empty(), "{:?}", done.errors);
    assert_eq!(done.notes.len(), 1);
    crate::dataflow::verify(&doc("import-docx.md"), "import_docx", &crate::dataflow::render_mermaid(&flow));
}
