//! ADDON-046: a sent note that still holds the name of a held-back file, typed by its author, says so in the result and is never changed.

use super::choose::{build_with, Built, Docs};
use super::choose_tests::{decl, no_render, rules, vault_of};
use super::plan::HashCache;
use super::spool::Spool;
use crate::vault_state::VaultSettings;
use serde_json::{json, Value};
use shale_source_protocol::SinkOpen;
use test_dir::TestDir;

const FILE: &str = "z_media/plan.pdf";
/// An e-mail: a private kind that the sink does not send, which links the file and so makes it private (ADDON-044).
const MAIL: &str = "---\ntype: email\n---\nThe contract: [[z_media/plan.pdf]]\n";
const COVER: &str = "the page still holds the name of plan.pdf, which is not sent, in the property “cover”";

fn plan(dir: &TestDir, files: &[(&str, &str)], extra: Value) -> Built {
    let vault = vault_of(dir, files);
    let mut d = json!({"note_form": "blocks", "page_keys": ["cover"]});
    d.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    let sink = rules(|r| r.all_notes = true);
    build_with(&vault, &VaultSettings::default(), &sink, &decl(d), &no_render, Docs { make: Some(&crate::sink_doc::make_json), render_version: "", overlay: None }, &mut HashCache::default()).unwrap()
}

/// The lines about names that a note holds.
fn names(built: &Built) -> Vec<&str> {
    built.warnings.iter().filter(|w| w.contains("still holds the name")).map(String::as_str).collect()
}

fn with_cover(value: &str) -> String {
    format!("---\ncover: {value}\n---\n# Page\n")
}

// spec: ADDON-046
#[test]
fn addon_046_a_property_the_sink_reads_that_names_a_held_file_is_said_as_a_path_a_wikilink_and_a_markdown_link() {
    let dir = TestDir::new("held-names-property");
    let (a, b, c, d) = (with_cover(FILE), with_cover("\"[[plan.pdf]]\""), with_cover("\"[the plan](z_media/plan.pdf)\""), with_cover("plan.pdf # the old one"));
    let files = [("A.md", a.as_str()), ("B.md", b.as_str()), ("C.md", c.as_str()), ("D.md", d.as_str()), ("Mail.md", MAIL), (FILE, "pdf-bytes")];
    let built = plan(&dir, &files, json!({}));
    // the break: take the loop over `doc["properties"]` out of `places` (held_names.rs) and no line is made
    let expected: Vec<String> = ["A.md", "B.md", "C.md", "D.md"].iter().map(|n| format!("{n}: {COVER}")).collect();
    let mut found: Vec<&str> = names(&built);
    found.sort_unstable();
    assert_eq!(found, expected.iter().map(String::as_str).collect::<Vec<_>>(), "{:?}", built.warnings);
    // only words: the file is held (and said, as before) only for the two notes whose front matter links it, never for a plain path or a name; the tree keeps the value
    assert!(built.plan.held.iter().all(|h| h.note == "B.md" || h.note == "C.md"), "{:?}", built.plan.held);
    let mut spool = Spool::new(dir.join("in"), built.plan, 1 << 20);
    let copy = spool.open(&SinkOpen { run: "r1".into(), key: "A.md".into(), block: None }).unwrap();
    let text = std::fs::read_to_string(dir.join("in").join(copy.spool_path)).unwrap();
    assert!(text.contains("\"value\":\"z_media/plan.pdf\""), "the tree is as it was: {text}");
}

// spec: ADDON-046
#[test]
fn addon_046_a_property_that_is_not_the_held_file_says_nothing_another_folder_a_file_that_is_sent_and_no_private_note() {
    let dir = TestDir::new("held-names-negative");
    let (other, sent, plain) = (with_cover("other/plan.pdf"), with_cover("z_media/sent.pdf"), with_cover("a plan"));
    let files = [("A.md", other.as_str()), ("B.md", sent.as_str()), ("C.md", plain.as_str()), ("Mail.md", MAIL), (FILE, "pdf-bytes"), ("other/plan.pdf", "other-bytes"), ("z_media/sent.pdf", "sent-bytes")];
    let built = plan(&dir, &files, json!({}));
    // the break: resolve a value by its file name only (`Path::file_name`) instead of `Vault::resolve` in `held_by`: `other/plan.pdf` is then the held file
    assert!(names(&built).is_empty(), "{:?}", built.warnings);
    // no private note: nothing is held, so nothing is looked at
    let dir = TestDir::new("held-names-none-private");
    let named = with_cover(FILE);
    let built = plan(&dir, &[("A.md", named.as_str()), (FILE, "pdf-bytes")], json!({}));
    // the break: take the `n.private.is_empty()` test out of `of` and a name is said although the file is sent
    assert!(names(&built).is_empty(), "{:?}", built.warnings);
}

/// The words of the note `key` about names it holds, each without the start `key: the page still holds the name of ` and the end `, which is not sent, `.
fn about<'a>(built: &'a Built, key: &str) -> Vec<&'a str> {
    let start = format!("{key}: the page still holds the name of ");
    let mut found: Vec<&str> = names(built).into_iter().filter_map(|w| w.strip_prefix(start.as_str())).filter_map(|w| w.split(", which is not sent, ").next()).collect();
    found.sort_unstable();
    found
}

// spec: ADDON-046
#[test]
fn addon_046_raw_html_that_names_a_held_file_is_said_whatever_the_tree_makes_of_the_line_and_code_and_a_lone_img_are_not() {
    let dir = TestDir::new("held-names-html");
    let mail = "---\ntype: email\n---\n[[z_media/plan.pdf]] [[z_media/other.pdf]] [[z_media/my_plan.pdf]]\n";
    let one = "# A\n\nOne <a href=\"z_media/my_plan.pdf\">x</a> here.\n";
    let two = "# B\n\n<a href=\"z_media/plan.pdf\">a</a> and <a href=\"z_media/other.pdf\">b</a>\n";
    let split = "# C\n\nSee <a\nhref=\"z_media/plan.pdf\">the plan</a> here.\n";
    let inline_img = "# D\n\nLook <img src=\"z_media/plan.pdf\"> here.\n";
    let lone_img = "# E\n\n<img src=\"z_media/plan.pdf\" alt=\"the plan\">\n";
    let code = "# F\n\n```html\n<a href=\"z_media/plan.pdf\">x</a>\n```\n\nand `<a href=\"z_media/plan.pdf\">y</a>` inline\n";
    let files = [("A.md", one), ("B.md", two), ("C.md", split), ("D.md", inline_img), ("E.md", lone_img), ("F.md", code), ("Mail.md", mail), (FILE, "pdf-bytes"), ("z_media/other.pdf", "other-bytes"), ("z_media/my_plan.pdf", "my-bytes")];
    let built = plan(&dir, &files, json!({}));
    // the break: read the HTML from the text nodes of the tree again in `places`: the tree splits a tag at the `_` of `z_media` and the three notes below say nothing
    assert_eq!(about(&built, "A.md"), ["my_plan.pdf"], "a file name with an underscore in a folder with one: {:?}", built.warnings);
    assert_eq!(about(&built, "B.md"), ["other.pdf", "plan.pdf"], "two links into one folder on one line, both files named");
    // the break: scan `text.lines()` one by one in `written_text` (no `\n` between the lines kept) and a tag over two lines is no tag
    assert_eq!(about(&built, "C.md"), ["plan.pdf"], "a tag over two lines");
    // the break: blank every line with an `<img` in `written_text`, and an `<img>` in the middle of a line is silent
    assert_eq!(about(&built, "D.md"), ["plan.pdf"], "an img inside a line stays text in the tree");
    // the break: take the `is_embed_line` test out of `written_text`: the tree makes the line a figure that writes no name, but this says it
    assert!(about(&built, "E.md").is_empty(), "an img alone on its line is an embed: {:?}", built.warnings);
    // the break: take the `fenced` test or `without_code_spans` out of `written_text` and the code block or the code span says it
    assert!(about(&built, "F.md").is_empty(), "code is code: {:?}", built.warnings);
    assert!(built.warnings.iter().all(|w| !w.contains("Mail")), "never the private note: {:?}", built.warnings);
}

// spec: ADDON-046, EXT-149
#[test]
fn addon_046_a_note_sent_whole_because_its_tree_is_not_valid_says_each_file_it_names_once_whatever_the_place() {
    let dir = TestDir::new("held-names-fallback");
    // nested deeper than a tree may be: the note goes out as one `protected` block of its Markdown
    let deep = format!("---\ncover: {FILE}\n---\n{}see [[z_media/plan.pdf]] and <a href=\"z_media/plan.pdf\">x</a>\n", "> ".repeat(40));
    let built = plan(&dir, &[("A.md", deep.as_str()), ("Mail.md", MAIL), (FILE, "pdf-bytes")], json!({}));
    // the break: take the `is_fallback` branch out of `places`: the tree has no properties and no text node, so the note says nothing at all
    let found = names(&built);
    assert_eq!(found, ["A.md: the page still holds the name of plan.pdf, which is not sent, in the text of the note, which is sent as it is written"], "{:?}", built.warnings);
    assert!(built.warnings.iter().any(|w| w.contains("not valid")), "the fallback itself is said as before: {:?}", built.warnings);
}

// spec: ADDON-046
#[test]
fn addon_046_a_protected_block_among_others_or_of_another_text_is_no_fallback() {
    let text = "the note";
    let only = json!({"version": 1, "blocks": [{"type": "protected", "syntax": "markdown", "source": text}]});
    // the break: drop the `b["source"]` comparison in `is_fallback` and the second tree is taken for the fallback
    assert!(super::held_names::is_fallback(&only, text));
    assert!(!super::held_names::is_fallback(&only, "another text"), "a block of other source");
    let several = json!({"version": 1, "blocks": [{"type": "protected", "syntax": "markdown", "source": text}, {"type": "rule"}]});
    assert!(!super::held_names::is_fallback(&several, text), "a block among others");
    let with_property = json!({"version": 1, "properties": [{"key": "cover", "value": "x"}], "blocks": [{"type": "protected", "syntax": "markdown", "source": text}]});
    assert!(!super::held_names::is_fallback(&with_property, text), "a tree with a property");
    let xml = json!({"version": 1, "blocks": [{"type": "protected", "syntax": "xwiki", "source": text}]});
    assert!(!super::held_names::is_fallback(&xml, text), "a block of another syntax");
}

// spec: ADDON-046, ADDON-044, EXT-159
#[test]
fn addon_046_a_note_the_size_limit_or_the_gate_leaves_out_says_nothing_and_another_note_still_does() {
    let dir = TestDir::new("held-names-left-out");
    let big = format!("---\ncover: {FILE}\n---\n# Big\n\n{}\n", "y".repeat(600));
    let small = with_cover(FILE);
    let gate = format!("---\ncover: {FILE}\n---\n%% a comment that never closes\n");
    let files = [("Big.md", big.as_str()), ("Gate.md", gate.as_str()), ("Small.md", small.as_str()), ("Mail.md", MAIL), (FILE, "pdf-bytes")];
    let built = plan(&dir, &files, json!({"limits": {"note_bytes": 300}}));
    // the break: put the words into `built.warnings` straight from `build_pass` and not through `refused_by_note` and `settle_refused`: the two notes the plan leaves out say it too
    assert_eq!(names(&built), [format!("Small.md: {COVER}")], "{:?}", built.warnings);
    let left: Vec<&str> = built.plan.left_out.iter().map(|l| l.key.as_str()).collect();
    assert!(left.contains(&"Big.md") && left.contains(&"Gate.md"), "{left:?}");
    assert!(built.plan.held.is_empty(), "the words hold no file back");
}
