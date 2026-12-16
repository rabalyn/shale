//! What the Typst export reads from the disk (SEC-087): the pictures of the vault inside it, the pictures it fetched itself, with a cap,
//! and nothing else.

use super::export::export;
use super::reads;
use super::template;
use test_dir::TestDir;

fn png() -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(4, 4, image::Rgb([20, 120, 220])).write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

/// A folder with a vault in it (`vault/notes`), and a picture beside the vault that no note of it may read.
fn layout(tag: &str) -> (TestDir, std::path::PathBuf, std::path::PathBuf) {
    let base = TestDir::new(tag);
    let notes = base.path().join("vault").join("notes");
    std::fs::create_dir_all(&notes).unwrap();
    std::fs::write(base.path().join("secret.png"), png()).unwrap();
    std::fs::write(notes.join("own.png"), png()).unwrap();
    let root = base.path().join("vault");
    (base, root, notes)
}

// spec: SEC-087
#[test]
fn sec_087_a_picture_is_read_only_from_inside_the_vault() {
    let (_base, root, notes) = layout("typst-reads-inside");
    let own = reads::vault_file(&root, &notes.join("own.png")).unwrap_or_else(|e| panic!("{e}"));
    assert!(reads::picture(&own).is_ok());
    // a path that climbs out of the vault, and one that does not exist
    assert!(reads::vault_file(&root, &notes.join("..").join("..").join("secret.png")).is_err());
    assert!(reads::vault_file(&root, &notes.join("none.png")).is_err());
    // a folder is no picture
    assert!(reads::picture(&notes).is_err());
}

// spec: SEC-087
#[cfg(unix)]
#[test]
fn sec_087_a_link_in_the_vault_that_leads_out_of_it_is_not_followed() {
    // (Windows: a link needs a privilege there, and the check is the same `ensure_no_links` for a reparse point)
    let (base, root, notes) = layout("typst-reads-link");
    std::os::unix::fs::symlink(base.path().join("secret.png"), notes.join("link.png")).unwrap();
    std::os::unix::fs::symlink(base.path(), notes.join("up")).unwrap();
    assert!(reads::vault_file(&root, &notes.join("link.png")).is_err());
    assert!(reads::vault_file(&root, &notes.join("up").join("secret.png")).is_err());
}

// spec: SEC-087
#[cfg(unix)]
#[test]
fn sec_087_a_device_is_no_picture() {
    // (a device file exists on Unix only)
    assert!(reads::picture(std::path::Path::new("/dev/zero")).is_err());
}

// spec: SEC-087
#[test]
fn sec_087_a_picture_over_the_cap_is_not_read() {
    let dir = TestDir::new("typst-reads-cap");
    let big = dir.path().join("big.png");
    let file = std::fs::File::create(&big).unwrap();
    // a sparse file: its size is past the cap, and no byte of it is read
    file.set_len(crate::limits::MAX_TYPST_PICTURE_BYTES + 1).unwrap();
    let why = reads::picture(&big).expect_err("refused");
    assert!(why.contains("larger"), "{why}");
}

// spec: SEC-087
#[test]
fn sec_087_a_web_picture_is_read_only_when_the_export_fetched_it_and_never_as_pdf_or_svg() {
    let dir = TestDir::new("typst-reads-web");
    let write = |name: &str, bytes: &[u8]| {
        let p = dir.path().join(name);
        std::fs::write(&p, bytes).unwrap();
        crate::web_images::file_address(&p)
    };
    let (ok, other, pdf, svg_named_png, pdf_named_png, gz) =
        (write("a.png", &png()), write("b.png", &png()), write("c.pdf", b"%PDF-1.7"), write("d.png", b"<?xml version=\"1.0\"?><svg xmlns=\"x\"/>"), write("e.png", b"%PDF-1.7 x"), write("f.png", &[0x1f, 0x8b, 8, 0]));
    let allowed = [ok.clone(), pdf.clone(), svg_named_png.clone(), pdf_named_png.clone(), gz.clone()];
    assert_eq!(std::fs::read(reads::web_picture(&ok, &allowed).unwrap_or_else(|e| panic!("{e}"))).unwrap(), png(), "the file itself is what goes into the compile");
    // not fetched by this export
    assert!(reads::web_picture(&other, &allowed).expect_err("refused").contains("not a picture this export fetched"));
    // a file address of any other file of the machine
    assert!(reads::web_picture("file:///etc/passwd", &allowed).is_err());
    for refused in [&pdf, &svg_named_png, &pdf_named_png, &gz] {
        assert!(reads::web_picture(refused, &allowed).expect_err("refused").contains("PDF and SVG"), "{refused}");
    }
}

// spec: SEC-087
#[test]
fn sec_087_the_export_leaves_out_a_picture_outside_the_vault_and_prints_one_inside() {
    let (_base, root, notes) = layout("typst-reads-export");
    let (e1, e2, e3) = (super::test_engine::fresh(), super::test_engine::fresh(), super::test_engine::fresh());
    let inside = export("# T\n\n![[own.png]]\n", &template::THESIS, None, &notes, &super::compile_tests::reads(&root, &e1), &Default::default(), None).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(inside.pdf.starts_with(b"%PDF") && inside.warnings.iter().all(|w| w.contains("author")), "{:?}", inside.warnings);
    // the picture beside the vault is not put into the compile: Typst does not find it
    let outside = export("# T\n\n![[../../secret.png]]\n", &template::THESIS, None, &notes, &super::compile_tests::reads(&root, &e2), &Default::default(), None);
    assert!(outside.is_err(), "a picture outside the vault must not be read");
    // and a file address of the machine is no picture of this export
    let uri = crate::web_images::file_address(&notes.join("own.png"));
    let by_address = export(&format!("# T\n\n![x](<{uri}>)\n"), &template::THESIS, None, &notes, &super::compile_tests::reads(&root, &e3), &Default::default(), None);
    assert!(by_address.is_err(), "a file address that was not fetched must not be read");
}

/// A vault with `Boards.md` and `Notes/Own.md` and the pictures `z_media/screenshots/boards.png` and `Notes/own.png`.
fn picture_vault(tag: &str) -> (TestDir, crate::vault::Vault) {
    let dir = TestDir::new(tag);
    std::fs::create_dir_all(dir.path().join("z_media").join("screenshots")).unwrap();
    std::fs::create_dir_all(dir.path().join("Notes")).unwrap();
    std::fs::write(dir.path().join("z_media").join("screenshots").join("boards.png"), png()).unwrap();
    std::fs::write(dir.path().join("Notes").join("own.png"), png()).unwrap();
    std::fs::write(dir.path().join("Boards.md"), "---\ntitle: Boards\nauthor: A\n---\n# Boards\n\n## One\n\n![[boards.png]]\n").unwrap();
    std::fs::write(dir.path().join("Notes").join("Own.md"), "# Own\n").unwrap();
    let vault = crate::vault::Vault::open(dir.path()).unwrap();
    (dir, vault)
}

// spec: PDF-050
#[test]
fn pdf_050_a_picture_is_found_like_a_link_of_the_note_by_name_anywhere_in_the_vault_else_next_to_the_note() {
    let (dir, vault) = picture_vault("typst-picture-abs");
    let boards = dir.path().join("z_media").join("screenshots").join("boards.png");
    assert_eq!(reads::picture_abs(&vault, Some(std::path::Path::new("Boards.md")), "boards.png").map(|p| p.canonicalize().unwrap()), Some(boards.canonicalize().unwrap()), "by its name, from another folder");
    let own = dir.path().join("Notes").join("own.png");
    assert_eq!(reads::picture_abs(&vault, Some(std::path::Path::new("Notes/Own.md")), "own.png").map(|p| p.canonicalize().unwrap()), Some(own.canonicalize().unwrap()));
    // a name no file has is looked for next to the note, so the caller's check says it is missing
    let missing = reads::picture_abs(&vault, Some(std::path::Path::new("Notes/Own.md")), "none.png").unwrap();
    assert_eq!(missing, vault.abs(std::path::Path::new("Notes/Own.md")).parent().unwrap().join("none.png"));
    assert_eq!(reads::picture_abs(&vault, None, "none.png"), None);
}

// spec: PDF-050
#[test]
fn pdf_050_a_single_note_with_a_picture_in_another_folder_exports_with_typst() {
    let (dir, vault) = picture_vault("typst-picture-folder");
    let note = std::fs::read_to_string(dir.path().join("Boards.md")).unwrap();
    let opts = crate::pdf::export::ExportOptions { typst: Some("thesis"), engine: Some(super::test_engine::fresh()), ..crate::pdf::export::ExportOptions::for_note() };
    let made = crate::pdf::export::export_note_until(&vault, std::path::Path::new("Boards.md"), &note, &opts, None).unwrap_or_else(|e| panic!("{e}"));
    assert!(made.bytes.starts_with(b"%PDF-"), "made by Typst");
    assert!(made.warnings.is_empty(), "the picture was found: {:?}", made.warnings);
}
