//! Reading the template file and the vault's `templates/notes/` without a window (TPL-001, TPL-002, TPL-063).

use super::model::*;
use std::path::Path;

fn vault(tag: &str) -> test_dir::TestDir {
    test_dir::TestDir::new(&format!("templates-{tag}"))
}

fn write(root: &Path, rel: &str, bytes: &[u8]) {
    let file = root.join(NOTES_DIR).join(rel);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, bytes).unwrap();
}

const FULL: &str = "---\ntemplate:\n  name: Meeting minutes\n  kind: [new-note, insert]\n  key: mm\n  folder: Meetings/2026\n  filename: \"{{date}} {{title}}\"\n  capture:\n    target: heading\n    file: Inbox\n    heading: Projects/Inbox\ntags: [meeting]\n---\n# {{title}}\n\n{{cursor}}\n";

// spec: TPL-002
#[test]
fn tpl_002_the_template_block_is_taken_out_and_its_keys_are_read() {
    let t = Template::parse("Work/mm", FULL).unwrap();
    assert_eq!(t.id, "Work/mm");
    assert_eq!(t.name, "Meeting minutes");
    assert_eq!(t.kinds, [Kind::NewNote, Kind::Insert]);
    assert_eq!(t.key.as_deref(), Some("mm"));
    assert_eq!(t.folder.as_deref(), Some("Meetings/2026"));
    assert_eq!(t.filename, "{{date}} {{title}}");
    assert_eq!(t.capture.get("target").map(String::as_str), Some("heading"));
    assert_eq!(t.capture.get("heading").map(String::as_str), Some("Projects/Inbox"));
    assert_eq!(t.text, "---\ntags: [meeting]\n---\n# {{title}}\n\n{{cursor}}\n", "the rest of the front matter and the body are what is expanded");
    assert!(t.warnings.is_empty(), "{:?}", t.warnings);
    // the defaults: the file name is the name, the kind a new note, the file name pattern the title
    let plain = Template::parse("Sub/Idea", "Body\n").unwrap();
    assert_eq!((plain.name.as_str(), plain.kinds.as_slice(), plain.filename.as_str(), plain.text.as_str()), ("Idea", [Kind::NewNote].as_slice(), "{{title}}", "Body\n"));
    // only the template block: no front matter is left
    let only = Template::parse("a", "---\ntemplate:\n  name: A\n---\nbody\n").unwrap();
    assert_eq!(only.text, "body\n");
}

// spec: TPL-002
#[test]
fn tpl_002_the_kinds_may_be_written_as_a_word_a_flow_list_or_a_block_list() {
    let kinds = |block: &str| Template::parse("a", &format!("---\ntemplate:\n{block}---\n")).unwrap().kinds;
    assert_eq!(kinds("  kind: insert\n"), [Kind::Insert]);
    assert_eq!(kinds("  kind: [capture, \"insert\"]\n"), [Kind::Capture, Kind::Insert]);
    assert_eq!(kinds("  kind:\n    - capture\n    - new-note\n"), [Kind::Capture, Kind::NewNote]);
    assert_eq!(kinds("  kind:\n  - insert\n"), [Kind::Insert]);
    assert_eq!(kinds("  name: x\n"), [Kind::NewNote], "no kind: a new note");
    let inline = Template::parse("a", "---\ntemplate:\n  capture: {target: new-note}\n---\n").unwrap();
    assert_eq!(inline.capture.get("target").map(String::as_str), Some("new-note"));
}

// spec: TPL-002
#[test]
fn tpl_002_an_unknown_key_or_kind_is_ignored_and_named_and_a_broken_block_makes_the_template_unusable() {
    let t = Template::parse("a", "---\ntemplate:\n  name: A\n  colour: red\n  kind: [insert, dance]\n  key: m-1\n  capture:\n    target: moon\n---\nbody\n").unwrap();
    assert_eq!(t.kinds, [Kind::Insert], "the kind that does not exist is ignored");
    let said = t.warnings.join("\n");
    for want in ["colour", "dance", "m-1", "moon"] {
        assert!(said.contains(want), "{want} is named: {said}");
    }
    assert!(Template::parse("a", "---\ntemplate:\n  name A\n---\n").is_err(), "a line that is no key: value");
    assert!(Template::parse("a", "---\nname: x\nbody that never closes\n").unwrap_err().contains("never closed"));
}

// spec: TPL-022
#[test]
fn tpl_022_the_origin_and_the_base_of_a_copy_are_read_and_taken_out_of_the_text() {
    let t = Template::parse("add/one", "---\ntemplate-origin: add/one\ntemplate-base: 0abc\ntitle: T\n---\nbody\n").unwrap();
    assert_eq!((t.origin.as_deref(), t.base.as_deref()), (Some("add/one"), Some("0abc")));
    assert_eq!(t.text, "---\ntitle: T\n---\nbody\n");
}

// spec: TPL-063
#[test]
fn tpl_063_a_file_is_read_with_the_limits_of_untrusted_text() {
    assert!(Template::parse("a", &"x".repeat(MAX_BYTES)).is_ok());
    assert!(Template::parse("a", &"x".repeat(MAX_BYTES + 1)).unwrap_err().contains("256 KB"));
    assert!(Template::parse("a", "a\0b").unwrap_err().contains("NUL"));
    let dir = vault("limits");
    write(dir.as_ref(), "big.md", "x".repeat(MAX_BYTES + 1).as_bytes());
    write(dir.as_ref(), "latin.md", &[b'a', 0xE9, b'\n']);
    write(dir.as_ref(), "nul.md", b"a\0b");
    write(dir.as_ref(), "bad front.md", b"---\nname: x\nnever closed\n");
    write(dir.as_ref(), "fine.md", b"ok\n");
    let found = read_vault(dir.as_ref());
    assert_eq!(found.templates.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["fine"]);
    let why = |id: &str| found.problems.iter().find(|p| p.id == id).map(|p| p.reason.clone()).unwrap_or_default();
    assert!(why("big").contains("256 KB"), "{:?}", found.problems);
    assert!(why("latin").contains("UTF-8"));
    assert!(why("nul").contains("NUL"));
    assert!(why("bad front").contains("never closed"));
    assert!(found.problems.iter().all(|p| !p.usable), "none of them is offered");
}

// spec: TPL-001
#[test]
fn tpl_001_the_vaults_templates_are_the_markdown_files_below_templates_notes_in_their_folders() {
    let dir = vault("read");
    write(dir.as_ref(), "Top.md", b"---\ntemplate:\n  name: Top one\n---\nx\n");
    write(dir.as_ref(), "Work/Weekly.md", b"w\n");
    write(dir.as_ref(), "Work/Deep/Daily.MD", b"d\n");
    write(dir.as_ref(), "notes.txt", b"not a template\n");
    write(dir.as_ref(), ".hidden.md", b"hidden\n");
    write(dir.as_ref(), "Work/image.png", b"\x89PNG");
    write(dir.as_ref(), "Warned.md", b"---\ntemplate:\n  colour: red\n---\nw\n");
    // the LaTeX templates beside it are not templates of notes
    std::fs::create_dir_all(dir.join("templates").join("tex")).unwrap();
    std::fs::write(dir.join("templates").join("tex").join("Other.md"), "x\n").unwrap();
    let found = read_vault(dir.as_ref());
    let ids: Vec<&str> = found.templates.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, ["Top", "Warned", "Work/Deep/Daily", "Work/Weekly"], "in path order, `.md` in any case, no other file");
    assert_eq!(found.templates[0].name, "Top one");
    assert_eq!(found.templates[3].name, "Weekly");
    assert_eq!(found.problems.len(), 1, "{:?}", found.problems);
    assert!(found.problems[0].usable && found.problems[0].id == "Warned" && found.problems[0].reason.contains("colour"), "an ignored key is named and the template is still offered");
    assert!(read_vault(&dir.join("elsewhere")).templates.is_empty(), "a vault without the folder has none");
}

#[cfg(unix)]
// spec: TPL-001
#[test]
fn tpl_001_a_link_in_the_templates_folder_is_not_followed() {
    let dir = vault("links");
    let outside = vault("links-outside");
    std::fs::write(outside.join("Secret.md"), "secret\n").unwrap();
    write(dir.as_ref(), "Real.md", b"r\n");
    std::os::unix::fs::symlink(outside.join("Secret.md"), dir.join(NOTES_DIR).join("Linked.md")).unwrap();
    std::os::unix::fs::symlink(outside.path(), dir.join(NOTES_DIR).join("Folder")).unwrap();
    let ids: Vec<String> = read_vault(dir.as_ref()).templates.into_iter().map(|t| t.id).collect();
    assert_eq!(ids, ["Real"]);
}

// spec: TPL-063, DATA-026
#[test]
fn data_026_a_template_file_that_starts_with_a_byte_order_mark_is_read_without_it() {
    let dir = vault("mark");
    write(dir.as_ref(), "marked.md", format!("\u{feff}{FULL}").as_bytes());
    // the break: in `read_limited` leave out `strip_mark`: the template block is not found behind the mark, and the mark would be in the middle of a new note
    let text = read_limited(&dir.path().join(NOTES_DIR).join("marked.md")).unwrap();
    assert_eq!(text, FULL);
    let found = read_vault(dir.as_ref());
    assert_eq!(found.templates.len(), 1, "{:?}", found.problems);
    let t = &found.templates[0];
    assert_eq!((t.name.as_str(), t.text.as_str()), ("Meeting minutes", "---\ntags: [meeting]\n---\n# {{title}}\n\n{{cursor}}\n"));
    assert!(!t.text.contains('\u{feff}'));
}
