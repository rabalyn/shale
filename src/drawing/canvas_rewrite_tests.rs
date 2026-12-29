//! The link rewrite of canvases (EDIT-190, DRAW-017): the text-level rewrite, byte for byte, as
//! a property test and as examples, then a rename or a move through the vault.

use super::canvas_rewrite::rewrite_links;
use crate::vault::Vault;
use proptest::prelude::*;
use std::path::{Path, PathBuf};

/// The edits of a note called `old` that is renamed `new`: the file path and `[[old…]]` links.
fn file_edit(f: &str) -> Option<String> {
    (f == "old.md").then(|| "new/Renamed.md".to_string())
}

fn text_edit(t: &str) -> String {
    t.replace("[[old]]", "[[Renamed]]").replace("[[old#", "[[Renamed#").replace("[[old|", "[[Renamed|")
}

// ----- the property: only the expected strings differ, byte for byte -----

/// One string value: its text and whether it is written with `\uXXXX` escapes.
type Str = (String, bool);

fn encode(s: &Str, changed: bool) -> String {
    if s.1 && !changed {
        let mut out = String::from("\"");
        for u in s.0.encode_utf16() {
            out.push_str(&format!("\\u{u:04x}"));
        }
        out.push('"');
        out
    } else {
        serde_json::to_string(&s.0).unwrap()
    }
}

/// A node as generated: its type, strings and extra members, written in a random order.
#[derive(Clone, Debug)]
struct Node {
    kind: &'static str,
    file: Str,
    text: Str,
    extra: Vec<(Str, Str)>,
    /// where `file` and `text` go among the members
    at: (usize, usize),
    /// the blank space between the tokens, used in turn
    blanks: Vec<String>,
}

fn string() -> impl Strategy<Value = Str> {
    let piece = prop_oneof![
        3 => Just("[[old]]".to_string()),
        2 => Just("[[old#Head|alias]]".to_string()),
        2 => Just("[[old#^abc]]".to_string()),
        2 => Just("[[other]]".to_string()),
        2 => Just("old.md".to_string()),
        1 => Just("\"".to_string()),
        1 => Just("\\".to_string()),
        1 => Just("\n".to_string()),
        1 => Just("\t".to_string()),
        1 => Just("é日🙂".to_string()),
        1 => Just("/".to_string()),
        3 => "[a-z ]{0,5}",
    ];
    (prop::collection::vec(piece, 0..5).prop_map(|p| p.concat()), any::<bool>())
}

fn node() -> impl Strategy<Value = Node> {
    (
        prop_oneof![Just("file"), Just("text"), Just("link"), Just("group")],
        string(),
        string(),
        prop::collection::vec((string(), string()), 0..3),
        (0usize..4, 0usize..4),
        prop::collection::vec(prop_oneof![Just(String::new()), Just(" ".to_string()), Just("\n\t".to_string()), Just("\r\n  ".to_string())], 1..6),
    )
        .prop_map(|(kind, file, text, extra, at, blanks)| Node { kind, file, text, extra, at, blanks })
}

/// The canvas as text; `changed` says which strings the rewrite is expected to have replaced.
fn render(nodes: &[Node], changed: &dyn Fn(&Node, &str) -> Option<String>) -> String {
    let mut out = String::from("{\n\t\"edges\" : [ ] ,\"nodes\"\t:[");
    for (i, n) in nodes.iter().enumerate() {
        let mut blank = n.blanks.iter().cycle();
        let mut b = || blank.next().unwrap().clone();
        let mut members: Vec<String> = vec![format!("\"id\"{}:{}\"n{i}\"", b(), b()), format!("\"type\"{}:{}\"{}\"", b(), b(), n.kind), format!("\"x\":{}-12.5e1", b())];
        for (k, v) in &n.extra {
            members.push(format!("{}{}:{}{}", encode(&(format!("k_{}", k.0), k.1), false), b(), b(), encode(v, false)));
        }
        let mut put = |at: usize, key: &str, s: &Str, members: &mut Vec<String>| {
            let value = match changed(n, key) {
                Some(new) => encode(&(new, false), true),
                None => encode(s, false),
            };
            let at = at.min(members.len());
            members.insert(at, format!("\"{key}\"{}:{}{value}", b(), b()));
        };
        put(n.at.0, "file", &n.file, &mut members);
        put(n.at.1, "text", &n.text, &mut members);
        put(n.at.1, "label", &n.file, &mut members);
        out.push_str(&format!("{}{{{}{}{}}}{}", b(), b(), members.join(&format!("{},{}", b(), b())), b(), if i + 1 < nodes.len() { "," } else { "" }));
    }
    out.push_str("] }\n");
    out
}

proptest! {
    #![proptest_config(crate::property_test_support::config())]

    // spec: EDIT-190
    #[test]
    fn edit_190_only_the_file_of_file_nodes_and_the_text_of_text_nodes_change_and_every_other_byte_stays(nodes in prop::collection::vec(node(), 0..6)) {
        // the escapes of `\u…` are only a style of the generator: the strings are what they say
        let expect = |n: &Node, key: &str| match (n.kind, key) {
            ("file", "file") => file_edit(&n.file.0),
            ("text", "text") => Some(text_edit(&n.text.0)).filter(|t| *t != n.text.0),
            ("group", "label") => Some(text_edit(&n.file.0)).filter(|t| *t != n.file.0),
            _ => None,
        };
        let before = render(&nodes, &|_, _| None);
        prop_assume!(serde_json::from_str::<serde_json::Value>(&before).is_ok());
        let wanted = render(&nodes, &expect);
        let got = rewrite_links(&before, &file_edit, &text_edit).unwrap();
        match got {
            Some(after) => {
                prop_assert_eq!(&after, &wanted, "the changed strings, and nothing else");
                prop_assert_ne!(&after, &before);
                prop_assert!(serde_json::from_str::<serde_json::Value>(&after).is_ok(), "it still parses");
            }
            None => prop_assert_eq!(&wanted, &before, "nothing was to change"),
        }
    }
}

// ----- examples -----

// spec: EDIT-190
#[test]
fn edit_190_a_rewrite_changes_the_strings_and_keeps_the_layout_the_escapes_and_the_unknown_keys() {
    let canvas = "{\n\t\"nodes\":[\n\t\t{\"id\":\"a\",\"type\":\"file\",\"file\":\"old.md\",\"subpath\":\"#Goals\",\"x\":-440,\"y\":0.5,\"width\":250,\"height\":60,\"color\":\"4\",\"extra\":{\"file\":\"old.md\"}},\n\t\t{\"id\":\"b\",\"type\":\"text\",\"text\":\"a \\\"[[old]]\\\" and [[old#H|x]] and [[old#^b1]] and [[other]]\\\\ \\u00e9\",\"x\":0,\"y\":1e2,\"width\":2,\"height\":3},\n\t\t{\"id\":\"c\",\"type\":\"file\",\"file\":\"other.md\",\"x\":0,\"y\":0,\"width\":2,\"height\":3}\n\t],\n\t\"edges\":[{\"id\":\"e\",\"fromNode\":\"a\",\"toNode\":\"b\",\"label\":\"[[old]]\"}],\n\t\"unknown\":[1,2,{\"text\":\"[[old]]\"}]\n}";
    let after = rewrite_links(canvas, &file_edit, &text_edit).unwrap().unwrap();
    let expect = canvas
        .replacen("\"file\":\"old.md\",\"subpath\"", "\"file\":\"new/Renamed.md\",\"subpath\"", 1)
        .replace("a \\\"[[old]]\\\" and [[old#H|x]] and [[old#^b1]] and [[other]]\\\\ \\u00e9", "a \\\"[[Renamed]]\\\" and [[Renamed#H|x]] and [[Renamed#^b1]] and [[other]]\\\\ é")
        .replace("\"label\":\"[[old]]\"", "\"label\":\"[[Renamed]]\"");
    assert_eq!(after, expect, "only the file of the file node, the text of the text node and the edge label differ; the nested `file` and the unknown keys are untouched");
    assert_eq!(rewrite_links(&after, &file_edit, &text_edit).unwrap(), None, "nothing is left to change");
}

// spec: EDIT-190
#[test]
fn edit_190_an_edge_label_follows_the_rename() {
    let canvas = "{\"edges\" : [ {\"id\":\"e\",\"fromNode\":\"a\",\"toNode\":\"b\",\"label\" : \"see [[old#H|x]]\" ,\"color\":\"1\"} ],\"nodes\":[]}";
    let after = rewrite_links(canvas, &file_edit, &text_edit).unwrap().unwrap();
    assert_eq!(after, canvas.replace("[[old#H|x]]", "[[Renamed#H|x]]"));
}

// spec: EDIT-190
#[test]
fn edit_190_a_group_label_follows_the_rename() {
    let canvas = "{\"nodes\":[{\"id\":\"g\",\"type\":\"group\",\"label\":\"[[old]] group\",\"x\":0,\"y\":0,\"width\":9,\"height\":9,\"text\":\"[[old]]\"}],\"edges\":[]}";
    let after = rewrite_links(canvas, &file_edit, &text_edit).unwrap().unwrap();
    assert_eq!(after, canvas.replace("\"[[old]] group\"", "\"[[Renamed]] group\""), "the label changes, a `text` member of a group does not");
}

// spec: EDIT-190
#[test]
fn edit_190_a_label_with_escapes_is_rewritten_with_its_escapes() {
    let canvas = "{\"nodes\":[{\"id\":\"g\",\"type\":\"group\",\"label\":\"q \\\"[[old]]\\\"\\n\\u00e9 \\\\\"}],\"edges\":[{\"id\":\"e\",\"label\":\"[[old]]\\ttab \\ud83d\\ude42\"}]}";
    let after = rewrite_links(canvas, &file_edit, &text_edit).unwrap().unwrap();
    let expect = canvas.replace("q \\\"[[old]]\\\"\\n\\u00e9 \\\\", "q \\\"[[Renamed]]\\\"\\n\u{e9} \\\\").replace("[[old]]\\ttab \\ud83d\\ude42", "[[Renamed]]\\ttab \u{1F642}");
    assert_eq!(after, expect);
    let v: serde_json::Value = serde_json::from_str(&after).unwrap();
    assert_eq!(v["nodes"][0]["label"], "q \"[[Renamed]]\"\n\u{e9} \\");
}

// spec: EDIT-190
#[test]
fn edit_190_a_label_without_a_link_and_an_unrelated_canvas_stay_byte_for_byte() {
    let canvas = "{\n \"nodes\":[{\"id\":\"g\",\"type\":\"group\",\"label\":\"Plain \\u00e9\"}],\n \"edges\":[{\"id\":\"e\",\"label\":\"[[other]]\"},{\"id\":\"f\"}]\n}";
    assert_eq!(rewrite_links(canvas, &file_edit, &text_edit).unwrap(), None);
}

// spec: EDIT-190
#[test]
fn edit_190_a_canvas_without_links_to_change_is_not_rewritten_and_one_that_is_no_json_is_refused() {
    assert_eq!(rewrite_links(r#"{"nodes":[{"id":"a","type":"file","file":"other.md"}]}"#, &file_edit, &text_edit).unwrap(), None);
    assert_eq!(rewrite_links("{}", &file_edit, &text_edit).unwrap(), None);
    assert_eq!(rewrite_links(r#"{"nodes":"x"}"#, &file_edit, &text_edit).unwrap(), None);
    for bad in ["", "[]", "{\"nodes\":[", "nonsense"] {
        assert!(rewrite_links(bad, &file_edit, &text_edit).is_err(), "{bad:?}");
    }
}

// ----- a rename or move through the vault -----

const OLD: &str = "Notes/Plan.md";
const CANVAS: &str = "{\"nodes\":[\n\t{\"id\":\"a\",\"type\":\"file\",\"file\":\"Notes/Plan.md\",\"subpath\":\"#Goals\",\"x\":0,\"y\":0,\"width\":250,\"height\":60},\n\t{\"id\":\"b\",\"type\":\"text\",\"text\":\"[[Plan]] [[Plan#Goals|the goals]] [[Plan#^abc]] [[Plan.md]] [[Elsewhere]] \\\"q\\\" \\\\\",\"x\":0,\"y\":100,\"width\":250,\"height\":60},\n\t{\"id\":\"c\",\"type\":\"file\",\"file\":\"Notes/Other.md\",\"x\":0,\"y\":200,\"width\":250,\"height\":60}\n],\"edges\":[]}\n";

fn vault(tag: &str, canvas_at: &str) -> (Vault, test_dir::TestDir) {
    let d = test_dir::TestDir::new(&format!("canvas-rewrite-{tag}"));
    std::fs::create_dir_all(d.join("Notes")).unwrap();
    std::fs::create_dir_all(d.join("Archive")).unwrap();
    if let Some(p) = Path::new(canvas_at).parent() {
        std::fs::create_dir_all(d.join(p)).unwrap();
    }
    for (name, text) in [(OLD, "# Goals\n\ntext ^abc\n"), ("Notes/Other.md", "other\n"), ("Elsewhere.md", "x\n"), (canvas_at, CANVAS)] {
        crate::fsutil::write_atomic(&d.join(name), text.as_bytes()).unwrap();
    }
    (Vault::open(&d).unwrap(), d)
}

fn read(d: &test_dir::TestDir, rel: &str) -> String {
    std::fs::read_to_string(d.join(rel)).unwrap()
}

// spec: EDIT-190, DRAW-017
#[test]
fn edit_190_renaming_a_note_rewrites_the_file_node_and_every_link_form_in_the_text_node() {
    let (mut v, d) = vault("rename", "Overview.canvas");
    let done = v.rename(crate::git::TreeGuard::shared_test(), Path::new(OLD), Path::new("Notes/Scheme.md"), true).unwrap();
    assert_eq!(done.changed, [PathBuf::from("Overview.canvas")]);
    let expect = CANVAS.replace("\"file\":\"Notes/Plan.md\"", "\"file\":\"Notes/Scheme.md\"").replace("[[Plan]] [[Plan#Goals|the goals]] [[Plan#^abc]] [[Plan.md]]", "[[Scheme]] [[Scheme#Goals|the goals]] [[Scheme#^abc]] [[Scheme.md]]");
    assert_eq!(read(&d, "Overview.canvas"), expect, "the file node, the plain, heading, alias, block and .md links; the other file card, the other link, the escapes and the layout stay");
    assert!(v.backlinks(Path::new("Notes/Scheme.md")).iter().any(|(p, _)| p == Path::new("Overview.canvas")), "the index follows");
    assert!(v.backlinks(Path::new("Elsewhere.md")).iter().any(|(p, _)| p == Path::new("Overview.canvas")));
    assert!(v.failed_rewrites.is_empty(), "{:?}", v.failed_rewrites);
}

// spec: EDIT-190, DRAW-017
#[test]
fn edit_190_a_canvas_in_a_subfolder_follows_the_rename_with_paths_from_the_vault_root() {
    let (mut v, d) = vault("subfolder", "Notes/Maps/Overview.canvas");
    v.rename(crate::git::TreeGuard::shared_test(), Path::new(OLD), Path::new("Notes/Scheme.md"), true).unwrap();
    let after = read(&d, "Notes/Maps/Overview.canvas");
    assert!(after.contains("\"file\":\"Notes/Scheme.md\""), "a file node holds the path from the vault root: {after}");
    assert!(after.contains("[[Scheme]] [[Scheme#Goals|the goals]]"), "{after}");
    assert!(after.contains("\"file\":\"Notes/Other.md\"") && after.contains("[[Elsewhere]]"));
}

// spec: EDIT-190, DRAW-017
#[test]
fn edit_190_moving_a_note_to_another_folder_rewrites_the_canvas_and_a_name_that_still_finds_it_stays() {
    let (mut v, d) = vault("move", "Overview.canvas");
    let (to, done) = v.move_into(crate::git::TreeGuard::shared_test(), Path::new(OLD), Path::new("Archive")).unwrap();
    assert_eq!(to, Path::new("Archive").join("Plan.md"));
    assert_eq!(done.changed, [PathBuf::from("Overview.canvas")]);
    let after = read(&d, "Overview.canvas");
    assert!(after.contains("\"file\":\"Archive/Plan.md\""), "{after}");
    assert!(after.contains("[[Plan]] [[Plan#Goals|the goals]] [[Plan#^abc]] [[Plan.md]]"), "a name that still finds the file stays a name: {after}");
    assert_eq!(after.replace("Archive/Plan.md", "Notes/Plan.md"), CANVAS, "nothing else changed");
}

// spec: EDIT-190, DRAW-017
#[test]
fn edit_190_with_update_links_off_the_canvas_is_not_written() {
    let (mut v, d) = vault("off", "Overview.canvas");
    let done = v.rename(crate::git::TreeGuard::shared_test(), Path::new(OLD), Path::new("Notes/Scheme.md"), false).unwrap();
    assert!(done.changed.is_empty(), "{done:?}");
    assert_eq!(read(&d, "Overview.canvas"), CANVAS);
}

// spec: EDIT-190, DRAW-017
#[test]
fn edit_190_a_canvas_changed_by_another_program_meanwhile_is_left_alone_and_reported() {
    let (mut v, d) = vault("conflict", "Overview.canvas");
    // the vault read the canvas; another program then changes a link in it
    let changed = CANVAS.replace("[[Elsewhere]]", "[[Elsewhere]] [[Elsewhere]] more");
    let abs = d.join("Overview.canvas");
    std::fs::write(&abs, &changed).unwrap();
    std::fs::File::options().write(true).open(&abs).unwrap().set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(5)).unwrap();
    let done = v.rename(crate::git::TreeGuard::shared_test(), Path::new(OLD), Path::new("Notes/Scheme.md"), true).unwrap();
    assert!(done.changed.is_empty(), "{done:?}");
    assert_eq!(v.failed_rewrites.len(), 1, "{:?}", v.failed_rewrites);
    assert_eq!(v.failed_rewrites[0].0, Path::new("Overview.canvas"));
    assert_eq!(read(&d, "Overview.canvas"), changed, "the other program's version is as it was");
}

// ----- another program saves the file between the read and the replace (DATA-003, EDIT-190, #1432) -----

use crate::vault::race_tests::{hidden_in, saves, their_moments, Theirs};

/// The canvas as another program saved it the `n`-th time: a word added to a link text that is not renamed.
fn saved_canvas(n: usize) -> String {
    CANVAS.replace("[[Elsewhere]]", &format!("[[Elsewhere]] saved {n}"))
}

// spec: EDIT-190, DATA-003
#[test]
fn edit_190_a_canvas_that_another_program_saved_between_the_read_and_the_replace_keeps_that_text_and_gets_the_rewrite() {
    let (mut v, d) = vault("race", "Overview.canvas");
    if !shale_fsio::exchange_supported(&d) {
        return;
    }
    let abs = d.join("Overview.canvas");
    // the break: in `Vault::rewrite_checked` replace the `replace_file_bytes(...)` call by `fsutil::write_atomic_in(&self.root, &abs, text.as_bytes())?` (the unchecked write): their text is overwritten
    let armed = their_moments(&abs, &[saves(&saved_canvas(1))], false, 0);
    let done = v.rename(crate::git::TreeGuard::shared_test(), Path::new(OLD), Path::new("Notes/Scheme.md"), true).unwrap();
    drop(armed);
    assert_eq!(done.changed, [PathBuf::from("Overview.canvas")]);
    assert!(v.failed_rewrites.is_empty(), "{:?}", v.failed_rewrites);
    let expect =
        saved_canvas(1).replace("\"file\":\"Notes/Plan.md\"", "\"file\":\"Notes/Scheme.md\"").replace("[[Plan]] [[Plan#Goals|the goals]] [[Plan#^abc]] [[Plan.md]]", "[[Scheme]] [[Scheme#Goals|the goals]] [[Scheme#^abc]] [[Scheme.md]]");
    assert_eq!(read(&d, "Overview.canvas"), expect, "their text and the rewrite");
    assert!(hidden_in(&d).is_empty());
}

// spec: EDIT-190, DATA-003
#[test]
fn edit_190_a_canvas_that_is_saved_at_every_try_is_reported_like_a_note_and_their_last_text_stays() {
    let (mut v, d) = vault("race-tries", "Overview.canvas");
    if !shale_fsio::exchange_supported(&d) {
        return;
    }
    let theirs: Vec<Theirs> = (0..crate::vault::NOTE_TRIES).map(|i| saves(&saved_canvas(i))).collect();
    // the break: in `Vault::rewrite_checked` read `for _ in 0..1` instead of `for _ in 0..NOTE_TRIES` (one run, then the error: the text is the first, not the last), or end it with `Ok(())`
    let armed = their_moments(&d.join("Overview.canvas"), &theirs, false, 0);
    let done = v.rename(crate::git::TreeGuard::shared_test(), Path::new(OLD), Path::new("Notes/Scheme.md"), true).unwrap();
    drop(armed);
    assert!(done.changed.is_empty(), "{done:?}");
    assert_eq!(v.failed_rewrites.len(), 1, "{:?}", v.failed_rewrites);
    assert_eq!(v.failed_rewrites[0].0, Path::new("Overview.canvas"));
    assert!(v.failed_rewrites[0].1.contains("another program"), "{:?}", v.failed_rewrites);
    assert_eq!(read(&d, "Overview.canvas"), saved_canvas(crate::vault::NOTE_TRIES - 1), "their last text, whole");
    assert!(hidden_in(&d).is_empty());
}

// spec: EDIT-190, DATA-003
#[test]
fn edit_190_a_canvas_that_another_program_deletes_between_the_read_and_the_replace_is_reported_and_not_made_again() {
    let (mut v, d) = vault("race-gone", "Overview.canvas");
    if !shale_fsio::exchange_supported(&d) {
        return;
    }
    // the break: in `Vault::rewrite_checked` call `fsutil::replace_if_unchanged_in(&self.root, &abs, Some(&bytes), …)` (which writes a deleted file anew) instead of the checked replace of an existing file
    let armed = their_moments(&d.join("Overview.canvas"), &[None], false, 0);
    let done = v.rename(crate::git::TreeGuard::shared_test(), Path::new(OLD), Path::new("Notes/Scheme.md"), true).unwrap();
    drop(armed);
    assert!(done.changed.is_empty(), "{done:?}");
    assert_eq!(v.failed_rewrites.len(), 1, "{:?}", v.failed_rewrites);
    assert!(!d.join("Overview.canvas").exists(), "it stays deleted");
}

// spec: DRAW-017, DATA-003, EDIT-190
#[test]
fn draw_017_a_drawing_that_another_program_saved_between_the_read_and_the_replace_keeps_that_text_and_gets_the_rewrite() {
    let scene = |extra: &str| crate::drawing::Scene::parse(&crate::drawing::SAMPLE_SCENE.replace("\"Idea\"", &format!("\"see [[Plan]]{extra}\""))).unwrap().to_json();
    let (mut v, d) = vault("race-drawing", "Overview.canvas");
    if !shale_fsio::exchange_supported(&d) {
        return;
    }
    // the canvas of the fixture is no part of this test: the drawing is the only file that links the note
    std::fs::remove_file(d.join("Overview.canvas")).unwrap();
    crate::fsutil::write_atomic(&d.join("Sketch.excalidraw"), scene("").as_bytes()).unwrap();
    v.rescan();
    let armed = their_moments(&d.join("Sketch.excalidraw"), &[saves(&scene(" and theirs"))], false, 0);
    let done = v.rename(crate::git::TreeGuard::shared_test(), Path::new(OLD), Path::new("Notes/Scheme.md"), true).unwrap();
    drop(armed);
    assert!(done.changed.contains(&PathBuf::from("Sketch.excalidraw")), "{done:?} {:?}", v.failed_rewrites);
    // the break: in `Vault::rewrite_checked` replace the checked replace by the unchecked write: "and theirs" is gone
    let now = read(&d, "Sketch.excalidraw");
    assert!(now.contains("see [[Scheme]] and theirs") && !now.contains("[[Plan]]"), "{now}");
}
