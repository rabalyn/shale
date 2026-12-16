//! DOCX-026: a Markdown picture is found like every other picture of the vault, and one that is not in the Word file is a warning.

use super::{is_picture, looks_like_address, vault_paths, PICTURE_TYPES};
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
fn docx_026_every_picture_type_is_written_png_jpg_gif_bmp_webp_tif_emf_wmf_and_svg() {
    let (_dir, vault) = vault_with("docx026-types", &["N.md", "p/a.png", "p/b.jpg", "p/c.jpeg", "p/d.gif", "p/e.bmp", "p/f.WEBP", "p/g.svg", "p/h.tif", "p/i.TIFF", "p/j.emf", "p/k.wmf"]);
    let text = "![](a.png) ![](b.jpg) ![](c.jpeg) ![](d.gif) ![](e.bmp) ![](f.WEBP) ![](g.svg) ![](h.tif) ![](i.TIFF) ![](j.emf) ![](k.wmf)\n";
    let (out, warnings) = run(&vault, "N.md", text);
    assert_eq!(out, "![](p/a.png) ![](p/b.jpg) ![](p/c.jpeg) ![](p/d.gif) ![](p/e.bmp) ![](p/f.WEBP) ![](p/g.svg) ![](p/h.tif) ![](p/i.TIFF) ![](p/j.emf) ![](p/k.wmf)\n");
    assert!(warnings.is_empty(), "{warnings:?}");
}

// spec: DOCX-026
#[test]
fn docx_026_the_picture_types_are_those_of_the_filters_list_and_webp() {
    let line = crate::docx_export::FILTER.lines().find(|l| l.starts_with("local PICTURES = {")).expect("the filter has its list of picture types");
    let inner = &line[line.find('{').unwrap() + 1..line.rfind('}').unwrap()];
    let mut filter: Vec<&str> = inner.split(',').map(|e| e.split('=').next().unwrap().trim()).filter(|e| !e.is_empty()).collect();
    filter.push("webp");
    filter.sort_unstable();
    let mut ours = PICTURE_TYPES.to_vec();
    ours.sort_unstable();
    assert_eq!(ours, filter);
    assert!(is_picture("A/b.TIF") && !is_picture("a.pdf") && !is_picture("png"));
}

// spec: DOCX-026
#[test]
fn docx_026_a_name_that_two_files_share_is_the_file_the_other_exports_pick() {
    let (_dir, vault) = vault_with("docx026-twice", &["Notes/A.md", "Notes/dup.png", "b/dup.png", "b/B.md", "C.md"]);
    // the nearest: the note's own folder, else the fewest parts, else the path as text ("Notes" before "b")
    for (note, picked) in [("Notes/A.md", "Notes/dup.png"), ("b/B.md", "b/dup.png"), ("C.md", "Notes/dup.png")] {
        let shown = vault.resolve_media("dup.png", Some(Path::new(note)));
        assert_eq!(shown, crate::vault::Shown::Vault(picked.into()), "what the other exports pick");
        let (out, warnings) = run(&vault, note, "![](dup.png)");
        assert_eq!(out, format!("![]({picked})"), "from {note}");
        assert!(warnings.is_empty(), "{warnings:?}");
    }
}

// spec: DOCX-026
#[test]
fn docx_026_code_comments_web_addresses_links_that_are_no_embed_stay_as_written() {
    let (_dir, vault) = vault_with("docx026-untouched", &["N.md", "z/shot.png"]);
    let text = "`![](shot.png)` and [link](shot.png) and ![w](https://example.com/shot.png)\n\n```\n![](shot.png)\n```\n\n%%![](shot.png)%%\n\n[![x](https://example.com/b.png)](shot.png)\n";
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
fn docx_026_a_missing_svg_or_tif_is_a_warning_in_both_syntaxes_but_a_formula_svg_is_not() {
    let (_dir, vault) = vault_with("docx026-missing-types", &["N.md", "a#b/f.svg"]);
    let text = "![[gone.svg]] ![](gone.svg) ![[gone.tif]] ![](gone.TIFF)\n";
    let (out, warnings) = run(&vault, "N.md", text);
    assert_eq!(out, text);
    assert_eq!(warnings.len(), 3, "{warnings:?}");
    // a formula SVG is math, whatever its path holds
    let (_, told) = vault_paths(&vault, Path::new("N.md"), "![[f.svg]]\n", &|t| (t == "f.svg").then(|| "x^2".to_string()));
    assert!(told.is_empty(), "{told:?}");
    let (_, told) = run(&vault, "N.md", "![[f.svg]]\n");
    assert_eq!(told.len(), 1, "an SVG that is no formula is a picture: {told:?}");
}

// spec: DOCX-026
#[test]
fn docx_026_a_path_that_starts_with_a_word_and_a_colon_is_taken_for_an_address() {
    for path in ["Project: X/p.png", "a:b.png", "Z9+.-:/p.png"] {
        assert!(looks_like_address(path), "{path}");
    }
    for path in ["p.png", "Project/x: y.png", "9a:b.png", ":a.png", "a b:c.png", "dir/a:b.png", ""] {
        assert!(!looks_like_address(path), "{path}");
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

// ---- DOCX-027: <img> tags ----

/// The vault of most tag tests: a note and a picture in another folder.
fn shots(tag: &str) -> (test_dir::TestDir, Vault) {
    vault_with(tag, &["N.md", "z_media/shots/shot.png", "my pics (2)/b.webp", "C# no (1)/\u{e4} 50%.png", "d/doc.pdf"])
}

// spec: DOCX-027
#[test]
fn docx_027_img_tags_are_found_with_any_src_but_not_in_code_or_comments() {
    let text = "<IMG SRC=\"a.png\" Alt=\"A\" WIDTH=\"3\"> <imgx src=\"b.png\"> <img alt=\"none\"> <img src=\"https://e.com/c.png\" width=\"4px\"> `<img src=\"d.png\">`\n\n```\n<img src=\"e.png\">\n```\n\n%%<img src=\"f.png\">%%\n\n<img src=\"g.png\"\n  width=\"3\">\n";
    let tags = crate::markdown::img_tags(text);
    let seen: Vec<(&str, Option<&str>, Option<u32>, bool)> = tags.iter().map(|t| (t.src.as_str(), t.alt.as_deref(), t.width, t.closed)).collect();
    assert_eq!(seen, vec![("a.png", Some("A"), Some(3), true), ("https://e.com/c.png", None, Some(4), true), ("", None, None, false)]);
    assert_eq!(&text[tags[0].range.clone()], "<IMG SRC=\"a.png\" Alt=\"A\" WIDTH=\"3\">");
}

// spec: DOCX-027
#[test]
fn docx_027_a_tag_in_a_line_is_a_markdown_picture_with_its_vault_path_alt_text_and_width() {
    let (_dir, vault) = shots("docx027-line");
    let (out, warnings) = run(&vault, "N.md", "Text <img src=\"shot.png\" alt=\"A *shot* | x\" width=\"300\"> more\n");
    assert_eq!(out, "Text ![A \\*shot\\* \\| x](z_media/shots/shot.png \"shale-size=300\") more\n");
    assert!(warnings.is_empty(), "{warnings:?}");
    let (out, _) = run(&vault, "N.md", "a <img src=\"shot.png\"> b <img src=\"shot.png\" width=\"50%\" alt=\"\"> c <img src=\"shot.png\" width=\"200px\" alt=\"x &amp; y &lt;z&gt;\"> d\n");
    assert_eq!(out, "a ![](z_media/shots/shot.png) b ![](z_media/shots/shot.png) c ![x \\& y \\<z\\>](z_media/shots/shot.png \"shale-size=200\") d\n");
}

// spec: DOCX-027
#[test]
fn docx_027_the_alt_text_is_safe_in_a_table_cell_and_a_bar_in_it_is_no_width() {
    let (_dir, vault) = shots("docx027-cell");
    let (out, _) = run(&vault, "N.md", "| a | b |\n| - | - |\n| <img src=\"shot.png\" alt=\"a|300\"> | x |\n");
    assert_eq!(out, "| a | b |\n| - | - |\n| ![a\\|300](z_media/shots/shot.png) | x |\n");
}

// spec: DOCX-027
#[test]
fn docx_027_a_tag_is_looked_up_like_a_picture_names_with_odd_characters_are_percent_encoded() {
    let (_dir, vault) = shots("docx027-odd");
    let text = "<img src=\"my%20pics%20(2)/b.webp\"> <img src=\"C%23%20no%20%281%29/%C3%A4%2050%25.png\"> <img src=\"b.webp\">\n";
    let (out, warnings) = run(&vault, "N.md", text);
    let (a, b) = ("my%20pics%20%282%29/b.webp", "C%23%20no%20%281%29/%C3%A4%2050%25.png");
    assert_eq!(out, format!("![]({a}) ![]({b}) ![]({a})\n"));
    assert!(warnings.is_empty(), "{warnings:?}");
}

// spec: DOCX-027
#[test]
fn docx_027_a_tag_alone_on_its_line_ends_its_block_so_the_text_below_stays() {
    let (_dir, vault) = shots("docx027-alone");
    let (out, _) = run(&vault, "N.md", "<img src=\"shot.png\">\nthe text right below\n\nnext\n");
    assert_eq!(out, "\n\n![](z_media/shots/shot.png)\n\n\nthe text right below\n\nnext\n");
    let (out, _) = run(&vault, "N.md", "<p align=\"center\">\n<img src=\"shot.png\" width=\"300\">\n</p>\n\nafter\n");
    assert_eq!(out, "<p align=\"center\">\n\n\n![](z_media/shots/shot.png \"shale-size=300\")\n\n\n</p>\n\nafter\n");
}

// spec: DOCX-027
#[test]
fn docx_027_a_tag_in_pre_or_in_code_and_a_tag_without_src_stay_as_written() {
    let (_dir, vault) = shots("docx027-untouched");
    let text = "`<img src=\"gone.png\">`\n\n```\n<img src=\"gone.png\">\n```\n\n%%<img src=\"gone.png\">%%\n\n<img alt=\"no src\">\n\n<pre>\n<img src=\"gone.png\">\n</pre>\n\n---\n";
    let (out, warnings) = run(&vault, "N.md", text);
    assert_eq!(out, text);
    assert!(warnings.is_empty(), "{warnings:?}");
    let text = "---\ncover: '<img src=\"gone.png\">'\n---\n\ntext\n";
    assert_eq!(run(&vault, "N.md", text), (text.to_string(), vec![]));
}

// spec: DOCX-027
#[test]
fn docx_027_a_missing_tag_is_its_words_and_one_warning_for_each_target_also_with_the_other_syntaxes() {
    let (_dir, vault) = shots("docx027-missing");
    let text = "a <img src=\"gone.png\" alt=\"Gone\"> b <img src=\"gone.png\"> c <img src=\"other/gone2.tif\">\n\n![](gone.png) ![[gone.png]]\n";
    let (out, warnings) = run(&vault, "N.md", text);
    assert_eq!(out, "a ![Gone]() b ![gone\\.png]() c ![gone2\\.tif]()\n\n![](gone.png) ![[gone.png]]\n");
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    assert!(warnings.iter().any(|w| w.contains("“gone.png”") && w.contains("not found")) && warnings.iter().any(|w| w.contains("other/gone2.tif")), "{warnings:?}");
}

// spec: DOCX-027
#[test]
fn docx_027_a_tag_of_a_file_outside_the_vault_is_its_words_and_a_warning_and_nothing_is_read() {
    let (_dir, vault) = shots("docx027-outside");
    let other = test_dir::TestDir::new("docx027-loose");
    std::fs::write(other.join("loose.png"), b"x").unwrap();
    let address = crate::media::testdata::file_address(&other.join("loose.png"));
    let (out, warnings) = run(&vault, "N.md", &format!("<img src=\"{address}\" alt=\"Loose\">\n"));
    assert_eq!(out, "\n\n![Loose]()\n\n\n");
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("outside the vault"), "{warnings:?}");
    assert!(!out.contains("file:"), "the address is gone from the text");
}

// spec: DOCX-027
#[test]
fn docx_027_a_tag_of_a_file_that_is_no_picture_type_is_its_words_and_a_warning() {
    let (_dir, vault) = shots("docx027-notpicture");
    let (out, warnings) = run(&vault, "N.md", "<img src=\"d/doc.pdf\" alt=\"The doc\"> <img src=\"x.avif\">\n");
    assert_eq!(out, "The doc x\\.avif\n");
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    assert!(warnings.iter().all(|w| w.contains("not a picture type")), "{warnings:?}");
}

// spec: DOCX-027
#[test]
fn docx_027_a_web_tag_is_a_link_that_nothing_fetches_and_inside_a_link_only_its_words() {
    let (_dir, vault) = shots("docx027-web");
    let text = "Logo <img src=\"https://example.com/a_b.png\" alt=\"The Logo\"> and <img src=\"//cdn.example.com/c.png\"> and <img src=\"HTTP://Example.com/(x) y.png\" alt=\"\">\n";
    let (out, warnings) = run(&vault, "N.md", text);
    assert_eq!(out, "Logo [The Logo](https://example.com/a_b.png) and [\\/\\/cdn\\.example\\.com\\/c\\.png](//cdn.example.com/c.png) and [HTTP\\:\\/\\/Example\\.com\\/\\(x\\) y\\.png](HTTP://Example.com/%28x%29%20y.png)\n");
    assert!(warnings.is_empty(), "{warnings:?}");
    let nested = "[<img src=\"https://example.com/a.png\" alt=\"Logo\">](https://shale.example)\n\n<a href=\"https://x.example\"><img src=\"https://example.com/a.png\"></a>\n";
    let (out, _) = run(&vault, "N.md", nested);
    assert_eq!(out, "[Logo](https://shale.example)\n\n<a href=\"https://x.example\">https\\:\\/\\/example\\.com\\/a\\.png</a>\n");
}

// spec: DOCX-027
#[test]
fn docx_027_a_data_address_is_only_its_alt_text_with_one_warning_that_does_not_hold_the_data() {
    let (_dir, vault) = shots("docx027-data");
    let (out, warnings) = run(&vault, "N.md", "a <img src=\"data:image/png;base64,AAAAQQQQ\" alt=\"Inline\"> b <img src=\"DATA:image/gif;base64,ZZZZ\"> c\n");
    assert_eq!(out, "a Inline b  c\n");
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("data:") && !warnings[0].contains("AAAA") && !warnings[0].contains("ZZZZ"), "{warnings:?}");
}

// spec: DOCX-027
#[test]
fn docx_027_a_tag_in_a_list_that_starts_a_block_and_a_tag_over_several_lines_are_warnings() {
    let (_dir, vault) = shots("docx027-warn");
    let (out, warnings) = run(&vault, "N.md", "- <div><img src=\"shot.png\"></div>\n");
    assert_eq!(out, "- <div>![](z_media/shots/shot.png)</div>\n");
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("list or a quote"), "{warnings:?}");
    let text = "<img src=\"shot.png\"\n     width=\"300\">\ntext\n";
    let (out, warnings) = run(&vault, "N.md", text);
    assert_eq!(out, text);
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("several lines"), "{warnings:?}");
}

// spec: DOCX-027, SYNC-099
#[test]
fn docx_027_a_tag_of_a_picture_that_is_an_lfs_pointer_is_left_out_with_the_warning_of_sync_099() {
    let (dir, _) = shots("docx027-lfs");
    std::fs::write(dir.join("photo.png"), crate::git::lfs::test_pointer(3_000_000)).unwrap();
    let vault = Vault::open(&dir).unwrap();
    let job = Job::new(std::path::PathBuf::from("pandoc"), &vault, Path::new("N.md"), "Before\n\n<img src=\"photo.png\" alt=\"P\">\nbelow\n", None, false, true);
    assert!(job.text.contains("*“photo.png” is not downloaded (3 MB): download it in Shale first; it is left out*"), "{}", job.text);
    assert!(!job.text.contains("<img") && !job.text.contains("oid sha256"), "{}", job.text);
    assert_eq!(job.warnings.len(), 1, "{:?}", job.warnings);
}

// spec: DOCX-027
#[test]
fn docx_027_a_tag_with_a_width_in_another_folder_is_in_the_word_file_with_the_text_below_it() {
    let Some(pandoc) = crate::import::docx::locate("") else {
        eprintln!("skipping: pandoc is not installed here");
        return;
    };
    let dir = test_dir::TestDir::new("docx027-export");
    std::fs::create_dir_all(dir.join("z_media").join("shots")).unwrap();
    std::fs::create_dir_all(dir.join("Notes")).unwrap();
    put_picture(&dir.join("z_media").join("shots"), "boards.webp", 8, image::ImageFormat::WebP);
    put_picture(&dir.join("z_media").join("shots"), "shot.png", 6, image::ImageFormat::Png);
    let text = "# Boards\n\n<img src=\"boards.webp\" alt=\"The boards\" width=\"300\">\nthe text right below the picture\n\n<p align=\"center\">\n<img src=\"shot.png\">\n</p>\n\nlast line\n\n<img src=\"missing.png\" alt=\"Gone\">\nafter missing\n";
    std::fs::write(dir.join("Notes").join("Boards.md"), text).unwrap();
    let vault = Vault::open(&dir).unwrap();
    let job = Job::new(pandoc, &vault, Path::new("Notes/Boards.md"), text, None, false, true);
    assert!(job.warnings.iter().any(|w| w.contains("missing.png")), "{:?}", job.warnings);
    let bytes = export(&job, &AtomicBool::new(false)).unwrap();
    let files = crate::unpack::read_zip_files(&bytes).unwrap();
    let media: Vec<&String> = files.iter().map(|f| &f.0).filter(|n| n.starts_with("word/media/")).collect();
    assert_eq!(media.len(), 2, "both pictures are in the file: {:?}", files.iter().map(|f| &f.0).collect::<Vec<_>>());
    let document = files.iter().find(|(n, _)| n == "word/document.xml").map(|f| String::from_utf8_lossy(&f.1).into_owned()).unwrap();
    for words in ["the text right below the picture", "last line", "after missing", "Gone"] {
        assert!(document.contains(words), "{words:?} is in the file");
    }
    assert!(!document.contains("shale-size"), "the title that carries the width is gone");
    assert!(!document.contains("<img"), "no tag is left");
}
