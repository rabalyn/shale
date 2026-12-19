//! EXT-159, XWIKI-190: the gate takes out every comment a sink could send (#1460): also one that the check line would close, one that looks like Shale's own marker, one
//! that a backtick of another comment hid, and it refuses a drawing of the Excalidraw plugin. Every test looks for the secret word in everything that would be sent.

use super::stripped::{gate, gate_file, scan_view, value};
use crate::markdown::comments::{find, notices, unclosed};
use crate::sink_doc::{build, FileTarget, Targets};

struct NoTargets;

impl Targets for NoTargets {
    fn page(&mut self, _: &str) -> Option<String> {
        None
    }

    fn file(&mut self, _: &str) -> Option<FileTarget> {
        None
    }

    fn drawn(&mut self, _: u32) -> bool {
        false
    }
}

const CHECK: &str = "<!-- shale: check 1 sha256-64 a=0123456789abcdef -->";
const CUT: &str = "<!-- shale: check 1 sha256-64 a=0123456789";

/// Everything a sink could be sent of `note`: the gated text, the tree as JSON, or the words of the refusal; the secret must be in none of it.
fn payloads(note: &str) -> Vec<String> {
    let tree = serde_json::to_string(&build(note, &[], &mut NoTargets).doc).unwrap();
    match gate(note) {
        Ok(g) => vec![g.text, tree],
        Err(why) => vec![why, tree],
    }
}

fn assert_no_secret(note: &str) {
    for p in payloads(note) {
        assert!(!p.contains("SECRET"), "SECRET in {p:?} of {note:?}");
    }
}

// spec: EXT-159
#[test]
fn ext_159_the_check_line_does_not_close_a_comment_that_the_note_leaves_open() {
    for (name, note) in
        [("whole", format!("a <!-- SECRET\nmore SECRET\n{CHECK}\nafter\n")), ("cut", format!("a <!-- SECRET\nmore SECRET\n{CUT}")), ("glued", format!("a <!-- SECRET {CHECK}")), ("whole and %%", format!("a %% SECRET\n{CHECK}\nafter %% \n"))]
    {
        let refused = gate(&note);
        if name == "whole and %%" {
            // closed by the later %% of the note itself: a comment, taken out
            assert!(refused.is_ok_and(|g| !g.text.contains("SECRET")), "{name}");
            continue;
        }
        let why = refused.unwrap_err();
        assert!(why.contains("never closed") && !why.contains("SECRET"), "{name}: {why}");
        assert_no_secret(&note);
    }
    // the line is the line of the original; a glued check line shifts them, so then it is not named
    assert!(gate(&format!("x\n<!-- SECRET\n{CHECK}\n")).unwrap_err().contains("line 2"));
    assert!(!gate(&format!("a <!-- SECRET {CHECK}")).unwrap_err().contains("line"));
    // a check line that closes nothing is still taken out
    assert_eq!(gate(&format!("a\n{CHECK}\n")).unwrap().text.trim_end(), "a");
}

/// The words after `<!--` that look like Shale's own markers.
const OWN: [&str; 11] = ["shale is too slow, ask Tom", "shale: x", "Shale x", "/shale x", "dataflow:x", "shale-table cols=1", "shale", "dataflow:begin", "shale: mine", "/shale: mine", "/ Shale: mine"];

// spec: EXT-159
#[test]
fn ext_159_an_html_comment_that_looks_like_a_marker_of_shale_is_a_comment_here_closed_or_not_and_over_lines() {
    for w in OWN {
        let closed = format!("a <!-- {w} SECRET --> b\n");
        let g = gate(&closed).unwrap_or_else(|e| panic!("{w}: {e}"));
        assert_eq!(g.text, "a  b\n", "{w}");
        assert_eq!(gate(&format!("a <!-- {w}\nSECRET -->\nb\n")).unwrap().text, "a \n\nb\n", "{w}");
        let first = format!("<!--{w} SECRET-->\nb\n");
        if crate::own::output::is_marker_line(first.lines().next().unwrap_or_default()) {
            // first on its line, `<!--shale: mine …-->` is an opening marker of a version in any spacing and tail (OWN-020), here without its partner: refused, nothing is sent
            let why = gate(&first).unwrap_err();
            assert!(why.contains("without its partner") && !why.contains("SECRET"), "{w}: {why}");
        } else {
            assert_eq!(gate(&first).unwrap().text, "\nb\n", "{w}: no blank needed after the sign");
        }
        for open in [format!("a <!-- {w} SECRET\n"), format!("a <!-- {w}\nSECRET\nmore\n")] {
            let why = gate(&open).unwrap_err();
            assert!(why.contains("never closed") && !why.contains("SECRET"), "{w}: {why}");
        }
        assert_no_secret(&closed);
        assert_no_secret(&format!("a <!-- {w} SECRET"));
    }
    // the markers of a version, inside a line of text, are no markers: they go (the scan of #1461 reads `<!-- /shale: mine -->` as one)
    assert_eq!(gate("x <!-- shale: mine --> y <!-- /shale: mine --> z\n").unwrap().text, "x  y  z\n");
    // a table's size line goes as well, and the table is the same table
    let table = "<!-- shale-table cols=1 SECRET -->\n| a |\n|---|\n| 1 |\n";
    assert_eq!(gate(table).unwrap().text, "\n| a |\n|---|\n| 1 |\n");
    assert_no_secret(table);
    // the five markers of the thesis export stay, with their blanks as they are
    for m in ["bibliography", "list-of-figures", "list-of-tables", "list-of-abbreviations", "list-of-glossary"] {
        for line in [format!("<!-- shale: {m} -->"), format!("  <!--   shale:   {m}  -->  ")] {
            let note = format!("a\n\n{line}\n\nb\n");
            assert_eq!(gate(&note).unwrap().text, note, "{line:?}");
        }
    }
    // but not when something else is on the line
    assert_eq!(gate("<!-- shale: bibliography --> %% SECRET %%\n").unwrap().text, " \n", "a marker with anything else on its line is a comment");
}

// spec: EXT-159
#[test]
fn ext_159_a_sign_in_code_stays_byte_for_byte_and_a_note_with_the_mark_character_is_the_same_note() {
    let code = "a `<!-- shale: CODE --> %% CODE %%` b\n\n```\n<!-- dataflow:x CODE -->\n%% CODE\n```\n\n~~~\n<!-- shale-table CODE\n~~~\n";
    assert_eq!(gate(code).unwrap().text, code);
    // a note that holds the first mark character: another one is taken, and nothing of the note changes
    for with in ["\u{E000}", "\u{E000}\u{E001}\u{E002}\u{E003}"] {
        let note = format!("x {with} <!-- shale: SECRET --> y\n`<!-- shale: CODE -->` {with}\n");
        assert_eq!(gate(&note).unwrap().text, format!("x {with}  y\n`<!-- shale: CODE -->` {with}\n"));
    }
    // a note that holds every mark character cannot be told, and is refused with words
    let all: String = ('\u{E000}'..='\u{E007}').collect();
    let why = gate(&format!("{all} <!-- shale: SECRET -->")).unwrap_err();
    assert!(!why.contains("SECRET"), "{why}");
}

// spec: EXT-159
#[test]
fn ext_159_a_backtick_in_one_comment_does_not_hide_the_next_and_the_gate_repeats_until_none_is_left() {
    let note = "%% ` %% x %%SECRET%% `y`\n";
    let g = gate(note).unwrap();
    assert_eq!(g.text, " x  `y`\n");
    assert_no_secret(note);
    // the same through an HTML comment, and over three rounds
    let note = "<!-- ` --> x <!-- SECRET --> `y` <!-- ` --> z %%SECRET%% `w`\n";
    assert_no_secret(note);
    if let Ok(g) = gate(note) {
        // the postcondition: the strict scan finds none and none is open
        let (view, _) = scan_view(&g.text).unwrap();
        assert!(find(&view).is_empty() && unclosed(&view).is_none(), "{view:?}");
    }
}

// spec: EXT-159
#[test]
fn ext_159_a_drawing_of_the_excalidraw_plugin_is_refused_as_a_note() {
    let drawing = "---\n\nexcalidraw-plugin: parsed\n---\n# Excalidraw Data\n\n## Text Elements\n%%\nSECRET\n## Drawing\n```compressed-json\nSECRET\n```\n%%\n";
    let why = gate(drawing).unwrap_err();
    assert!(why.contains("Excalidraw") && !why.contains("SECRET"), "{why}");
    assert!(gate_file(drawing).is_err());
    let built = build(drawing, &[], &mut NoTargets);
    assert!(built.doc.blocks.is_empty() && !serde_json::to_string(&built.doc).unwrap().contains("SECRET"), "{:?}", built.doc);
    // a note that only names the plugin in its text is a note
    assert!(gate("excalidraw-plugin is a nice thing\n").is_ok());
}

// spec: EXT-159
#[test]
fn ext_159_the_file_form_refuses_a_note_whose_properties_hold_a_comment_sign_with_the_line() {
    let note = "---\ntitle: T\nstatus: x %%SECRET%% y\n---\nbody\n";
    let why = gate_file(note).unwrap_err();
    assert!(why.starts_with("line 3 of its properties") && !why.contains("SECRET"), "{why}");
    assert!(gate_file("---\ntitle: T <!-- SECRET -->\n---\nbody\n").unwrap_err().contains("line 2"));
    // the block form reads the value without the comment; the file form without a sign in the properties is the note
    assert!(gate(note).is_ok());
    assert_eq!(gate_file("---\ntitle: T\n---\nbody %%SECRET%%\n").unwrap().text, "---\ntitle: T\n---\nbody \n");
}

// spec: EXT-159
#[test]
fn ext_159_a_value_of_the_properties_without_comments_or_none_when_a_sign_never_closes() {
    assert_eq!(value("T %%SECRET%% <!-- shale: SECRET --> end").as_deref(), Some("T   end"));
    assert_eq!(value("Plan <!-- ask Tom"), None);
    assert_eq!(value("a %% b"), None);
    assert_eq!(value("`<!-- shale: CODE -->`").as_deref(), Some("`<!-- shale: CODE -->`"));
}

/// The pieces of the notes of the next test: a line, or a few lines, each with the words that must not leave (`SECRET`) or must stay (`WORD`, `CODEn`).
const PIECES: [&str; 18] = [
    "a %%SECRET%% b",
    "a <!-- SECRET --> b",
    "a %% SECRET",
    "a <!-- SECRET",
    "<!-- shale: mine -->\nSECRET %% open <!--\n<!-- /shale: mine -->",
    CHECK,
    CUT,
    "text <!-- shale: check 1 sha256-64 a=0123456789abcdef -->",
    "```\n%% CODE1 %% <!-- CODE1 -->\n```",
    "`%% CODE2 %%` and `<!-- CODE2 -->`",
    "<!-- shale: bibliography -->",
    "<!-- shale-table SECRET -->",
    "<!-- shale: SECRET stuff -->",
    "%% ` %% x %%SECRET%% `y`",
    "WORD",
    "```\n<!-- shale: CODE3 -->\n```",
    "`<!-- dataflow:x CODE4 -->`",
    "<!-- dataflow:begin SECRET -->",
];

/// Every ordered sequence of one to three pieces, joined by line breaks.
fn sequences() -> Vec<Vec<usize>> {
    let n = PIECES.len();
    let mut out: Vec<Vec<usize>> = (0..n).map(|i| vec![i]).collect();
    for len in 2..=3 {
        let before = out.iter().filter(|s| s.len() == len - 1).cloned().collect::<Vec<_>>();
        for s in before {
            for i in 0..n {
                out.push([s.clone(), vec![i]].concat());
            }
        }
    }
    out
}

// spec: EXT-159, XWIKI-190
#[test]
fn ext_159_notes_put_together_from_pieces_are_refused_or_leave_no_secret_in_any_payload_and_keep_the_plain_words() {
    let (mut refused, mut passed) = (0, 0);
    let total = sequences().len();
    for seq in sequences() {
        // a cut check line is the end of a note: anywhere else it is a line of a note that was cut in two. Two pieces with an open `%%` (or one together with the
        // backtick piece) are not looked at: the second `%%` closes the first, which is one comment, and what lies between the two is then visible text (its SECRET stays, rightly)
        let times = |piece: usize| seq.iter().filter(|i| **i == piece).count();
        if seq.iter().take(seq.len() - 1).any(|i| PIECES[*i] == CUT) || times(2) > 1 || (times(2) > 0 && times(13) > 0) {
            continue;
        }
        let note = seq.iter().map(|i| PIECES[*i]).collect::<Vec<_>>().join("\n");
        // (an open `%%` is closed by the next `%%` of a later piece: such a note may pass, as one long comment, or be refused)
        let opens = seq.iter().any(|i| *i == 2 || *i == 3);
        let result = gate(&note);
        assert!(opens || result.is_ok(), "{note:?}: {result:?}");
        for p in payloads(&note) {
            assert!(!p.contains("SECRET"), "SECRET in {p:?} of {note:?}");
        }
        let Ok(g) = result else {
            refused += 1;
            continue;
        };
        passed += 1;
        let (view, _) = scan_view(&g.text).unwrap();
        assert!(find(&view).is_empty() && unclosed(&view).is_none() && notices(&view, "").is_empty(), "a comment is left, open or holding another in {:?} of {note:?}", g.text);
        if !opens {
            for word in ["WORD", "CODE1", "CODE2", "CODE3", "CODE4"] {
                assert_eq!(g.text.contains(word), note.contains(word), "{word} of {note:?} became {:?}", g.text);
            }
        }
    }
    // (the notes with a cut line that is not the last are not looked at)
    assert!(refused > 0 && passed > refused, "a gate that refuses everything, or nothing, fails: {refused} refused, {passed} passed of {total}");
}

// spec: EXT-159, XWIKI-190
#[test]
fn ext_159_a_strip_that_joins_text_into_a_marker_like_comment_gets_its_mark_in_the_next_round() {
    // fail with a single call of `marked` before the loop: after the first round `<!-- shale … -->` is unmarked text, which the scan takes for a marker of Shale's own
    for w in ["shale", "/shale", "dataflow:x"] {
        assert_eq!(gate(&format!("a <!%%x%%-- {w} SECRET --> b\n")).unwrap().text, "a  b\n", "{w}");
        assert_eq!(gate(&format!("a <!%%x%%-- {w}\nSECRET -->\nb\n")).unwrap().text, "a \n\nb\n", "{w}");
        assert_no_secret(&format!("a <!%%x%%-- {w} SECRET --> b\n"));
        assert_no_secret(&format!("a <!%%x%%-- {w}\nSECRET -->\nb\n"));
        // the same never closed: refused, and the words do not name the text
        let open = format!("a <!%%x%%-- {w} SECRET\n");
        let why = gate(&open).unwrap_err();
        assert!(why.contains("never closed") && !why.contains("SECRET"), "{w}: {why}");
        assert_no_secret(&open);
    }
}

// spec: EXT-159
#[test]
fn ext_159_a_pair_of_percent_signs_that_a_round_joins_is_a_comment_and_one_that_stays_open_refuses() {
    // these two hold with a single `marked` as well (no `shale` comment is formed): the first round leaves `%%SECRET%% KEEP`, which the next takes out
    let joined = "%<!--x-->%SECRET%<!--y-->% KEEP";
    assert_eq!(gate(joined).unwrap().text, " KEEP");
    assert_no_secret(joined);
    // the last `%%` is open in the very first round: refused before anything is stripped
    let open = "%<!--x-->%SECRET%%";
    let why = gate(open).unwrap_err();
    assert!(why.contains("never closed") && !why.contains("SECRET"), "{why}");
    assert_no_secret(open);
}

// spec: EXT-159
#[test]
fn ext_159_a_byte_order_mark_does_not_hide_the_properties_or_the_drawing_and_the_lines_count_without_it() {
    let bom = "\u{feff}";
    // the block form: the properties are properties, with their YAML comments cut, and no page text
    let note = format!("{bom}---\ntitle: T # SECRET\n---\nbody\n");
    let built = build(&note, &[], &mut NoTargets);
    assert_eq!(built.doc.title.as_deref(), Some("T"));
    assert_eq!(built.doc.blocks.len(), 1, "{:?}", built.doc.blocks);
    assert_no_secret(&note);
    // the file form sends the text without the mark
    assert_eq!(gate_file(&format!("{bom}---\ntitle: T\n---\nbody\n")).unwrap().text, "---\ntitle: T\n---\nbody\n");
    // a drawing of the Excalidraw plugin, and the line of a comment sign in the properties, are found as without the mark
    assert!(gate(&format!("{bom}---\nexcalidraw-plugin: parsed\n---\n%%\nSECRET\n%%\n")).unwrap_err().contains("Excalidraw"));
    let why = gate_file(&format!("{bom}---\ntitle: T\nstatus: %%SECRET%%\n---\nbody\n")).unwrap_err();
    assert!(why.starts_with("line 3 of its properties") && !why.contains("SECRET"), "{why}");
    assert!(gate(&format!("{bom}a\n<!-- SECRET\n")).unwrap_err().contains("line 2"));
}

// spec: EXT-159, XWIKI-190
#[test]
fn ext_159_a_comment_that_holds_a_less_than_sign_bang_that_nothing_closes_is_refused_with_the_line_in_both_forms() {
    // each fails without the `holds_opener` check of `strict` (the `Refusal::Holds` return): the comment ends at its first end, and the rest is visible text
    for (note, line) in [
        ("a <!-- a <!-- b --> SECRET -->\n", Some(1)),
        ("x\n<!-- a\n<!-- b -->\nSECRET -->\n", Some(2)),
        ("<!-- a\n<!-- shale: bibliography -->\nSECRET -->\n", Some(1)),
        ("<!-- a\n<!-- shale-list -->\nSECRET -->\n", Some(1)),
        ("<!-- a\n<!-- dataflow:begin x -->\nSECRET -->\n", Some(1)),
        ("%% a <!-- b %% SECRET -->\n", Some(1)),
        // below a block of the person's version: the line is the line of the original
        ("<!-- shale: mine -->\nv1\nv2\n<!-- /shale: mine -->\nz <!-- a <!-- b --> SECRET -->\n", Some(5)),
        // it forms only when the first round has taken `%%x%%` out: no line of the original
        ("<!%%x%%-- a <!%%y%%-- b --> SECRET -->\n", None),
    ] {
        for why in [gate(note).unwrap_err(), gate_file(note).unwrap_err()] {
            assert!(why.contains("holds") && !why.contains("SECRET") && !why.contains("never closed"), "{note:?}: {why}");
            match line {
                Some(n) => assert!(why.contains(&format!("in line {n} ")), "{note:?}: {why}"),
                None => assert!(!why.contains("in line"), "{note:?}: {why}"),
            }
        }
        assert_eq!(value(&note.replace('\n', " ")), None, "{note:?}: a value is refused too");
        assert_no_secret(note);
    }
}

// spec: EXT-159
#[test]
fn ext_159_what_a_comment_may_hold_stays_allowed() {
    // a `<!--` that is closed inside a `%%` comment, shapes in code, comments side by side
    assert_eq!(gate("a %% a <!-- x --> b %% c\n").unwrap().text, "a  c\n");
    assert_eq!(gate("<!-- a --> <!-- b -->\n").unwrap().text, " \n");
    assert_eq!(gate("<!-- a -->\n<!-- b -->\nCODE\n").unwrap().text, "\n\nCODE\n");
    let code = "`<!-- a <!-- b --> CODE` x\n\n```\n<!-- a <!-- b -->\nCODE -->\n```\n";
    assert_eq!(gate(code).unwrap().text, code);
    assert_eq!(value("T <!-- a --> <!-- b -->").as_deref(), Some("T"));
}

// spec: EXT-159, XWIKI-190
#[test]
fn ext_159_a_percent_pair_held_back_by_the_scan_is_refused_with_the_line() {
    // `unclosed` reports the held-back shapes of #1461; the gate refuses them: fails without the `unclosed` call of `strict` reading them
    let same_line = "%%a%% SECRET %% tail\n";
    let why = gate(same_line).unwrap_err();
    assert!(why.contains("in line 1 ") && why.contains("never closed") && !why.contains("SECRET"), "{why}");
    let block = "a\n%%\nx\n%%\nSECRET\n%%\n";
    let why = gate(block).unwrap_err();
    assert!(why.contains("in line 6 ") && !why.contains("SECRET"), "{why}");
    assert!(gate_file(block).is_err());
    assert_no_secret(same_line);
    assert_no_secret(block);
}
