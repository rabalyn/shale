//! The entries of `## Embedded Files` as links of a plugin drawing (#1918): the vault index names them, and a rename or move of the picture
//! takes them along and leaves every other byte of the drawing as it was.

use crate::app::tests::test_app;
use crate::drawing::excalidraw_md::{lz_string, new_file, read};
use crate::drawing::{link_lines, Scene};
use crate::git::TreeGuard;
use crate::vault::Vault;
use std::fs;
use std::path::{Path, PathBuf};

const IMAGE: &str = r#"{"type":"excalidraw","version":2,"elements":[{"id":"img00001","type":"image","x":0,"y":0,"width":20,"height":10,"fileId":"a"}]}"#;

/// A plugin drawing written by hand, in a layout that Shale's own writer would change.
fn plugin(compressed: bool, data: &str, entries: &str) -> String {
    let (fence, data) = if compressed { ("compressed-json", lz_string::compress_to_base64(data)) } else { ("json", data.to_string()) };
    format!("---\n\nexcalidraw-plugin: parsed\n\n---\n\n# Excalidraw Data\n\n## Text Elements\n## Embedded Files\n{entries}\n\n%%\n## Drawing\n```{fence}\n{data}\n```\n%%")
}

fn put(dir: &Path, rel: &str, bytes: &str) {
    let path = dir.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

fn text_of(dir: &Path, rel: &str) -> String {
    fs::read_to_string(dir.join(rel)).unwrap()
}

// spec: DRAW-017
#[test]
fn draw_017_the_entry_of_a_renamed_or_moved_picture_follows_and_every_other_byte_stays() {
    for (compressed, crlf) in [(false, false), (false, true), (true, false), (true, true)] {
        let d = test_dir::TestDir::new(&format!("entries-follow-{compressed}-{crlf}"));
        let file = |target: &str| {
            let text = plugin(compressed, IMAGE, &format!("a: [[{target}]]"));
            if crlf {
                text.replace('\n', "\r\n")
            } else {
                text
            }
        };
        put(&d, "Pics/Photo.png", "png");
        put(&d, "Full.excalidraw.md", &file("Pics/Photo.png"));
        put(&d, "Name.excalidraw.md", &file("Photo.png"));
        fs::create_dir_all(d.join("Archive")).unwrap();
        fs::create_dir_all(d.join("Old")).unwrap();
        let mut v = Vault::open(&d).unwrap();
        let tree = TreeGuard::shared_test();

        v.rename(tree, Path::new("Pics/Photo.png"), Path::new("Pics/Renamed.png"), true).unwrap();
        assert_eq!(text_of(&d, "Full.excalidraw.md"), file("Pics/Renamed.png"), "renamed, {compressed} {crlf}");
        assert_eq!(text_of(&d, "Name.excalidraw.md"), file("Renamed.png"), "renamed, {compressed} {crlf}");

        let (_, done) = v.move_into(tree, Path::new("Pics/Renamed.png"), Path::new("Archive")).unwrap();
        assert_eq!(done.changed, vec![PathBuf::from("Full.excalidraw.md")], "the name alone still finds it");
        assert_eq!(text_of(&d, "Full.excalidraw.md"), file("Archive/Renamed.png"), "moved, {compressed} {crlf}");
        assert_eq!(text_of(&d, "Name.excalidraw.md"), file("Renamed.png"));

        v.move_into(tree, Path::new("Archive"), Path::new("Old")).unwrap();
        assert_eq!(text_of(&d, "Full.excalidraw.md"), file("Old/Archive/Renamed.png"), "folder moved, {compressed} {crlf}");
        assert_eq!(text_of(&d, "Name.excalidraw.md"), file("Renamed.png"));
    }
}

// spec: DRAW-017
#[test]
fn draw_017_only_the_entries_of_the_renamed_picture_change() {
    let d = test_dir::TestDir::new("entries-others");
    let file = |first: &str| plugin(false, IMAGE, &format!("a: [[{first}|100%]]\n\nb: [[Other/Photo.png]]\n\nc: https://example.org/Pics/Photo.png\n\nd: $$\\sum [[Pics/Photo.png]]$$\n\ne: [[Pics/Gone.png]]"));
    let second = |target: &str| plugin(true, IMAGE, &format!("a: [[{target}]]"));
    put(&d, "Pics/Photo.png", "png");
    put(&d, "Other/Photo.png", "png");
    put(&d, "One.excalidraw.md", &file("Pics/Photo.png"));
    put(&d, "Two.excalidraw.md", &second("Pics/Photo.png"));
    let mut v = Vault::open(&d).unwrap();
    v.rename(TreeGuard::shared_test(), Path::new("Pics/Photo.png"), Path::new("Pics/Renamed.png"), true).unwrap();
    assert_eq!(text_of(&d, "One.excalidraw.md"), file("Pics/Renamed.png"));
    assert_eq!(text_of(&d, "Two.excalidraw.md"), second("Pics/Renamed.png"), "a second drawing of the same picture");
}

// spec: DRAW-017
#[test]
fn draw_017_a_text_link_and_an_entry_follow_one_rename() {
    let d = test_dir::TestDir::new("entries-both");
    let file = |folder: &str| {
        let scene = Scene::parse(&format!(
            r#"{{"type":"excalidraw","version":2,"elements":[
                {{"id":"txt00001","type":"text","x":0,"y":0,"width":10,"height":10,"text":"see [[{folder}/Note]]"}},
                {{"id":"img00001","type":"image","x":0,"y":20,"width":20,"height":10,"fileId":"a"}}]}}"#
        ))
        .unwrap();
        new_file(&scene).replace("\n%%\n## Drawing", &format!("\n## Embedded Files\na: [[{folder}/Photo.png]]\n\n%%\n## Drawing"))
    };
    put(&d, "Stuff/Note.md", "# Note\n");
    put(&d, "Stuff/Photo.png", "png");
    put(&d, "Both.excalidraw.md", &file("Stuff"));
    let mut v = Vault::open(&d).unwrap();
    v.rename(TreeGuard::shared_test(), Path::new("Stuff"), Path::new("Things"), true).unwrap();
    assert_eq!(text_of(&d, "Both.excalidraw.md"), file("Things"));
}

// spec: DRAW-016
#[test]
fn draw_016_the_pictures_of_a_plugin_drawing_are_links_and_a_canvas_is_indexed_as_before() {
    let d = test_dir::TestDir::new("entries-index");
    let data = r#"{"type":"excalidraw","version":2,"elements":[{"id":"txt00001","type":"text","x":0,"y":0,"width":10,"height":10,"text":"see [[Note]]"}]}"#;
    let file = plugin(false, data, "a: [[Photo.png]]\n\nb: [[Photo.png|50]]\n\nc: [[@Pics/out.png]]\n\nd: $$[[Formula.png]]$$");
    let lines = |rel: &str, text: &str| link_lines(&Scene::from_file_text(Path::new(rel), text).unwrap(), Path::new(rel), text);
    assert_eq!(lines("Sketch.excalidraw.md", &file), "see [[Note]]\n[[Photo.png]]");
    assert_eq!(lines("Sketch.excalidraw.md", &file.replace('\n', "\r\n")), "see [[Note]]\n[[Photo.png]]");
    let canvas = r#"{"nodes":[{"id":"a","type":"file","file":"Photo.png","x":0,"y":0,"width":240,"height":70}],"edges":[]}"#;
    assert_eq!(lines("Board.canvas", canvas), "[[Photo.png]]");
    put(&d, "Photo.png", "png");
    put(&d, "Sketch.excalidraw.md", &file);
    let v = Vault::open(&d).unwrap();
    let back: Vec<PathBuf> = v.backlinks(Path::new("Photo.png")).into_iter().map(|b| b.0).collect();
    assert_eq!(back, vec![PathBuf::from("Sketch.excalidraw.md")]);
}

// spec: DRAW-017
#[test]
fn draw_017_an_open_drawing_with_unsaved_changes_keeps_them_and_takes_the_new_entry() {
    for update in [true, false] {
        let (mut app, d) = test_app(&format!("entries-open-{update}"));
        put(&d, "Snapshot.png", "png");
        put(&d, "Sketch.excalidraw.md", &plugin(false, IMAGE, "a: [[Snapshot.png]]"));
        app.rescan();
        app.cfg.update_links_on_rename = update;
        let rel = Path::new("Sketch.excalidraw.md");
        app.open(rel, false);
        let doc = app.drawings.get_mut(rel).unwrap();
        doc.scene.elements[0].x = 5.0;
        doc.dirty = true;
        app.rename(Path::new("Snapshot.png"), "Renamed.png").unwrap();
        let want = vec![("a".to_string(), if update { "Renamed.png" } else { "Snapshot.png" }.to_string())];
        let saved = read(&text_of(&d, "Sketch.excalidraw.md")).unwrap();
        assert_eq!((saved.elements[0].x, &saved.embedded), (5.0, &want), "update links {update}");
        let open = &app.drawings[rel];
        assert_eq!((open.scene.elements[0].x, &open.scene.embedded, open.dirty), (5.0, &want, false), "update links {update}");
    }
}
