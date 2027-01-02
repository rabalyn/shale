//! The expansion engine without a window (TPL-003 to TPL-007, TPL-060, TPL-061): the placeholders, the date
//! formats, the prompts and their order, the cursor, and the escaping for every place a value lands.

use super::ask::{Flow, Target};
use super::expand::*;
use super::model::Template;
use std::path::PathBuf;

fn ctx() -> Context {
    Context {
        title: "Plan".into(),
        now: Stamp { year: 2026, month: 12, day: 3, hour: 9, minute: 5, second: 7 },
        selection: "sel".into(),
        clipboard: "clip".into(),
        link: "[[Source]]".into(),
        week_monday: true,
        sink_keys: vec!["xwiki".into()],
        off_keys: vec![],
        event: None,
    }
}

fn template(text: &str) -> Template {
    Template::parse("x", text).unwrap()
}

fn answers(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| s.to_string()).collect()
}

fn made(text: &str, a: &[&str]) -> Expanded {
    expand(&template(text), Mode::NewNote, &answers(a), &ctx())
}

// spec: TPL-003
#[test]
fn tpl_003_every_placeholder_is_replaced_and_the_date_formats_know_only_their_letters() {
    let e = made("# {{title}}\n{{date}} {{time}}\n{{date:YY/MM/DD HH-mm-ss}} {{date:YYYY}}\n{{selection}}|{{clipboard}}|{{link}}\n", &[]);
    assert_eq!(e.text, "# Plan\n2026-12-03 09:05\n26/12/03 09-05-07 2026\nsel|clip|[[Source]]\n");
    // any other character of a format stays, letters that are not in the list too
    assert_eq!(made("{{date:YYYY年MM月DD日 Wk dddd}}", &[]).text, "2026年12月03日 Wk dddd");
    assert_eq!(made("{{date:}}", &[]).text, "2026-12-03", "an empty format is the default one");
}

// spec: TPL-003, TPL-060
#[test]
fn tpl_060_text_that_is_not_a_placeholder_stays_as_written_and_nothing_is_evaluated() {
    let src = "{{x}} {{prompt:}} {{prompt:0}} {{ title }} {{date {{title}}\n{{ 1+1 }} {{#each a}} {{> include}} {{eval:ls}} <% tp.date.now() %> {{Title}}\n";
    let e = made(src, &[]);
    assert_eq!(e.text, src.replacen("{{title}}", "Plan", 1), "only the one real placeholder is replaced");
    assert_eq!(made("{{prompt:5}}", &[]).text, "{{prompt:5}}", "an N that names no prompt stays as written");
}

// spec: TPL-006
#[test]
fn tpl_006_the_cursor_is_where_the_first_cursor_stood_and_else_after_the_text() {
    let e = made("a{{cursor}}b{{cursor}}c", &[]);
    assert_eq!((e.text.as_str(), e.cursor), ("abc", 1));
    let e = made("abc", &[]);
    assert_eq!(e.cursor, 3, "without {{cursor}} the cursor is after the text");
    let e = made("---\ntitle: {{title}}{{cursor}}\n---\nbody", &[]);
    assert_eq!(&e.text[..e.cursor], "---\ntitle: Plan");
}

// spec: TPL-004
#[test]
fn tpl_004_the_prompts_are_in_the_order_of_first_use_and_an_answer_is_used_again_by_label_and_by_number() {
    let t = template("---\ntemplate:\n  filename: \"{{prompt:Topic}} {{title}}\"\n---\n{{prompt:Who}} met {{prompt:Where|home|office}}; {{prompt:2}} and {{prompt:Who}}.\n{{prompt:3}}\n{{prompt:Topic}}\n");
    let asked = prompts(&t, Mode::NewNote);
    assert_eq!(asked.iter().map(|p| p.label.as_str()).collect::<Vec<_>>(), ["Topic", "Who", "Where"], "the file name pattern is read first, then the text; a label asks once");
    assert!(!asked[1].is_choice() && asked[2].is_choice());
    assert_eq!(asked[2].choices, ["home", "office"]);
    assert_eq!(asked[2].default_answer(), "home", "the first choice is the default");
    // a note that is inserted has no file name: its prompts are those of the text
    assert_eq!(prompts(&t, Mode::Insert).iter().map(|p| p.label.as_str()).collect::<Vec<_>>(), ["Who", "Where", "Topic"]);
    let e = expand(&t, Mode::NewNote, &answers(&["Plans", "Ada", "office"]), &ctx());
    assert_eq!(e.text, "Ada met office; Ada and Ada.\noffice\nPlans\n", "{{prompt:2}} is the second prompt of the order, here Who");
    assert_eq!(e.file_name, "Plans Plan");
    // without an answer a text prompt is empty and a choice is its first
    assert_eq!(expand(&t, Mode::NewNote, &[], &ctx()).text, " met home;  and .\nhome\n\n", "no answers: defaults");
}

// spec: TPL-004
#[test]
fn tpl_004_the_flow_asks_the_name_of_a_new_note_first_only_when_the_template_uses_the_title() {
    let target = Target::NewNote { folder: PathBuf::new() };
    let mut flow = Flow::new(template("# {{title}}\n{{prompt:Who}}\n"), target.clone(), ctx());
    assert_eq!(flow.current().map(|p| p.label.as_str()), Some("Name"));
    flow.answer("Standup".into());
    assert_eq!(flow.current().map(|p| p.label.as_str()), Some("Who"));
    assert!(!flow.done());
    flow.answer("Ada".into());
    assert!(flow.done());
    assert_eq!(flow.expand().text, "# Standup\nAda\n");
    assert_eq!(flow.expand().file_name, "Standup");
    // no {{title}}: no question about the name; no prompt at all: nothing to ask
    assert!(Flow::new(template("---\ntemplate:\n  filename: \"{{date}} Log\"\n---\n{{date}}\n"), target, ctx()).done());
    let insert = Flow::new(template("# {{title}}\n"), Target::Insert(super::ask::InsertAt { root: PathBuf::new(), note: PathBuf::from("n.md"), replace: 0..0, seen: Default::default() }), ctx());
    assert!(insert.done(), "an inserted text takes the title of the note it goes into");
    assert_eq!(insert.expand().text, "# Plan\n");
}

// spec: TPL-007, TPL-061
#[test]
fn tpl_007_a_value_in_the_front_matter_is_one_safe_scalar_and_adds_no_key() {
    let src = "---\ntitle: {{prompt:T}}\ntags: [{{prompt:T}}, x]\nq: \"a {{prompt:T}}\"\nr: 'it {{prompt:T}}'\nempty: {{selection}}\nlist:\n  - {{prompt:T}}\n---\nbody {{prompt:T}}\n";
    let mut c = ctx();
    c.selection.clear();
    let e = expand(&template(src), Mode::NewNote, &answers(&["x\n---\nevil: 1"]), &c);
    assert_eq!(
        e.text, "---\ntitle: \"x --- evil: 1\"\ntags: [\"x --- evil: 1\", x]\nq: \"a x --- evil: 1\"\nr: 'it x --- evil: 1'\nempty: \nlist:\n  - \"x --- evil: 1\"\n---\nbody x\n---\nevil: 1\n",
        "the answer is one line in every value of the front matter and typed as it is in the body"
    );
    let keys: Vec<String> = crate::markdown::front_matter_values(&e.text).into_iter().map(|(k, _)| k).collect();
    assert_eq!(keys, ["title", "tags", "q", "r", "empty", "list"], "no key was added");
    // quotes and backslashes are escaped for the quote they sit in
    let e = expand(&template("---\nq: \"{{prompt:T}}\"\nr: '{{prompt:T}}'\n---\n"), Mode::NewNote, &answers(&["say \"hi\" \\ it's"]), &ctx());
    assert_eq!(e.text, "---\nq: \"say \\\"hi\\\" \\\\ it's\"\nr: 'say \"hi\" \\ it''s'\n---\n");
    // a plain value that YAML would misread is quoted; one that is fine stays plain
    for (value, shown) in [("plain", "plain"), ("2026-12-03", "2026-12-03"), ("- dash", "\"- dash\""), ("a: b", "\"a: b\""), ("yes", "\"yes\""), ("#x", "\"#x\""), ("---", "\"---\"")] {
        let e = expand(&template("---\nk: {{prompt:T}}\n---\n"), Mode::NewNote, &answers(&[value]), &ctx());
        assert_eq!(e.text, format!("---\nk: {shown}\n---\n"), "{value}");
    }
}

// spec: TPL-007, TPL-061
#[test]
fn tpl_007_a_value_cannot_make_front_matter_by_standing_first() {
    let e = made("{{prompt:T}}\nrest\n", &["---\nkey: v\n---"]);
    assert_eq!(crate::markdown::front_matter_lines(&e.text), 0, "{:?}", e.text);
    assert!(e.text.contains("key: v"), "the value is still there");
}

// spec: TPL-007, TPL-061
#[test]
fn tpl_007_the_file_name_loses_what_windows_forbids_and_slashes_and_dots() {
    let name = |pattern: &str, title: &str| {
        let t = template(&format!("---\ntemplate:\n  filename: \"{pattern}\"\n---\n"));
        let mut c = ctx();
        c.title = title.to_string();
        expand(&t, Mode::NewNote, &[], &c).file_name
    };
    assert_eq!(name("{{title}}", "../a/b\\c:d?"), "--a-b-c-d-");
    assert_eq!(name("{{title}}", ""), "Untitled");
    assert_eq!(name("{{title}}", "name. "), "name");
    assert_eq!(name("{{title}}", "..."), "-");
    assert_eq!(name("{{date}} {{title}}", "A|B*C\"D<E>"), "2026-12-03 A-B-C-D-E-");
    assert!(!name("{{title}}", "x/../../y").contains(['/', '\\']), "it cannot leave the folder");
    assert!(!name("{{title}}", "con\u{0}trol\u{7}").contains(|c: char| c.is_control()));
}

// spec: TPL-007, TPL-061
#[test]
fn tpl_007_a_value_in_a_link_a_heading_or_the_body_is_written_for_that_place() {
    // a wiki link: the characters that end it or add an alias are left out
    assert_eq!(made("[[{{prompt:T}}]]", &["a]] [[b|c"]).text, "[[a bc]]");
    // a Markdown link: the text and the target each
    assert_eq!(made("[{{prompt:T}}](https://x/{{prompt:T}})", &["a](b) c"]).text, "[a\\](b) c](https://x/a%5D%28b%29%20c)");
    // a heading: line breaks become spaces, so no heading is added
    assert_eq!(made("## {{prompt:T}}\n", &["A\n# B"]).text, "## A # B\n");
    // the body: as typed
    assert_eq!(made("x {{prompt:T}} y", &["l1\n# l2 [[z]]"]).text, "x l1\n# l2 [[z]] y");
    // outside a link a bracket after a finished link is the body again
    assert_eq!(made("[[a]] {{prompt:T}} [b](c) {{prompt:T}}", &["]]"]).text, "[[a]] ]] [b](c) ]]");
}

// spec: TPL-007
#[test]
fn tpl_007_an_expanded_value_is_never_expanded_again() {
    let e = made("---\ntitle: {{prompt:A}}\n---\n{{prompt:A}} {{prompt:B}}\n", &["{{date}} {{title}} {{prompt:2}} {{cursor}}", "{{selection}}"]);
    assert_eq!(e.text, "---\ntitle: \"{{date}} {{title}} {{prompt:2}} {{cursor}}\"\n---\n{{date}} {{title}} {{prompt:2}} {{cursor}} {{selection}}\n");
    assert_eq!(e.cursor, e.text.len(), "a {{cursor}} that was typed is no cursor");
}

// spec: TPL-062
#[test]
fn tpl_062_the_keys_that_publish_are_dropped_from_a_note_made_from_a_shipped_template() {
    let src = "---\ntemplate-origin: add/one\ntemplate-base: abc\npublish: true\nxwiki:\n  space: S\ntitle: T\n---\nbody\n";
    let t = template(src);
    assert_eq!(t.origin.as_deref(), Some("add/one"));
    assert_eq!(expand(&t, Mode::NewNote, &[], &ctx()).text, "---\ntitle: T\n---\nbody\n", "no origin, no base, no publish, no xwiki");
    // an own template keeps whatever it says, and its keys are the person's
    let own = template("---\npublish: true\ntitle: T\n---\nbody\n");
    assert_eq!(expand(&own, Mode::NewNote, &[], &ctx()).text, "---\npublish: true\ntitle: T\n---\nbody\n");
    // the keys that are dropped are those of the sinks that are installed (their `note_property`), and `publish`: another sink's key goes, a key no sink has stays
    let other = Context { sink_keys: vec!["wiki2".into()], ..ctx() };
    let t = template("---\ntemplate-origin: add/one\npublish: true\nwiki2: true\nxwiki: true\n---\nbody\n");
    assert_eq!(expand(&t, Mode::NewNote, &[], &other).text, "---\nxwiki: true\n---\nbody\n");
    // nothing left of the front matter: no empty block
    let only = template("---\ntemplate-origin: add/one\nxwiki:\n  space: S\n---\nbody\n");
    assert_eq!(expand(&only, Mode::NewNote, &[], &ctx()).text, "body\n");
}

// spec: TPL-065, EXT-153
#[test]
fn tpl_065_the_front_keys_of_a_template_whose_sink_is_off_are_dropped_and_nothing_else_is() {
    let src = "---\ntemplate-origin: add/one\nxwiki: true\npublish: true\nlayout: simple\ntoc: true\ntitle: T\n---\nbody\n";
    let t = template(src);
    // sink on: `off_keys` is empty, only what TPL-062 always drops goes
    assert_eq!(expand(&t, Mode::NewNote, &[], &ctx()).text, "---\nlayout: simple\ntoc: true\ntitle: T\n---\nbody\n");
    // sink off: the template's front keys go as well, and `title` (not named) stays
    let off = Context { off_keys: vec!["layout".into(), "toc".into()], ..ctx() };
    assert_eq!(expand(&t, Mode::NewNote, &[], &off).text, "---\ntitle: T\n---\nbody\n");
    // a template of the person's own is never touched by `off_keys`
    let own = template("---\nlayout: simple\n---\nbody\n");
    assert_eq!(expand(&own, Mode::NewNote, &[], &off).text, "---\nlayout: simple\n---\nbody\n");
}

// spec: TPL-003
#[test]
fn tpl_003_what_the_template_reads_of_the_world_is_only_what_it_names() {
    let r = reads(&template("{{title}} {{date}}"), Mode::NewNote);
    assert_eq!((r.clipboard, r.selection, r.link), (false, false, false));
    let r = reads(&template("{{clipboard}} {{link}}"), Mode::Insert);
    assert_eq!((r.clipboard, r.selection, r.link), (true, false, true));
    assert!(reads(&template("---\ntemplate:\n  filename: \"{{selection}}\"\n---\n"), Mode::NewNote).selection);
    assert!(!reads(&template("---\ntemplate:\n  filename: \"{{selection}}\"\n---\n"), Mode::Insert).selection, "an insertion has no file name");
}

// spec: TPL-003
#[test]
fn tpl_003_the_clock_is_read_in_local_time() {
    let secs = crate::time::days_from_civil(2026, 12, 3) * 86_400 + 12 * 3600 + 34 * 60 + 56;
    let s = Stamp::from_utc(secs);
    let (days, rest) = crate::time::utc_to_local(secs);
    assert_eq!((s.year, s.month, s.day), crate::time::civil_from_days(days));
    assert_eq!((s.hour, s.minute, s.second), ((rest / 3600) as u32, (rest % 3600 / 60) as u32, (rest % 60) as u32));
}

// spec: TPL-089
#[test]
fn tpl_089_a_people_label_asks_once_in_order_of_first_use_and_is_reused_by_label_and_number() {
    let t = template("{{prompt:Topic}}\n{{people:Who}}\n{{prompt:Where|home|office}}\n{{people:Who}} again\n{{people:2}}\n{{people:9}}\n");
    let asked = prompts(&t, Mode::NewNote);
    assert_eq!(asked.iter().map(|p| (p.label.as_str(), p.people)).collect::<Vec<_>>(), [("Topic", false), ("Who", true), ("Where", false)], "asked in the order of first use, once");
    let e = expand(&t, Mode::NewNote, &answers(&["Plans", "[[Ada]]\nBob", "office"]), &ctx());
    assert_eq!(e.text, "Plans\n[[Ada]]\nBob\noffice\n[[Ada]] again\nBob again\n[[Ada]]\nBob\n{{people:9}}\n", "by label and by number (counted with the prompts); an N that names no question stays");
}

// spec: TPL-089
#[test]
fn tpl_089_a_people_placeholder_in_the_front_matter_stays_as_written() {
    let t = template("---\nwho: {{people:Who}}\nlist:\n  - {{people:Who}}\n---\nbody {{prompt:Topic}}\n- {{people:Who}}\n");
    let asked = prompts(&t, Mode::NewNote);
    assert_eq!(asked.iter().map(|p| p.label.as_str()).collect::<Vec<_>>(), ["Topic", "Who"], "the one in the body asks, after the prompt that stands before it");
    let e = expand(&t, Mode::NewNote, &answers(&["x", "[[Ada]]"]), &ctx());
    assert_eq!(e.text, "---\nwho: {{people:Who}}\nlist:\n  - {{people:Who}}\n---\nbody x\n- [[Ada]]\n");
    // in the front matter alone it asks nothing, and nor does one in the file name pattern
    assert!(prompts(&template("---\nwho: {{people:Who}}\n---\nbody\n"), Mode::NewNote).is_empty());
    assert!(prompts(&template("---\ntemplate:\n  filename: \"{{people:Who}}\"\n---\nbody\n"), Mode::NewNote).is_empty());
}

// spec: TPL-068
#[test]
fn tpl_068_each_answer_gets_its_own_line_with_the_prefix_of_the_template_line() {
    let src = "## Attendees\n- {{people:Who}}\n  \nOn {{people:Who}} ok\nlast: {{people:Who}}";
    let e = made(src, &["[[Ada]]\n[[Bob]]\nCy"]);
    assert_eq!(e.text, "## Attendees\n- [[Ada]]\n- [[Bob]]\n- Cy\n  \nOn [[Ada]] ok\nOn [[Bob]] ok\nOn Cy ok\nlast: [[Ada]]\nlast: [[Bob]]\nlast: Cy");
    assert_eq!(made("- {{people:Who}}\r\nend\r\n", &["A\nB"]).text, "- A\r\n- B\r\nend\r\n", "the line ending of the template line is kept");
    assert_eq!(made("- {{people:Who}}\n", &["[[Ada]]"]).text, "- [[Ada]]\n", "one answer is one line");
}

// spec: TPL-068
#[test]
fn tpl_068_no_answer_leaves_the_whole_line_out() {
    assert_eq!(made("## Attendees\n- {{people:Who}}\n\n## Notes\n", &[""]).text, "## Attendees\n\n## Notes\n", "no empty line and no bare prefix");
    assert_eq!(made("a\n- {{people:Who}}", &[""]).text, "a\n", "also as the last line");
    assert_eq!(made("a\n- {{people:Who}}\nb\n", &[]).text, "a\nb\n", "an unanswered question is the same as no answer");
}

// spec: TPL-067
#[test]
fn tpl_067_a_typed_name_with_link_characters_is_escaped() {
    assert_eq!(super::escape::plain_name("  Ada [[Evil]] | x  "), "Ada \\[\\[Evil\\]\\] | x");
    assert_eq!(super::escape::plain_name("# Heading"), "\\# Heading");
    assert_eq!(super::escape::plain_name("- item"), "\\- item");
    assert_eq!(super::escape::plain_name("1. one"), "1\\. one");
    assert_eq!(super::escape::plain_name("two\nlines"), "two lines", "one line");
    assert_eq!(super::escape::plain_name("Ada Lovelace"), "Ada Lovelace", "an ordinary name is not changed");
}

// spec: TPL-069
#[test]
fn tpl_069_the_guide_meeting_template_uses_the_people_placeholder() {
    let guide = include_str!("../../docs/userguide/Templates.md");
    assert!(guide.contains("- {{people:Attendees}}"), "the meeting example asks for the attendees as people");
    assert!(!guide.contains("{{prompt:Who}}"), "no example is left with the plain question for people");
}

/// `text` expanded as a new note's body on the date `(y, m, d)` with the week starting on Monday or Sunday.
fn on_day(text: &str, (y, m, d): (i32, u32, u32), monday: bool) -> String {
    let c = Context { now: Stamp { year: y, month: m, day: d, hour: 9, minute: 5, second: 7 }, week_monday: monday, ..ctx() };
    expand(&template(text), Mode::NewNote, &[], &c).text
}

// spec: TPL-070
#[test]
fn tpl_070_the_week_letters_at_year_boundaries() {
    let name = |date| on_day("{{date:GGGG}}-W{{date:WW}}", date, true);
    assert_eq!(name((2026, 12, 31)), "2026-W53");
    assert_eq!(name((2027, 1, 1)), "2026-W53", "the first of January belongs to the week of its Thursday");
    assert_eq!(name((2027, 1, 4)), "2027-W01");
    assert_eq!(name((2024, 12, 30)), "2025-W01", "the last days of a year can be week 1 of the next");
    assert_eq!(name((2021, 1, 3)), "2020-W53");
    assert_eq!(name((2026, 12, 12)), "2026-W50");
    assert_eq!(name((2026, 1, 1)), "2026-W01");
    assert_eq!(on_day("{{date:GGGG}}", (950, 6, 1), true), "0950", "the year has four digits");
}

// spec: TPL-070
#[test]
fn tpl_070_the_week_number_ignores_the_week_start_setting() {
    for day in [(2026, 12, 13), (2026, 12, 14), (2027, 1, 1), (2024, 12, 29)] {
        let both = (on_day("{{date:GGGG}}-W{{date:WW}}", day, true), on_day("{{date:GGGG}}-W{{date:WW}}", day, false));
        assert_eq!(both.0, both.1, "{day:?}: the ISO count starts on Monday whatever the setting says");
    }
    assert_eq!(on_day("{{date:WW}}", (2026, 12, 13), false), "50", "a Sunday is the last day of its ISO week");
}

// spec: TPL-070, TPL-003
#[test]
fn tpl_070_a_format_with_other_letters_keeps_them() {
    assert_eq!(on_day("{{date:YYYY-[W]WW G W}}", (2026, 12, 3), true), "2026-[W]49 G W", "a single G or W stays as it is");
    assert_eq!(on_day("{{date:GGGG/WW YY}}", (2026, 12, 3), true), "2026/49 26");
}

// spec: TPL-087
#[test]
fn tpl_087_the_week_placeholders_give_the_first_and_last_day_by_the_setting() {
    let range = "{{week:start}} – {{week:end}}";
    assert_eq!(on_day(range, (2026, 12, 12), true), "2026-12-07 – 2026-12-13", "Monday first");
    assert_eq!(on_day(range, (2026, 12, 12), false), "2026-12-06 – 2026-12-12", "Sunday first");
    assert_eq!(on_day(range, (2026, 12, 7), true), "2026-12-07 – 2026-12-13", "a Monday starts its own week");
    assert_eq!(on_day(range, (2026, 12, 13), true), "2026-12-07 – 2026-12-13", "a Sunday ends its week");
    assert_eq!(on_day(range, (2026, 12, 13), false), "2026-12-13 – 2026-12-19", "a Sunday starts its own week when weeks start on Sunday");
    assert_eq!(on_day(range, (2026, 12, 31), true), "2026-12-28 – 2027-01-03", "a week across the year's end");
    assert_eq!(on_day(range, (2024, 3, 1), true), "2024-02-26 – 2024-03-03", "a week across a leap day");
}

// spec: TPL-087
#[test]
fn tpl_087_a_week_placeholder_takes_a_format_and_anything_else_stays_as_written() {
    assert_eq!(on_day("{{week:start:DD.MM.}}|{{week:end:YY/MM/DD HH:mm}}", (2026, 12, 12), true), "07.12.|26/12/13 09:05");
    assert_eq!(on_day("{{week:start:}}", (2026, 12, 12), true), "2026-12-07", "an empty format is the default one");
    assert_eq!(on_day("{{week:middle}} {{week:}} {{week}}", (2026, 12, 12), true), "{{week:middle}} {{week:}} {{week}}");
}

// spec: TPL-106, PPL-042
#[test]
fn tpl_106_a_group_picked_for_the_attendee_list_goes_in_as_a_quote_with_open_ticks() {
    let e = made("> [!attendees]\n> - [ ] {{people:Who}}\n\nEnd\n", &["> [!group] [[T]]\n> - [[A]]\n[[Cy]]"]);
    assert_eq!(e.text, "> [!attendees]\n> > [!group] [[T]]\n> > - [ ] [[A]]\n> - [ ] [[Cy]]\n\nEnd\n");
}

// spec: PPL-080
#[test]
fn ppl_080_a_group_on_a_tick_line_is_the_block_with_open_boxes_in_the_place_of_the_marker() {
    // the break: in `group_on_marker_line` return None when `marks.trim().is_empty()`
    let group = ["> [!group] [[T]]\n> - [[A]]\n> - [[B]]"];
    for marker in ["- [ ] ", "* [ ] ", "+ [ ] "] {
        let e = made(&format!("{marker}{{{{people:Who}}}}\n"), &group);
        assert_eq!(e.text, "> [!group] [[T]]\n> - [ ] [[A]]\n> - [ ] [[B]]\n", "{marker}");
    }
    assert_eq!(made("- {{people:Who}}\n", &group).text, "> [!group] [[T]]\n> - [[A]]\n> - [[B]]\n", "no box, no boxes");
    assert_eq!(made("- [ ] {{people:Who}}\n", &["[[Cy]]"]).text, "- [ ] [[Cy]]\n", "a person keeps the line");
    assert_eq!(made("- [ ] {{people:Who}}\n", &["> [!group] [[T]]"]).text, "> [!group] [[T]]\n", "a group with no members");
}

// spec: PPL-080, TPL-106
#[test]
fn ppl_080_a_block_with_boxes_in_an_attendee_list_has_one_box_on_each_line() {
    // the break: in `group_lines` write `{person}` without stripping its "[ ] "
    let e = made("> [!attendees]\n> - [ ] {{people:Who}}\n", &["> [!group] [[T]]\n> - [ ] [[A]]"]);
    assert_eq!(e.text, "> [!attendees]\n> > [!group] [[T]]\n> > - [ ] [[A]]\n");
}
