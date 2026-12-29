//! The editor's help in a template note without a window (EDIT-295 to EDIT-298, TPL-003, #1207): what the lists are made of, where
//! they open, what a pick writes, and which `{{…}}` are marked.

use super::assist::{self, Keys, Letters, Names, Prompts, Values};
use super::assist_front::{self, Spot, Typing};
use super::expand::{is_placeholder, Stamp};
use super::model::{Template, NOTES_DIR};
use super::placeholders::{DATE_LETTERS, PLACEHOLDERS};
use crate::tag_assist::{complete, Candidate, Source};
use std::path::Path;

/// The label of every entry of a list.
fn labels(list: &[Candidate]) -> Vec<&str> {
    list.iter().map(|c| c.label.as_str()).collect()
}

/// Pick the entry `label` of `list` for the name typed up to `cursor` of `text`, as the list does it: the text and the char the
/// cursor goes to.
fn pick(source: &dyn Source, text: &str, cursor: usize, label: &str) -> (String, usize) {
    let (start, typed) = source.query(text, cursor).expect("the list opens");
    let all = source.load_in(text, start);
    let item = source.rank(&typed, &all).into_iter().find(|c| c.label == label).expect("the entry is listed");
    let mut out = text.to_string();
    let end = cursor + source.tail(text, cursor);
    let c = complete(&mut out, start..end, &item);
    (out, c)
}

/// A text that the expander must know as a placeholder for the form of an entry (its argument written out).
fn sample(form: &str) -> String {
    form.replace("FORMAT", "YYYY").replace("Label", "Q").replace('N', "1")
}

// spec: EDIT-295
#[test]
fn edit_295_the_list_opens_in_a_template_note_and_not_in_another_note() {
    let root = Path::new("vault");
    assert!(assist::is_template_note(&Path::new(NOTES_DIR).join("Weekly.md")));
    assert!(assist::is_template_note(&Path::new(NOTES_DIR).join("Work").join("Weekly.md")), "a folder inside it too");
    assert!(!assist::is_template_note(&Path::new("Notes").join("Weekly.md")), "an ordinary note");
    assert!(!assist::is_template_note(&Path::new("templates").join("tex").join("Weekly.md")), "the LaTeX templates are no notes");
    assert!(!assist::is_template_note(&Path::new(NOTES_DIR).join("Weekly.txt")), "not a Markdown file");
    let mut assist = crate::link_assist::LinkAssist::new(eframe::egui::Id::unique("tpl-295"));
    assert!(assist.template.aid().is_none(), "a note starts without the lists");
    assist.template.set(Some(root), assist::aid);
    assert!(assist.template.aid().is_some_and(|a| a.sources().len() == 5));
    assist.template.set(None, assist::aid);
    assert!(assist.template.aid().is_none(), "another note has none: `{{` opens nothing there");
    assert!(crate::link_assist::LinkAssist::for_text(eframe::egui::Id::unique("tpl-295-text")).template.aid().is_none(), "the box that only takes text has none");
}

// spec: EDIT-295
#[test]
fn edit_295_typing_filters_and_a_pick_writes_the_placeholder_with_closing_braces() {
    assert_eq!(assist::name_query("{{da", 4), Some((2, "da".to_string())));
    assert_eq!(assist::name_query("see {{", 6), Some((6, String::new())), "the braces alone list everything");
    assert_eq!(assist::name_query("{{date:", 7), None, "after the colon the argument is typed");
    assert_eq!(assist::name_query("{{a}} da", 8), None, "closed braces");
    assert_eq!(assist::name_query("da", 2), None);
    let all = Names.load();
    assert_eq!(all.len(), PLACEHOLDERS.len(), "every placeholder of the table is listed");
    assert_eq!(labels(&Names.rank("da", &all)), vec!["{{date}}", "{{date:FORMAT}}"], "`da` finds date and date:FORMAT");
    assert_eq!(labels(&Names.rank("zzz", &all)), Vec::<&str>::new());
    assert!(Names.rank("", &all).len() > 8, "no letters typed: the placeholders are listed");
    assert!(all.iter().all(|c| !c.detail.is_empty() && c.detail != c.label), "every entry has its description");
    assert_eq!(pick(&Names, "{{da", 4, "{{date}}"), ("{{date}}".to_string(), 8));
    assert_eq!(pick(&Names, "x {{ti", 6, "{{title}}"), ("x {{title}}".to_string(), 11));
    assert_eq!(pick(&Names, "{{da}}", 4, "{{date}}"), ("{{date}}".to_string(), 8), "the braces that are there are not written twice");
}

// spec: EDIT-295
#[test]
fn edit_295_the_cursor_lands_in_the_argument() {
    assert_eq!(pick(&Names, "{{da", 4, "{{date:FORMAT}}"), ("{{date:}}".to_string(), 7));
    assert_eq!(pick(&Names, "{{pro", 5, "{{prompt:Label}}"), ("{{prompt:}}".to_string(), 9));
    assert_eq!(pick(&Names, "{{pro}}", 5, "{{prompt:Label|a|b|c}}"), ("{{prompt:}}".to_string(), 9));
    assert!(PLACEHOLDERS.iter().all(|p| p.has_argument() == p.form.contains(':')), "the cursor goes into the argument of exactly those that have one");
}

// spec: EDIT-295
#[test]
fn edit_295_the_list_equals_the_expanders_table() {
    for p in PLACEHOLDERS {
        assert!(is_placeholder(&sample(p.form)), "{} is a placeholder of the table that the expander does not know", p.form);
        assert!(sample(p.form).starts_with(p.name.trim_end_matches(':')), "{} is written under another name", p.form);
    }
    let samples: Vec<String> = PLACEHOLDERS.iter().map(|p| sample(p.form)).collect();
    for known in [
        "title",
        "date",
        "time",
        "date:YYYY",
        "cursor",
        "selection",
        "clipboard",
        "link",
        "prompt:Q",
        "prompt:Q|a|b|c",
        "prompt:1",
        "people:Q",
        "people:1",
        "week:start",
        "week:end",
        "week:start:YYYY",
        "week:end:YYYY",
        "event:title",
        "event:start",
        "event:start:YYYY",
        "event:end",
        "event:end:YYYY",
        "event:date",
        "event:time",
        "event:location",
        "event:organizer",
        "event:attendees",
        "event:description",
        "event:url",
        "event:calendar",
        "event:details",
        "event:join",
        "event:categories",
        "event:status",
        "event:repeats",
    ] {
        assert!(is_placeholder(known), "{known}");
        assert!(samples.iter().any(|s| s == known), "the expander knows {known}, the table does not list it");
    }
    for unknown in ["titel", "", " date", "prompt:", "prompt:0", "Title"] {
        assert!(!is_placeholder(unknown), "{unknown:?}");
    }
}

// spec: TPL-003, EDIT-295
#[test]
fn tpl_003_the_guides_table_equals_the_list() {
    let guide = include_str!("../../docs/userguide/Templates.md");
    let mut in_guide: Vec<String> = Vec::new();
    for row in guide.lines().filter(|l| l.starts_with("| `{{")) {
        let body = &row[1..];
        let bytes = body.as_bytes();
        let end = (0..bytes.len()).find(|&i| bytes[i] == b'|' && (i == 0 || bytes[i - 1] != b'\\')).unwrap_or(bytes.len());
        for shown in body[..end].split('`').skip(1).step_by(2) {
            let inner = shown.trim_start_matches("{{").trim_end_matches("}}").replace("\\|", "|");
            in_guide.push(inner);
        }
    }
    let mut in_code: Vec<String> = PLACEHOLDERS.iter().map(|p| p.form.to_string()).collect();
    in_guide.sort();
    in_code.sort();
    assert_eq!(in_guide, in_code, "the placeholder table of docs/userguide/Templates.md and `placeholders::PLACEHOLDERS` list the same placeholders");
}

// spec: EDIT-296
#[test]
fn edit_296_after_date_colon_the_letters_show_todays_example() {
    assert_eq!(assist::letter_query("{{date:", 7), Some((7, String::new())));
    assert_eq!(assist::letter_query("{{date:YYYY-M", 13), Some((12, "M".to_string())), "the run of letters before the cursor");
    assert_eq!(assist::letter_query("{{time:", 7), None);
    assert_eq!(assist::letter_query("{{date}} ", 9), None);
    let all = Letters.load();
    assert_eq!(all.len(), DATE_LETTERS.len());
    for (item, letter) in all.iter().zip(DATE_LETTERS) {
        let (example, rest) = item.detail.split_once("  ").expect("the example, then the description");
        assert!(!example.is_empty() && rest == (letter.describe)(), "{}: {}", letter.letter, item.detail);
    }
    let now = Stamp { year: 2026, month: 12, day: 3, hour: 9, minute: 5, second: 7 };
    let shown: Vec<String> = DATE_LETTERS.iter().map(|l| l.example(&now)).collect();
    assert_eq!(shown, vec!["2026", "26", "12", "03", "09", "05", "07", "2026", "49"], "each letter written for the date of the day");
    assert_eq!(labels(&Letters.rank("Y", &all)), vec!["YYYY", "YY"]);
    assert_eq!(labels(&Letters.rank("M", &all)), vec!["MM"], "the letters are case sensitive");
    assert_eq!(labels(&Letters.rank("m", &all)), vec!["mm"]);
    assert!(Letters.rank("YYYY", &all).is_empty(), "what is written in full is not offered again");
    assert_eq!(pick(&Letters, "{{date:YYYY-M}}", 13, "MM"), ("{{date:YYYY-MM}}".to_string(), 14));
}

// spec: EDIT-296
#[test]
fn edit_296_after_prompt_n_the_earlier_questions_are_listed_by_number_and_label() {
    let head = "---\ntemplate:\n  name: x\n---\n";
    let text = format!("{head}{{{{prompt:Who}}}} {{{{prompt:Topic|a|b}}}} {{{{prompt:Who}}}} {{{{prompt:");
    assert_eq!(assist::number_query(&format!("{text}1"), text.len() + 1), Some((text.len(), "1".to_string())));
    assert_eq!(assist::number_query(&text, text.len()), None, "a number is started");
    assert_eq!(assist::number_query("{{prompt:Who", 12), None, "a label is no number");
    assert_eq!(assist::earlier_prompts(&text, text.len()), vec![(1, "Who".to_string()), (2, "Topic".to_string())], "a label used twice is one question");
    let one = format!("{head}{{{{prompt:Who}}}} {{{{prompt:1");
    let start = one.len() - 1;
    let all = Prompts.load_in(&one, start);
    assert_eq!(labels(&all), vec!["1"]);
    assert_eq!(all[0].detail, "Who");
    assert!(Prompts.load_in("---\n{{prompt:Who}} {{prompt:", 8).is_empty(), "a text that is no template lists nothing");
    let before_second = format!("{head}{{{{prompt:Who}}}} {{{{prompt:Topic}}}} {{{{prompt:1");
    let n = Prompts.load_in(&before_second, before_second.len() - 1);
    assert_eq!(n.iter().map(|c| (c.insert.as_str(), c.detail.as_str())).collect::<Vec<_>>(), vec![("1", "Who"), ("2", "Topic")]);
    assert!(Prompts.rank("2", &n).is_empty(), "a number written in full is not offered again, as with the letters");
    assert!(Prompts.rank("1", &n).is_empty());
}

// spec: EDIT-297
#[test]
fn edit_297_the_template_block_completes_keys_and_values() {
    let key = |text: &str| assist_front::typing_at(text, text.len());
    let text = "---\ntemplate:\n  na";
    assert_eq!(key(text), Some(Typing { start: text.len() - 2, typed: "na".to_string(), spot: Spot::Key { capture: false } }));
    let text = "---\ntemplate:\n  kind: ins";
    assert_eq!(key(text), Some(Typing { start: text.len() - 3, typed: "ins".to_string(), spot: Spot::Value("kind".to_string()) }));
    assert_eq!(key("---\ntemplate:\n  kind:"), None, "a value needs a blank after the colon");
    assert_eq!(key("---\ntemplate:\n  kind:\n    - ins").map(|t| (t.typed, t.spot)), Some(("ins".to_string(), Spot::Value("kind".to_string()))), "also in a list");
    assert_eq!(key("---\ntags: [a]\n  na"), None, "another property");
    assert_eq!(key("---\ntemplate:\nna"), None, "not indented: not in the block");
    assert_eq!(key("---\ntemplate: x\n---\n  na"), None, "the body");
    assert_eq!(key("# Note\n  kind: ins"), None, "no front matter");
    // the keys
    let at = "---\ntemplate:\n  ";
    let keys = Keys.load_in(at, at.len());
    assert_eq!(keys.iter().map(|c| c.insert.as_str()).collect::<Vec<_>>(), vec!["name: ", "kind: ", "key: ", "folder: ", "filename: ", "capture: "]);
    assert_eq!(labels(&Keys.rank("fi", &keys)), vec!["filename"]);
    let typed = "---\ntemplate:\n  fi";
    assert_eq!(pick(&Keys, typed, typed.len(), "filename"), ("---\ntemplate:\n  filename: ".to_string(), 26));
    // the values
    let kind = "---\ntemplate:\n  kind: ";
    let all = Values { root: Path::new("vault").to_path_buf() }.load_in(kind, kind.len());
    assert_eq!(labels(&all), vec!["new-note", "insert", "capture"]);
    let dir = test_dir::TestDir::new("tpl-297-folders");
    std::fs::create_dir_all(dir.join("Meetings").join("2026")).unwrap();
    std::fs::create_dir_all(dir.join(".hidden")).unwrap();
    let folder = "---\ntemplate:\n  folder: Me";
    let found = Values { root: dir.to_path_buf() }.load_in(folder, folder.len() - 2);
    let names = labels(&found);
    assert!(names.contains(&"Meetings") && names.iter().any(|n| n.ends_with("2026")), "the folders of the vault: {names:?}");
    assert!(!names.contains(&"/") && !names.iter().any(|n| n.contains(".hidden")), "not the root, not a hidden folder: {names:?}");
    assert_eq!(Values { root: dir.to_path_buf() }.query(folder, folder.len()), Some((folder.len() - 2, "Me".to_string())));
    let name = "---\ntemplate:\n  name: Me";
    assert_eq!(Values { root: dir.to_path_buf() }.query(name, name.len()), None, "a name is free text");
}

// spec: EDIT-297
#[test]
fn edit_297_the_capture_block_completes_target_position_and_date_heading() {
    let key = |text: &str| assist_front::typing_at(text, text.len());
    let block = "---\ntemplate:\n  kind: capture\n  capture:\n    ";
    assert_eq!(key(&format!("{block}ta")).map(|t| t.spot), Some(Spot::Key { capture: true }));
    let keys = Keys.load_in(block, block.len());
    assert_eq!(keys.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(), vec!["target", "file", "heading", "position", "date-heading", "group"]);
    assert_eq!(labels(&Keys.rank("date", &keys)), vec!["date-heading"]);
    let target = format!("{block}target: he");
    assert_eq!(key(&target).map(|t| (t.typed, t.spot)), Some(("he".to_string(), Spot::Value("target".to_string()))));
    let values = Values { root: Path::new("vault").to_path_buf() };
    let all = values.load_in(&target, target.len() - 2);
    assert_eq!(labels(&all), vec!["new-note", "heading", "journal"]);
    assert_eq!(labels(&values.rank("he", &all)), vec!["heading"]);
    let position = format!("{block}position: ");
    assert_eq!(labels(&values.load_in(&position, position.len())), vec!["append", "prepend"]);
    // `capture: {…}` on one line
    let flow = "---\ntemplate:\n  capture: {target: journal, date-h";
    assert_eq!(key(flow).map(|t| (t.typed, t.spot)), Some(("date-h".to_string(), Spot::Key { capture: true })));
    let flow_value = "---\ntemplate:\n  capture: {target: ";
    assert_eq!(key(flow_value).map(|t| t.spot), Some(Spot::Value("target".to_string())));
    assert_eq!(key("---\ntemplate:\n  capture: {target: heading}").map(|t| t.spot), Some(Spot::Value("capture".to_string())), "closed braces: the cursor is behind them");
    let closed = "---\ntemplate:\n  capture: {target: heading}";
    assert_eq!(values.query(closed, closed.len()), None, "and `capture` has no list of values");
}

// spec: EDIT-297
#[test]
fn edit_297_the_keys_of_the_tables_are_the_keys_the_reader_knows() {
    let mut text = String::from("---\ntemplate:\n");
    for k in assist_front::TEMPLATE_KEYS {
        text.push_str(&match *k {
            "capture" => "  capture: {target: heading, file: a, heading: b, position: append, date-heading: YYYY, group: g}\n".to_string(),
            "kind" => "  kind: insert\n".to_string(),
            other => format!("  {other}: v\n"),
        });
    }
    text.push_str("---\nbody\n");
    let t = Template::parse("x", &text).unwrap();
    assert!(t.warnings.is_empty(), "{:?}", t.warnings);
    assert_eq!(t.capture.keys().map(String::as_str).collect::<std::collections::BTreeSet<_>>(), assist_front::CAPTURE_KEYS.iter().copied().collect(), "the keys of the capture block");
    for kind in assist_front::KINDS {
        assert!(Template::parse("x", &format!("---\ntemplate:\n  kind: {kind}\n---\nb")).unwrap().warnings.is_empty(), "kind {kind}");
    }
    for target in assist_front::TARGETS {
        assert!(Template::parse("x", &format!("---\ntemplate:\n  capture: {{target: {target}}}\n---\nb")).unwrap().warnings.is_empty(), "target {target}");
    }
}

// spec: EDIT-298
#[test]
fn edit_298_an_unknown_placeholder_in_a_template_note_is_underlined() {
    let text = "# {{title}}\n\nDear {{titel}}, on {{ date }} and {{prompt:}}.\n";
    let found: Vec<&str> = assist::unknown_in(text, 0..text.len()).into_iter().map(|r| &text[r]).collect();
    assert_eq!(found, vec!["{{titel}}", "{{ date }}", "{{prompt:}}"], "what stays as written (TPL-060)");
    let second_line = text.find("Dear").unwrap();
    let one = assist::unknown_in(text, second_line..second_line + 2);
    assert_eq!(one.len(), 3, "the lines the window touches are read whole");
    assert!(assist::unknown_in(text, 0..2).is_empty(), "a line without one");
    assert_ne!(crate::i18n::tr("tpl-unknown-placeholder"), "tpl-unknown-placeholder", "the hover text is a message");
    assert!(assist::aid(Path::new("vault")).unknown_hint().len() > 10);
}

// spec: EDIT-298
#[test]
fn edit_298_a_known_placeholder_a_code_block_and_another_note_are_not() {
    let known = "{{title}} {{date}} {{date:YYYY}} {{time}} {{cursor}} {{selection}} {{clipboard}} {{link}} {{prompt:Who}} {{prompt:Kind|a|b}} {{prompt:1}}\n";
    assert!(assist::unknown_in(known, 0..known.len()).is_empty(), "a known placeholder");
    let code = "```\n{{unknown}}\n```\n`{{inline}}` and {{real}}\n~~~\n{{tilde}}\n~~~\n";
    let found: Vec<&str> = assist::unknown_in(code, 0..code.len()).into_iter().map(|r| &code[r]).collect();
    assert_eq!(found, vec!["{{real}}"], "not in a code block and not in a code span");
    let open = "{{a\nb}} {{unclosed";
    assert!(assist::unknown_in(open, 0..open.len()).is_empty(), "no braces that close on the line: no placeholder to mark");
    assert!(!assist::is_template_note(&Path::new("Notes").join("a.md")), "another note has no aid, so nothing is marked in it");
    assert!(assist::unknown_in("é{{x}}", 1..2).is_empty(), "a window inside a character is not read");
}
