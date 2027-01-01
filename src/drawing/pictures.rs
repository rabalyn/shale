//! Pictures in drawings (Excalidraw `image` elements). The element names a `fileId`; the picture
//! itself comes from
//! - the `## Embedded Files` section of an Obsidian plugin drawing (`fileId: [[picture.png]]`,
//!   resolved like a link from the drawing; read into `Scene::embedded`), or
//! - the scene's `files` map (`dataURL: "data:image/png;base64,…"`), as excalidraw.com saves them.
//!
//! Only raster formats the `image` crate reads are shown; SVG, PDF, markdown, formulas and web
//! addresses stay a dashed box, as does a picture that can't be found.

use crate::drawing::Scene;
use crate::vault::Vault;
use eframe::egui;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Textures of a scene's pictures, by `fileId` (what the painter needs).
pub type Pictures = HashMap<String, egui::TextureId>;

/// Where one picture comes from.
pub(super) enum Source {
    File(PathBuf),
    /// a `dataURL` of the scene's `files`
    Data(String),
}

/// The `fileId` of every picture the scene uses, with its source.
pub(super) fn sources(scene: &Scene, vault: &Vault, resolve: impl Fn(&str) -> crate::vault::Shown) -> Vec<(String, Source)> {
    let mut out: Vec<(String, Source)> = Vec::new();
    let used: Vec<&str> = scene.live().filter(|e| e.kind == "image").filter_map(|e| e.extra.get("fileId").and_then(|v| v.as_str())).collect();
    for id in used {
        if out.iter().any(|(k, _)| k == id) {
            continue;
        }
        let file = scene.embedded.iter().find(|(k, _)| k == id).and_then(|(_, target)| resolve(target).file(vault)).filter(|(p, _)| crate::media::is_image(p));
        if let Some((_, abs)) = file {
            out.push((id.to_string(), Source::File(abs)));
        } else if let Some(url) = scene.files.get(id).and_then(|f| f.get("dataURL")).and_then(|v| v.as_str()) {
            out.push((id.to_string(), Source::Data(url.to_string())));
        }
    }
    out
}

/// Textures for the scene's pictures (loaded once, then kept by egui).
pub fn textures(ctx: &egui::Context, scene: &Scene, vault: &Vault, rel: &Path) -> Pictures {
    let mut out = Pictures::new();
    for (id, src) in sources(scene, vault, |t| vault.look_media(ctx, t, Some(rel))) {
        let tex = match src {
            Source::File(abs) => crate::media::texture(ctx, &abs),
            Source::Data(url) => {
                // the file id is the picture's content hash in Excalidraw, so it is a fine cache key
                let key = egui::Id::unique(("shale-drawing-picture", id.clone(), url.len()));
                if let Some(cached) = ctx.data(|d| d.get_temp::<Option<egui::TextureHandle>>(key)) {
                    cached
                } else {
                    let loaded = decode_data_url(&url).and_then(|b| crate::limits::decode_image(&b)).map(|img| {
                        let img = if img.width() > 2048 || img.height() > 2048 { img.thumbnail(2048, 2048) } else { img };
                        let rgba = img.to_rgba8();
                        let color = egui::ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw());
                        crate::limits::load_texture(ctx, format!("drawing-picture-{id}"), color, egui::TextureOptions::LINEAR)
                    });
                    ctx.data_mut(|d| d.insert_temp(key, loaded.clone()));
                    loaded
                }
            }
        };
        if let Some(t) = tex {
            out.insert(id, t.id());
        }
    }
    out
}

/// The scene's pictures as images (for PDF export), by `fileId`.
pub fn images(scene: &Scene, vault: &Vault, rel: &Path) -> HashMap<String, image::RgbaImage> {
    images_where(scene, vault, rel, &|_| true)
}

/// [`images`] for an export that holds files back (SITE-108): `allow` is asked for every file a picture names, before it is opened; a file it
/// refuses is left out like one that is not there (its picture is the dashed box), and a picture stored in the drawing itself (`dataURL`) stays.
pub fn images_where(scene: &Scene, vault: &Vault, rel: &Path, allow: &dyn Fn(&crate::vault::Shown) -> bool) -> HashMap<String, image::RgbaImage> {
    let resolve = |t: &str| {
        let shown = vault.resolve_media(t, Some(rel));
        if allow(&shown) {
            shown
        } else {
            crate::vault::Shown::Nothing
        }
    };
    sources(scene, vault, resolve)
        .into_iter()
        .filter_map(|(id, src)| {
            let img = match src {
                Source::File(abs) => crate::limits::open_image(&abs)?,
                Source::Data(url) => crate::limits::decode_image(&decode_data_url(&url)?)?,
            };
            Some((id, img.to_rgba8()))
        })
        .collect()
}

/// The bytes of a `data:<type>;base64,<data>` address (raster pictures only).
pub(super) fn decode_data_url(url: &str) -> Option<Vec<u8>> {
    let (head, data) = url.strip_prefix("data:")?.split_once(',')?;
    if !head.ends_with(";base64") || head.contains("svg") || data.len() > crate::limits::MAX_DECODED_BYTES {
        return None;
    }
    base64_decode(data)
}

fn base64_decode(s: &str) -> Option<Vec<u8>> {
    let val = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        } as u32)
    };
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in s.bytes().filter(|c| !c.is_ascii_whitespace() && *c != b'=') {
        acc = (acc << 6) | val(c)?;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// Where the body of `## Embedded Files` is in the text of a plugin drawing (byte offsets).
fn embedded_section(text: &str) -> Option<std::ops::Range<usize>> {
    // after the texts (one may hold the same lines), the last heading: the one the plugin writes
    let after = crate::drawing::excalidraw_md::after_texts(text);
    let from = text[..after.start].char_indices().next_back().map_or(0, |(i, _)| i);
    let found = ["\n## Embedded Files\n", "\n# Embedded Files\n"].iter().filter_map(|h| text[from..after.end].rfind(h).map(|i| from + i + h.len()));
    let start = found.max()?;
    let body = &text[start..];
    let end = [body.find("\n#"), body.find("\n%%")].into_iter().flatten().min().unwrap_or(body.len());
    Some(start..start + end)
}

/// The `## Embedded Files` section of a plugin drawing: (fileId, link target) per picture.
pub fn embedded_files(text: &str) -> Vec<(String, String)> {
    let Some(section) = embedded_section(text) else { return vec![] };
    text[section]
        .lines()
        .filter_map(|line| {
            let (id, rest) = line.split_once(": ")?;
            let link = crate::markdown::find_links(rest).into_iter().next()?;
            (!link.target.is_empty()).then(|| (id.trim().to_string(), link.target))
        })
        .collect()
}

/// The text of a plugin drawing with the entries of `## Embedded Files` whose target is in `done`
/// pointing at the copy in the vault (MEDIA-031): only the target changes, so the file keeps its
/// format, its drawing data (compressed or not) and every other part. None when no entry matches.
pub fn relink_embedded(text: &str, done: &[(String, PathBuf)]) -> Option<String> {
    with_section(text, |section| crate::media::copy_in::relink(section, done).map(|r| r.text))
}

/// `text` with the body of `## Embedded Files` replaced by what `change` makes of it (given and answered with `\n` line ends). Only that
/// body is written anew, so the file keeps its format, its drawing data, its line ends and every other part. None without the section, or
/// when `change` answers None.
fn with_section(text: &str, change: impl FnOnce(&str) -> Option<String>) -> Option<String> {
    let ends = crate::drawing::excalidraw_md::Ends::new(text);
    let section = embedded_section(&ends.lf)?;
    let new = change(&ends.lf[section.clone()])?;
    let changed = ends.rewritten(section.clone(), &new);
    Some(format!("{}{changed}{}", ends.kept(0..section.start), ends.kept(section.end..ends.lf.len())))
}

/// The entries of the body of `## Embedded Files` whose value is a wiki link itself (DRAW-016): where that link is in `section` and its
/// target as written. A web address, a formula (also one that holds `[[`) and the other forms of the plugin are none.
fn wiki_entries(section: &str) -> Vec<(std::ops::Range<usize>, String)> {
    let mut out = Vec::new();
    let mut end = 0;
    for line in section.split_inclusive('\n') {
        end += line.len();
        let Some((_, rest)) = line.split_once(": ") else { continue };
        let value = rest.trim_start();
        let Some(link) = crate::markdown::find_links(value).into_iter().next() else { continue };
        if value.starts_with("[[") && link.range.start == 0 && !link.target.is_empty() {
            let at = end - value.len();
            out.push((at..at + link.range.end, crate::markdown::written_target(value, &link)));
        }
    }
    out
}

/// The targets, as written, of the entries of a plugin drawing that are wiki links (DRAW-016).
pub(super) fn entry_targets(text: &str) -> Vec<String> {
    let lf = text.replace("\r\n", "\n");
    let Some(section) = embedded_section(&lf) else { return vec![] };
    wiki_entries(&lf[section]).into_iter().map(|(_, target)| target).collect()
}

/// A plugin drawing with `edit` applied to the link of each entry that is a wiki link (DRAW-017); None when none changes.
pub(super) fn rewrite_entries(text: &str, edit: &dyn Fn(&str) -> String) -> Option<String> {
    with_section(text, |section| {
        let mut out = section.to_string();
        for (link, _) in wiki_entries(section).into_iter().rev() {
            let new = edit(&section[link.clone()]);
            out.replace_range(link, &new);
        }
        (out != section).then_some(out)
    })
}

/// The targets of the pictures of a drawing that are outside the vault (MEDIA-031): each once, in
/// the order of the entries; one that a file of the vault answers to is not one (MEDIA-014).
pub fn outside_targets(scene: &Scene, vault: &Vault, rel: &Path) -> Vec<String> {
    vault.outside_among(scene.embedded.iter().map(|(_, t)| t.as_str()), rel)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 2×1 PNG: one red, one blue pixel.
    pub(crate) fn tiny_png() -> Vec<u8> {
        let img = image::RgbaImage::from_fn(2, 1, |x, _| if x == 0 { image::Rgba([255, 0, 0, 255]) } else { image::Rgba([0, 0, 255, 255]) });
        let mut bytes = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png).unwrap();
        bytes
    }

    fn base64(b: &[u8]) -> String {
        const K: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut s = String::new();
        for c in b.chunks(3) {
            let n = c.iter().enumerate().fold(0u32, |n, (i, x)| n | (*x as u32) << (16 - 8 * i));
            for i in 0..4 {
                s.push(if i <= c.len() { K[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
            }
        }
        s
    }

    // spec: DRAW-018
    #[test]
    fn data_urls_and_the_embedded_files_section() {
        let png = tiny_png();
        assert_eq!(decode_data_url(&format!("data:image/png;base64,{}", base64(&png))), Some(png.clone()));
        for odd in [&b"a"[..], b"ab", b"abc", b"abcd"] {
            assert_eq!(base64_decode(&base64(odd)).as_deref(), Some(odd));
        }
        assert_eq!(decode_data_url("data:image/svg+xml;base64,PHN2Zz4="), None, "SVG is not shown");
        assert_eq!(decode_data_url("https://example.org/a.png"), None);
        let file = "x\n## Embedded Files\nabc123: [[z_media/photo.png]]\n\ndef456: [[Plan.pdf|100%]]\n\nurl1: https://example.org/a.png\n\n%%\n## Drawing\n";
        assert_eq!(embedded_files(file), vec![("abc123".to_string(), "z_media/photo.png".to_string()), ("def456".into(), "Plan.pdf".into())]);
        assert!(embedded_files("no section").is_empty());
    }

    // spec: DRAW-018
    #[test]
    fn pictures_are_found_in_the_vault_or_the_scene() {
        let d = test_dir::TestDir::new("pictures");
        crate::userguide::write_demo_vault(&d).unwrap();
        std::fs::write(d.join("z_media/dot.png"), tiny_png()).unwrap();
        let v = Vault::open(&d).unwrap();
        let mut scene = Scene::parse(&format!(
            r#"{{"type":"excalidraw","version":2,"elements":[
                {{"id":"a","type":"image","x":0,"y":0,"width":20,"height":10,"fileId":"f1"}},
                {{"id":"b","type":"image","x":30,"y":0,"width":20,"height":10,"fileId":"f2"}},
                {{"id":"c","type":"image","x":60,"y":0,"width":20,"height":10,"fileId":"gone"}}],
              "files":{{"f2":{{"mimeType":"image/png","id":"f2","dataURL":"data:image/png;base64,{}"}}}}}}"#,
            base64(&tiny_png())
        ))
        .unwrap();
        scene.embedded = vec![("f1".into(), "dot.png".into()), ("gone".into(), "missing.png".into())];
        let imgs = images(&scene, &v, Path::new("Sketch.excalidraw"));
        assert_eq!(imgs.len(), 2, "f1 from the vault, f2 from the data URL; the missing one is left out");
        assert_eq!(imgs["f1"].get_pixel(1, 0).0, [0, 0, 255, 255]);
        assert_eq!(imgs["f2"].get_pixel(0, 0).0, [255, 0, 0, 255]);
        let ctx = egui::Context::default();
        // the file's picture is looked up and decoded on a worker (MEDIA-024); the data URL's is made at once
        let mut tex = textures(&ctx, &scene, &v, Path::new("Sketch.excalidraw"));
        for _ in 0..500 {
            if tex.len() == 2 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
            tex = textures(&ctx, &scene, &v, Path::new("Sketch.excalidraw"));
        }
        assert!(tex.contains_key("f1") && tex.contains_key("f2") && !tex.contains_key("gone"));
        // painted as a picture where there is one, as a dashed box where there is none
        let painter = egui::Painter::new(ctx.clone(), egui::LayerId::background(), egui::Rect::EVERYTHING);
        let view = crate::drawing::View { origin: egui::Pos2::ZERO, offset: egui::Vec2::ZERO, zoom: 1.0 };
        let shapes = |id: &str| {
            let mut out = Vec::new();
            crate::drawing::paint_element(&painter, scene.elements.iter().find(|e| e.id == id).unwrap(), &view, false, &tex, None, &mut out);
            out
        };
        assert!(matches!(shapes("a").as_slice(), [egui::Shape::Mesh(m)] if m.texture_id == tex["f1"]));
        assert!(!shapes("c").iter().any(|s| matches!(s, egui::Shape::Mesh(_))));
        // a plugin drawing reads its `## Embedded Files`
        let file = crate::drawing::excalidraw_md::new_file(&scene).replace("\n%%\n## Drawing", "\n## Embedded Files\nf1: [[dot.png]]\n\n%%\n## Drawing");
        assert_eq!(crate::drawing::excalidraw_md::read(&file).unwrap().embedded, vec![("f1".to_string(), "dot.png".to_string())]);
    }

    // spec: DRAW-018, MEDIA-016
    #[test]
    fn a_picture_of_a_drawing_can_be_outside_the_vault() {
        let d = test_dir::TestDir::new("pictures-outside");
        std::fs::create_dir_all(d.join("vault")).unwrap();
        std::fs::create_dir_all(d.join("Pics")).unwrap();
        std::fs::write(d.join("Pics/dot.png"), tiny_png()).unwrap();
        std::fs::write(d.join("Pics/note.txt"), b"x").unwrap();
        let mut v = Vault::open(&d.join("vault")).unwrap();
        v.set_libraries(&[crate::media::outside::Library { name: "Pics".into(), path: d.join("Pics") }]);
        let mut scene = Scene::parse(
            r#"{"type":"excalidraw","version":2,"elements":[
                {"id":"a","type":"image","x":0,"y":0,"width":20,"height":10,"fileId":"f1"},
                {"id":"b","type":"image","x":30,"y":0,"width":20,"height":10,"fileId":"f2"},
                {"id":"c","type":"image","x":60,"y":0,"width":20,"height":10,"fileId":"f3"}]}"#,
        )
        .unwrap();
        scene.embedded = vec![("f1".into(), "@Pics/dot.png".into()), ("f2".into(), crate::media::testdata::file_address(&d.join("Pics/dot.png"))), ("f3".into(), "@Pics/note.txt".into())];
        let imgs = images(&scene, &v, Path::new("Sketch.excalidraw"));
        assert_eq!(imgs.len(), 2, "the library link and the file address; the text file is no picture");
        assert_eq!(imgs["f1"].get_pixel(0, 0).0, [255, 0, 0, 255]);
    }

    // spec: MEDIA-031
    #[test]
    fn the_entries_of_embedded_files_are_pointed_at_their_copies_and_nothing_else_changes() {
        let file = "---\n\n# Excalidraw Data\n\n## Text Elements\n%%\n## Embedded Files\nabc123: [[@Pics/a.png]]\n\ndef456: [[@Pics/a.png|50]]\n\nghi789: [[inside.png]]\n\nurl: https://example.org/a.png\n\n%%\n## Drawing\n```json\n{\"@Pics/a.png\": 1}\n```\n%%";
        let done = [("@Pics/a.png".to_string(), PathBuf::from("z_media/2026/11/261123_a.png"))];
        let want = file.replace("[[@Pics/a.png]]", "[[z_media/2026/11/261123_a.png]]").replace("[[@Pics/a.png|50]]", "[[z_media/2026/11/261123_a.png|50]]");
        assert_eq!(relink_embedded(file, &done).as_deref(), Some(want.as_str()), "the drawing data and the other entries stay");
        assert_eq!(relink_embedded(file, &[("@Pics/b.png".into(), PathBuf::from("z_media/b.png"))]), None);
        assert_eq!(relink_embedded("no section", &done), None);
        assert_eq!(relink_embedded(&file.replace('\n', "\r\n"), &done).as_deref(), Some(want.replace('\n', "\r\n").as_str()), "a Windows file keeps its line ends");
        // a plain `.excalidraw` has no entries, so the open drawing takes nothing
        let mut doc = crate::drawing::DrawingDoc::new(PathBuf::from("S.excalidraw"), r#"{"type":"excalidraw","version":2,"elements":[]}"#);
        assert!(!doc.relink_pictures(&done) && !doc.dirty);
    }

    // spec: MEDIA-031
    #[test]
    fn the_outside_pictures_of_a_drawing_are_listed_once_and_those_of_the_vault_are_not() {
        let d = test_dir::TestDir::new("pictures-targets");
        std::fs::create_dir_all(d.join("vault")).unwrap();
        std::fs::write(d.join("vault/dot.png"), tiny_png()).unwrap();
        let v = Vault::open(&d.join("vault")).unwrap();
        let scene = Scene { embedded: vec![("a".into(), "@Pics/a.png".into()), ("b".into(), "dot.png".into()), ("c".into(), "@Pics/a.png".into()), ("d".into(), "@Pics/d.png".into())], ..Scene::default() };
        assert_eq!(outside_targets(&scene, &v, Path::new("S.excalidraw.md")), vec!["@Pics/a.png", "@Pics/d.png"]);
    }
}

#[cfg(test)]
#[path = "pictures_link_tests.rs"]
mod link_tests;
