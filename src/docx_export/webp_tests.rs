//! DOCX-025: a WebP picture is a PNG in the Word file.

use super::as_png;
use crate::docx_export::{export, Job, TIMEOUT};
use crate::work_dir::WorkDir;
use std::path::Path;
use std::sync::atomic::AtomicBool;

/// A WebP file of `size` pixels square in `dir`.
fn put_webp(dir: &Path, name: &str, size: u32) {
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgba8(size, size).write_to(&mut bytes, image::ImageFormat::WebP).unwrap();
    std::fs::write(dir.join(name), bytes.into_inner()).unwrap();
}

const PNG: [u8; 4] = [0x89, b'P', b'N', b'G'];

// spec: DOCX-025
#[test]
fn docx_025_each_webp_embed_of_the_vault_is_written_as_the_name_of_a_png_of_the_work_folder() {
    let dir = test_dir::TestDir::new("docxwebp-text");
    let root = dir.join("vault");
    std::fs::create_dir_all(root.join("media")).unwrap();
    put_webp(&root.join("media"), "a.webp", 4);
    put_webp(&root, "b.WEBP", 6);
    std::fs::write(dir.join("outside.webp"), b"not for the document").unwrap();
    let work = WorkDir::new().unwrap();
    let text = "![[media/a.webp|alt|200]]\n\n![[b.WEBP]] and ![[media/a.webp]]\n\n![md](b.WEBP)\n\n![[missing.webp]] ![[../outside.webp]] ![[other.png]]\n";
    let out = as_png(text, &root, &work, "", &Default::default());
    let names: Vec<String> = std::fs::read_dir(work.path()).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("shale-webp-")).collect();
    assert_eq!(names.len(), 2, "one PNG for each file, however often it is embedded: {names:?}");
    for n in &names {
        assert!(n.ends_with(".png") && std::fs::read(work.path().join(n)).unwrap().starts_with(&PNG), "{n} is a PNG");
    }
    assert!(!out.contains("a.webp") && !out.contains("b.WEBP"), "{out}");
    assert!(out.contains("|alt|200]]"), "the size stays: {out}");
    assert!(out.contains("![[missing.webp]] ![[../outside.webp]] ![[other.png]]"), "what is not a picture of the vault stays: {out}");
    // the same file is the same name, a second file another
    let first = out.lines().next().unwrap();
    assert!(out.lines().nth(2).unwrap().ends_with(&format!("![[{}]]", &first[3..first.find('|').unwrap()])), "{out}");
}

// spec: DOCX-025
#[test]
fn docx_025_a_note_with_a_webp_picture_exports_to_a_word_file_with_a_png_media_part() {
    let Some(pandoc) = crate::import::docx::locate("") else {
        eprintln!("skipping: pandoc is not installed here");
        return;
    };
    let dir = test_dir::TestDir::new("docxwebp-export");
    put_webp(&dir, "picture.webp", 8);
    let job = Job {
        pandoc,
        root: dir.to_path_buf(),
        text: "Before\n\n![[picture.webp]]\n\nAfter\n".into(),
        look: Default::default(),
        original: None,
        toc: false,
        timeout: TIMEOUT,
        thesis: None,
        warnings: vec![],
        web_images: false,
        web_warnings: Default::default(),
        refused: None,
        note: String::new(),
    };
    let bytes = export(&job, &AtomicBool::new(false)).unwrap();
    let files = crate::unpack::read_zip_files(&bytes).unwrap();
    let media: Vec<&(String, Vec<u8>)> = files.iter().filter(|(n, _)| n.starts_with("word/media/")).collect();
    assert_eq!(media.len(), 1, "the picture is in the file: {:?}", files.iter().map(|f| &f.0).collect::<Vec<_>>());
    assert!(media[0].0.ends_with(".png") && media[0].1.starts_with(&PNG), "{}", media[0].0);
    let document = files.iter().find(|(n, _)| n == "word/document.xml").map(|f| String::from_utf8_lossy(&f.1).into_owned()).unwrap();
    assert!(!document.contains("picture.webp"), "not the file name in italics");
}

// spec: DOCX-025
#[test]
fn docx_025_a_webp_in_another_folder_is_found_by_its_bare_name_like_any_picture_of_the_note() {
    let Some(pandoc) = crate::import::docx::locate("") else {
        eprintln!("skipping: pandoc is not installed here");
        return;
    };
    let dir = test_dir::TestDir::new("docxwebp-byname");
    std::fs::create_dir_all(dir.join("z_media").join("shots")).unwrap();
    std::fs::create_dir_all(dir.join("Notes")).unwrap();
    put_webp(&dir.join("z_media").join("shots"), "boards.webp", 8);
    let text = "# Boards\n\n![[boards.webp]]\n";
    std::fs::write(dir.join("Notes").join("Boards.md"), text).unwrap();
    let vault = crate::vault::Vault::open(&dir).unwrap();
    let job = Job::new(pandoc, &vault, Path::new("Notes/Boards.md"), text, None, false, true);
    assert!(job.text.contains("z_media/shots/boards.webp"), "the name is resolved to its vault path: {}", job.text);
    let bytes = export(&job, &AtomicBool::new(false)).unwrap();
    let files = crate::unpack::read_zip_files(&bytes).unwrap();
    let media: Vec<&(String, Vec<u8>)> = files.iter().filter(|(n, _)| n.starts_with("word/media/")).collect();
    assert_eq!(media.len(), 1, "{:?}", files.iter().map(|f| &f.0).collect::<Vec<_>>());
    assert!(media[0].0.ends_with(".png") && media[0].1.starts_with(&PNG));
}

// spec: DOCX-026
#[test]
fn docx_026_a_percent_encoded_markdown_target_becomes_a_png_and_the_angle_brackets_go() {
    let dir = test_dir::TestDir::new("docxwebp-encoded");
    let root = dir.join("vault");
    std::fs::create_dir_all(root.join("my pics")).unwrap();
    put_webp(&root.join("my pics"), "\u{e4} 50%.webp", 4);
    let work = WorkDir::new().unwrap();
    let text = "![a](my%20pics/%C3%A4%2050%25.webp \"T\") ![b](<my%20pics/%C3%A4%2050%25.webp>) ![c](<my%20pics/gone.webp>)\n";
    let out = as_png(text, &root, &work, "", &Default::default());
    // the links are read from the end, so the missing file of the last one has taken the number 0
    assert_eq!(out, "![a](shale-webp-1.png \"T\") ![b](shale-webp-1.png) ![c](<my%20pics/gone.webp>)\n");
    assert!(std::fs::read(work.path().join("shale-webp-1.png")).unwrap().starts_with(&PNG));
}

// spec: DOCX-026
#[test]
fn docx_026_a_webp_of_the_vault_that_cannot_be_converted_is_a_warning_once_and_stays_as_written() {
    let dir = test_dir::TestDir::new("docxwebp-broken");
    let root = dir.join("vault");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("broken.webp"), b"not a picture").unwrap();
    let work = WorkDir::new().unwrap();
    let told: std::sync::Arc<std::sync::Mutex<Vec<String>>> = Default::default();
    let text = "![[broken.webp]] and ![](broken.webp) and ![[missing.webp]]\n";
    let out = as_png(text, &root, &work, "Notes/A.md", &told);
    assert_eq!(out, text);
    let told = told.lock().unwrap();
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].starts_with("Notes/A.md: ") && told[0].contains("broken.webp"), "{told:?}");
}

// spec: DOCX-027
#[test]
fn docx_027_the_title_with_the_width_of_a_tag_stays_when_its_webp_becomes_a_png() {
    let dir = test_dir::TestDir::new("docxwebp-title");
    let root = dir.join("vault");
    std::fs::create_dir_all(root.join("z")).unwrap();
    put_webp(&root.join("z"), "x.webp", 4);
    let work = WorkDir::new().unwrap();
    let out = as_png("![alt](z/x.webp \"shale-size=300\")\n", &root, &work, "", &Default::default());
    assert_eq!(out, "![alt](shale-webp-0.png \"shale-size=300\")\n");
}
