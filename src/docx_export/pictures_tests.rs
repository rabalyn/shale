//! DOCX-026: a Markdown picture is found like every other picture of the vault, and one that is not in the Word file is a warning.

use super::vault_paths;
use crate::docx_export::{export, Job};
use crate::vault::Vault;
use std::path::Path;
use std::sync::atomic::AtomicBool;

/// A vault in a fresh folder with the given files (vault paths, `/` between the parts; each holds a few bytes).
fn vault_with(tag: &str, files: &[&str]) -> (test_dir::TestDir, Vault) {
    let dir = test_dir::TestDir::new(tag);
    for f in files {
        let path = f.split('/').fold(dir.to_path_buf(), |p, part| p.join(part));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"x").unwrap();
    }
    let vault = Vault::open(&dir).unwrap();
    (dir, vault)
}

/// `text` of the note `rel` as `vault_paths` writes it, and its warnings; no formula SVGs.
fn run(vault: &Vault, rel: &str, text: &str) -> (String, Vec<String>) {
    vault_paths(vault, Path::new(rel), text, &|_| None)
}

// spec: DOCX-026
#[test]
fn docx_026_a_bare_name_in_another_folder_is_written_with_its_vault_path_and_alt_and_title_stay() {
    let (_dir, vault) = vault_with("docx026-bare", &["Notes/A.md", "z_media/shots/shot.png"]);
    let (out, warnings) = run(&vault, "Notes/A.md", "Before ![alt *text*](shot.png \"The Title\") after\n");
    assert_eq!(out, "Before ![alt *text*](z_media/shots/shot.png \"The Title\") after\n");
    assert!(warnings.is_empty(), "{warnings:?}");
}

// spec: DOCX-026
#[test]
fn docx_026_a_path_from_the_notes_own_folder_from_the_root_and_up_is_the_same_vault_path() {
    let (_dir, vault) = vault_with("docx026-paths", &["Notes/A.md", "Notes/media/x.png", "z_media/y.jpg"]);
    let (out, warnings) = run(&vault, "Notes/A.md", "![](media/x.png)\n\n![](Notes/media/x.png)\n\n![](../z_media/y.jpg)\n\n![](z_media/y.jpg)\n");
    assert_eq!(out, "![](Notes/media/x.png)\n\n![](Notes/media/x.png)\n\n![](z_media/y.jpg)\n\n![](z_media/y.jpg)\n");
    assert!(warnings.is_empty(), "{warnings:?}");
}

// spec: DOCX-026
#[test]
fn docx_026_names_with_a_space_a_hash_a_percent_parentheses_and_an_umlaut_are_percent_encoded() {
    let (_dir, vault) = vault_with("docx026-odd", &["N.md", "C# no (1)/\u{e4} 50%.png", "my pics (2)/b.webp"]);
    // the written `#` would start a heading, so a `%23` is how such a name is written
    let (out, warnings) = run(&vault, "N.md", "![a](C%23%20no%20%281%29/%C3%A4%2050%25.png)\n\n![b](<my pics (2)/b.webp> \"T\")\n\n![c](b.webp)\n");
    let encoded = "C%23%20no%20%281%29/%C3%A4%2050%25.png";
    assert_eq!(out, format!("![a]({encoded})\n\n![b](my%20pics%20%282%29/b.webp \"T\")\n\n![c](my%20pics%20%282%29/b.webp)\n"));
    assert!(warnings.is_empty(), "{warnings:?}");
}

// spec: DOCX-026
#[test]
fn docx_026_every_picture_type_is_written_png_jpg_gif_bmp_webp_and_a_formula_svg() {
    let (_dir, vault) = vault_with("docx026-types", &["N.md", "p/a.png", "p/b.jpg", "p/c.jpeg", "p/d.gif", "p/e.bmp", "p/f.WEBP", "p/g.svg"]);
    let text = "![](a.png) ![](b.jpg) ![](c.jpeg) ![](d.gif) ![](e.bmp) ![](f.WEBP) ![](g.svg)\n";
    let (out, warnings) = run(&vault, "N.md", text);
    assert_eq!(out, "![](p/a.png) ![](p/b.jpg) ![](p/c.jpeg) ![](p/d.gif) ![](p/e.bmp) ![](p/f.WEBP) ![](p/g.svg)\n");
    assert!(warnings.is_empty(), "{warnings:?}");
}

// spec: DOCX-026
#[test]
fn docx_026_a_name_that_two_files_share_is_the_file_the_other_exports_pick() {
    let (_dir, vault) = vault_with("docx026-twice", &["Notes/A.md", "Notes/dup.png", "a/dup.png", "b/B.md"]);
    for (note, picked) in [("Notes/A.md", "Notes/dup.png"), ("b/B.md", "a/dup.png")] {
        let shown = vault.resolve_media("dup.png", Some(Path::new(note)));
        assert_eq!(shown, crate::vault::Shown::Vault(picked.into()), "what the other exports pick");
        let (out, warnings) = run(&vault, note, "![](dup.png)");
        assert_eq!(out, format!("![]({picked})"), "from {note}");
        assert!(warnings.is_empty(), "{warnings:?}");
    }
}

// spec: DOCX-026
#[test]
fn docx_026_code_comments_web_addresses_links_that_are_no_embed_and_img_tags_stay_as_written() {
    let (_dir, vault) = vault_with("docx026-untouched", &["N.md", "z/shot.png"]);
    let text = "`![](shot.png)` and [link](shot.png) and <img src=\"shot.png\"> and ![w](https://example.com/shot.png)\n\n```\n![](shot.png)\n```\n\n%%![](shot.png)%%\n\n[![x](https://example.com/b.png)](shot.png)\n";
    let (out, warnings) = run(&vault, "N.md", text);
    assert_eq!(out, text);
    assert!(warnings.is_empty(), "{warnings:?}");
}

// spec: DOCX-026
#[test]
fn docx_026_a_picture_that_is_not_in_the_vault_is_one_warning_for_each_target_in_both_syntaxes() {
    let (_dir, vault) = vault_with("docx026-missing", &["N.md"]);
    let text = "![[gone.png]] ![](gone.png) ![x](gone.png \"t\") ![[gone.png|200]]\n\n![](gone.webp) ![[other/gone.jpg]]\n";
    let (out, warnings) = run(&vault, "N.md", text);
    assert_eq!(out, text, "nothing to write");
    assert_eq!(warnings.len(), 3, "{warnings:?}");
    for name in ["gone.png", "gone.webp", "other/gone.jpg"] {
        assert_eq!(warnings.iter().filter(|w| w.contains(name) && w.contains("not found")).count(), 1, "{name}: {warnings:?}");
    }
}

// spec: DOCX-026
#[test]
fn docx_026_a_file_address_outside_the_vault_stays_out_and_is_a_warning() {
    let (_dir, vault) = vault_with("docx026-outside", &["N.md"]);
    let other = test_dir::TestDir::new("docx026-loose");
    std::fs::write(other.join("loose.png"), b"x").unwrap();
    let address = crate::media::testdata::file_address(&other.join("loose.png"));
    let text = format!("![]({address})\n\n![[{address}]]\n");
    let (out, warnings) = run(&vault, "N.md", &text);
    assert_eq!(out, text, "the address is not turned into a vault path");
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("outside the vault"), "{warnings:?}");
}

// spec: DOCX-026
#[test]
fn docx_026_a_wiki_embed_whose_path_a_link_cannot_hold_is_a_warning_and_the_markdown_way_is_written() {
    let (_dir, vault) = vault_with("docx026-unwritable", &["N.md", "a#b/p.png", "c[d]/q.png"]);
    let (out, warnings) = run(&vault, "N.md", "![[p.png]] ![[q.png|300]]\n\n![](p.png) ![](q.png)\n");
    assert_eq!(out, "![[p.png]] ![[q.png|300]]\n\n![](a%23b/p.png) ![](c%5Bd%5D/q.png)\n");
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    assert!(warnings.iter().any(|w| w.contains("a#b/p.png")) && warnings.iter().any(|w| w.contains("c[d]/q.png")), "{warnings:?}");
}

// spec: DOCX-026
#[test]
fn docx_026_a_note_a_pdf_a_sound_the_web_and_a_found_picture_give_no_warning() {
    let (_dir, vault) = vault_with("docx026-quiet", &["N.md", "Other.md", "d/doc.pdf", "d/s.mp3", "d/shot.png"]);
    let text = "![[Other]] ![[doc.pdf]] ![[s.mp3]] ![](doc.pdf) ![[gone.pdf]] ![](gone.mp3) ![](https://example.com/a.png) ![[shot.png]] ![](shot.png)\n";
    let (out, warnings) = run(&vault, "N.md", text);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(out, text.replace("![](shot.png)", "![](d/shot.png)"));
}

// spec: DOCX-026
#[test]
fn docx_026_the_front_matter_is_not_read() {
    let (_dir, vault) = vault_with("docx026-front", &["N.md", "z/shot.png"]);
    let text = "---\ncover: \"![](shot.png) ![](gone.png)\"\n---\n\n![](shot.png)\n";
    let (out, warnings) = run(&vault, "N.md", text);
    assert_eq!(out, "---\ncover: \"![](shot.png) ![](gone.png)\"\n---\n\n![](z/shot.png)\n");
    assert!(warnings.is_empty(), "{warnings:?}");
}

/// A square PNG or WebP file of `size` pixels in `dir`.
fn put_picture(dir: &Path, name: &str, size: u32, format: image::ImageFormat) {
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgba8(size, size).write_to(&mut bytes, format).unwrap();
    std::fs::write(dir.join(name), bytes.into_inner()).unwrap();
}

// spec: DOCX-026
#[test]
fn docx_026_a_markdown_picture_in_another_folder_is_in_the_word_file_and_a_missing_one_is_in_the_warnings() {
    let Some(pandoc) = crate::import::docx::locate("") else {
        eprintln!("skipping: pandoc is not installed here");
        return;
    };
    let dir = test_dir::TestDir::new("docx026-export");
    std::fs::create_dir_all(dir.join("z_media").join("shots")).unwrap();
    std::fs::create_dir_all(dir.join("Notes")).unwrap();
    put_picture(&dir.join("z_media").join("shots"), "boards.webp", 8, image::ImageFormat::WebP);
    put_picture(&dir.join("z_media").join("shots"), "shot.png", 6, image::ImageFormat::Png);
    let text = "# Boards\n\n![](boards.webp)\n\n![Shot](shot.png \"A shot\")\n\n![](missing.png)\n";
    std::fs::write(dir.join("Notes").join("Boards.md"), text).unwrap();
    let vault = Vault::open(&dir).unwrap();
    let job = Job::new(pandoc, &vault, Path::new("Notes/Boards.md"), text, None, false, true);
    assert!(job.warnings.iter().any(|w| w.contains("missing.png")), "{:?}", job.warnings);
    let bytes = export(&job, &AtomicBool::new(false)).unwrap();
    let files = crate::unpack::read_zip_files(&bytes).unwrap();
    let media: Vec<&String> = files.iter().map(|f| &f.0).filter(|n| n.starts_with("word/media/")).collect();
    assert_eq!(media.len(), 2, "both pictures are in the file: {:?}", files.iter().map(|f| &f.0).collect::<Vec<_>>());
    assert!(media.iter().all(|n| n.ends_with(".png")), "{media:?}");
}
