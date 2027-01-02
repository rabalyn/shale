//! The merge of a template's front matter into a note (TPL-076 to TPL-079): the pure function `plan`, `decide` and `apply`.

use super::merge::{self, Choice, Decision, Kept, Owned};

fn owned() -> Owned {
    let mut o = Owned::default();
    ["acc", "tid", "hash"].iter().for_each(|k| o.key(k, "Zammad"));
    o.prefix("xw-", "XWiki");
    o.key("xwiki", "XWiki");
    o.key("message-id", "Shale");
    o
}

/// The note after the merge when every asked key is decided as `choices` say.
fn merged(note: &str, template: &str, choices: &[Choice]) -> String {
    let plan = merge::plan(note, template, &owned());
    merge::apply(note, &plan, &merge::decide(plan.asks.len(), choices))
}

// spec: TPL-076
#[test]
fn tpl_076_no_front_matter_in_the_note_adds_the_templates_keys_at_the_top() {
    let plan = merge::plan("Body\n", "---\ntags: [a]\nstatus: open\n---\n", &Owned::default());
    assert_eq!(plan.added, ["tags", "status"]);
    assert!(plan.asks.is_empty() && plan.kept.is_empty() && plan.same.is_empty());
    assert_eq!(merge::apply("Body\n", &plan, &[]), "---\ntags:\n  - a\nstatus: open\n---\nBody\n");
    // a template whose keys all exist changes nothing, and a note with no front matter gets none
    let none = merge::plan("Body\n", "", &Owned::default());
    assert!(none.added.is_empty() && none.asks.is_empty() && none.same.is_empty() && none.kept.is_empty());
    assert_eq!(merge::apply("Body\n", &none, &[]), "Body\n");
}

// spec: TPL-076
#[test]
fn tpl_076_a_missing_key_is_added_and_an_equal_one_is_left_untouched() {
    let note = "---\ntitle: X\ntags: [a, b]\n---\nB\n";
    let template = "---\nTitle: X\ntags:\n  - a\n  - b\nstatus: open\n---\n";
    let plan = merge::plan(note, template, &Owned::default());
    assert_eq!((plan.same.clone(), plan.added.clone()), (vec!["Title".to_string(), "tags".to_string()], vec!["status".to_string()]), "same values are compared as parsed values, not as text");
    assert!(plan.asks.is_empty());
    assert_eq!(merge::apply(note, &plan, &[]), "---\ntitle: X\ntags: [a, b]\nstatus: open\n---\nB\n", "the equal keys keep their lines as they were");
}

// spec: TPL-076
#[test]
fn tpl_076_an_empty_value_is_missing_in_the_note_and_says_nothing_in_the_template() {
    let note = "---\na:\nb: kept\n---\n";
    let plan = merge::plan(note, "---\na: filled\nb:\nc:\n---\n", &Owned::default());
    assert_eq!((plan.added.clone(), plan.same.clone()), (vec!["a".to_string(), "c".to_string()], vec!["b".to_string()]));
    assert!(plan.asks.is_empty());
    assert_eq!(merge::apply(note, &plan, &[]), "---\na: filled\nb: kept\nc:\n---\n");
}

// spec: TPL-076
#[test]
fn tpl_076_the_template_and_capture_blocks_are_never_copied() {
    let template = "---\ntemplate:\n  kind: insert\ncapture:\n  target: journal\ntemplate-origin: x/y\ntemplate-base: abc\nTemplate-Base: def\ntags: [t]\n---\n";
    let plan = merge::plan("---\ntitle: X\n---\n", template, &Owned::default());
    assert_eq!(plan.added, ["tags"]);
    assert!(plan.asks.is_empty() && plan.kept.is_empty() && plan.same.is_empty());
    let text = merge::apply("---\ntitle: X\n---\n", &plan, &[]);
    assert!(!text.contains("template") && !text.contains("capture") && !text.contains("target"), "{text}");
}

// spec: TPL-076
#[test]
fn tpl_076_a_value_is_written_as_one_safe_scalar() {
    let template = "---\nname: \"Ada: Lovelace\"\ndue: 2026-12-12\ntags:\n  - \"x: y\"\n  - plain\n---\n";
    let text = merged("B\n", template, &[]);
    assert_eq!(text, "---\nname: \"Ada: Lovelace\"\ndue: 2026-12-12\ntags:\n  - \"x: y\"\n  - plain\n---\nB\n");
    // and it reads back as the same values: merging it again changes nothing
    let again = merge::plan(&text, template, &Owned::default());
    assert!(again.added.is_empty() && again.asks.is_empty(), "{again:?}");
}

// spec: TPL-078
#[test]
fn tpl_078_differing_keys_are_asked_in_the_order_of_the_template_and_decided_one_by_one() {
    let note = "---\nstatus: open\nowner: Ada\nsame: x\n---\nB\n";
    let template = "---\nowner: Bob\nsame: x\nstatus: done\n---\n";
    let plan = merge::plan(note, template, &owned());
    assert_eq!(plan.asks.iter().map(|a| a.key.as_str()).collect::<Vec<_>>(), ["owner", "status"]);
    let q = plan.questions();
    assert_eq!((q[0].old.as_str(), q[0].new.as_str(), q[0].is_list), ("Ada", "Bob", false));
    assert_eq!(merged(note, template, &[Choice::Overwrite, Choice::Keep]), "---\nstatus: open\nowner: Bob\nsame: x\n---\nB\n");
    assert_eq!(merged(note, template, &[Choice::Keep, Choice::Overwrite]), "---\nstatus: done\nowner: Ada\nsame: x\n---\nB\n");
    assert_eq!(merged(note, template, &[]), note, "no answer keeps everything");
}

// spec: TPL-078
#[test]
fn tpl_078_the_choices_are_in_order_and_add_is_for_a_list() {
    assert_eq!(merge::choices(false), [Choice::Keep, Choice::Overwrite, Choice::KeepRest, Choice::OverwriteRest]);
    assert_eq!(merge::choices(true), [Choice::Keep, Choice::Overwrite, Choice::Add, Choice::KeepRest, Choice::OverwriteRest]);
}

// spec: TPL-078
#[test]
fn tpl_078_the_rest_choices_decide_the_key_they_are_chosen_at_and_every_key_after_it() {
    use Decision::{Keep, Overwrite};
    assert_eq!(merge::decide(3, &[Choice::Overwrite, Choice::KeepRest]), [Overwrite, Keep, Keep]);
    assert_eq!(merge::decide(3, &[Choice::Keep, Choice::OverwriteRest]), [Keep, Overwrite, Overwrite]);
    assert_eq!(merge::decide(2, &[Choice::OverwriteRest]), [Overwrite, Overwrite]);
    assert_eq!(merge::decide(2, &[]), [Keep, Keep]);
    assert_eq!(merge::decide(0, &[Choice::Add]), Vec::<Decision>::new());
    // a list is overwritten as a whole by "Overwrite all the rest"
    let note = "---\ntags: [a]\nstatus: open\n---\n";
    let template = "---\ntags: [b]\nstatus: done\n---\n";
    assert_eq!(merged(note, template, &[Choice::OverwriteRest]), "---\ntags: [b]\nstatus: done\n---\n");
    assert_eq!(merged(note, template, &[Choice::KeepRest]), note);
}

// spec: TPL-078
#[test]
fn tpl_078_the_summary_line_names_added_same_and_kept_keys() {
    let note = "---\ntitle: X\ncreated: 2026-01-01\ntid: 1\n---\n";
    let template = "---\ntitle: X\ncreated: 2026-12-12\ntid: 2\nstatus: open\n---\n";
    let plan = merge::plan(note, template, &owned());
    assert_eq!(plan.summary(), "Added: status · Same: title · Kept: created (2026-01-01), tid (owned by Zammad)");
    assert_eq!(merge::plan("---\ntitle: X\n---\n", "---\ntitle: X\n---\n", &owned()).summary(), "Same: title");
    assert_eq!(merge::plan("B\n", "---\ncreated: 2026-12-12\n---\n", &owned()).summary(), "Kept: created");
}

// spec: TPL-078
#[test]
fn tpl_078_the_texts_are_in_the_i18n_tables_in_english_and_german() {
    let keys = [
        "tpl-merge-title",
        "tpl-merge-title-capture",
        "tpl-merge-header",
        "tpl-merge-field",
        "tpl-merge-keep",
        "tpl-merge-overwrite",
        "tpl-merge-add",
        "tpl-merge-keep-rest",
        "tpl-merge-overwrite-rest",
        "tpl-merge-empty",
        "tpl-merge-added",
        "tpl-merge-same",
        "tpl-merge-kept",
        "tpl-merge-kept-created",
        "tpl-merge-kept-created-undated",
        "tpl-merge-kept-owned",
        "tpl-merge-owner-shale",
        "tpl-merge-closed",
    ];
    let (mut en, mut de) = (crate::i18n::I18n::embedded(), crate::i18n::I18n::embedded());
    de.select("de");
    en.select("en");
    // a message with a `{ $name }` is a key itself while one of its names is missing: every name is given
    let args = [("template", "T"), ("title", "T"), ("i", "1"), ("n", "2"), ("key", "k"), ("old", "o"), ("new", "n"), ("keys", "ks"), ("date", "d"), ("owner", "w")];
    for key in keys {
        assert_ne!(en.tr_args(key, &args), key, "{key} has an English text");
        assert_ne!(de.tr_args(key, &args), key, "{key} has a German text");
    }
    assert_eq!(en.tr_args("tpl-merge-header", &[("title", "Insert \"Snip\""), ("i", "2"), ("n", "3")]), "Insert \"Snip\" · key 2 of 3 that differ");
    assert_eq!(en.tr_args("tpl-merge-field", &[("key", "tags"), ("old", "[a]"), ("new", "[b]")]), "tags: keep [a] or use [b]?");
    assert_ne!(de.tr("tpl-merge-keep-rest"), en.tr("tpl-merge-keep-rest"));
}

// spec: TPL-079
#[test]
fn tpl_079_add_merges_a_list_without_duplicates_and_keeps_the_notes_order() {
    let note = "---\ntags: [Zed, alpha]\n---\nB\n";
    let template = "---\ntags:\n  - ALPHA\n  - new\n  - Zed\n---\n";
    assert!(merge::plan(note, template, &Owned::default()).questions()[0].is_list);
    assert_eq!(merged(note, template, &[Choice::Add]), "---\ntags: [Zed, alpha, new]\n---\nB\n", "the note's entries first, a new one once");
    assert_eq!(merged(note, template, &[Choice::Keep]), note);
    // a block list stays a block list
    let block = "---\ntags:\n  - one\n---\n";
    assert_eq!(merged(block, "---\ntags: [two, one]\n---\n", &[Choice::Add]), "---\ntags:\n  - one\n  - two\n---\n");
}

// spec: TPL-079
#[test]
fn tpl_079_overwrite_replaces_a_list() {
    let note = "---\ntags: [a, b]\n---\nB\n";
    assert_eq!(merged(note, "---\ntags: [c]\n---\n", &[Choice::Overwrite]), "---\ntags: [c]\n---\nB\n");
    // a scalar that the template gives for a list, and the other way round
    assert_eq!(merged(note, "---\ntags: solo\n---\n", &[Choice::Overwrite]), "---\ntags: solo\n---\nB\n");
    assert_eq!(merged("---\ntags: solo\n---\n", "---\ntags: [a, b]\n---\n", &[Choice::Overwrite]), "---\ntags:\n  - a\n  - b\n---\n");
}

// spec: TPL-077
#[test]
fn tpl_077_created_is_kept_without_a_question() {
    let note = "---\ncreated: 2026-01-01T10:00\n---\nB\n";
    let plan = merge::plan(note, "---\ncreated: 2026-12-12\n---\n", &Owned::default());
    assert_eq!(plan.kept, [Kept::Created { date: "2026-01-01T10:00".into() }]);
    assert!(plan.asks.is_empty() && plan.added.is_empty());
    assert_eq!(merge::apply(note, &plan, &[]), note);
    // a note with no `created:` yet is not given the template's date either: the save stamps it (VAULT-045)
    let none = merge::plan("---\ntitle: X\n---\n", "---\nCreated: 2026-12-12\n---\n", &Owned::default());
    assert_eq!(none.kept, [Kept::Created { date: String::new() }]);
    assert_eq!(merge::apply("---\ntitle: X\n---\n", &none, &[]), "---\ntitle: X\n---\n");
}

// spec: TPL-077
#[test]
fn tpl_077_an_add_on_owned_key_a_fingerprint_a_sync_id_and_an_xwiki_mark_are_kept_without_a_question() {
    let note = "---\ntid: 1\nhash: aaa\nxw-page: A\nxwiki: false\nmessage-id: <1@x>\n---\nB\n";
    let template = "---\ntid: 2\nacc: 9\nhash: bbb\nxw-page: B\nxwiki: true\nmessage-id: <2@x>\nstatus: open\n---\n";
    let plan = merge::plan(note, template, &owned());
    let kept: Vec<(&str, &str)> = plan
        .kept
        .iter()
        .map(|k| match k {
            Kept::Owned { key, owner } => (key.as_str(), owner.as_str()),
            Kept::Created { .. } => ("created", ""),
        })
        .collect();
    assert_eq!(kept, [("tid", "Zammad"), ("acc", "Zammad"), ("hash", "Zammad"), ("xw-page", "XWiki"), ("xwiki", "XWiki"), ("message-id", "Shale")], "a key the note lacks is not added either");
    assert!(plan.asks.is_empty());
    assert_eq!(plan.added, ["status"]);
    assert_eq!(merge::apply(note, &plan, &[]), "---\ntid: 1\nhash: aaa\nxw-page: A\nxwiki: false\nmessage-id: <1@x>\nstatus: open\n---\nB\n");
    // an equal value is not "kept" but the same
    assert_eq!(merge::plan("---\ntid: 1\n---\n", "---\ntid: 1\n---\n", &owned()).same, ["tid"]);
}

// spec: TPL-077
#[test]
fn tpl_077_overwrite_all_the_rest_leaves_the_owned_keys() {
    let note = "---\ncreated: 2026-01-01\ntid: 1\nstatus: open\ntags: [a]\n---\nB\n";
    let template = "---\ncreated: 2026-12-12\ntid: 2\nstatus: done\ntags: [b]\n---\n";
    assert_eq!(merged(note, template, &[Choice::OverwriteRest]), "---\ncreated: 2026-01-01\ntid: 1\nstatus: done\ntags: [b]\n---\nB\n");
}

// spec: TPL-078, EDIT-478
#[test]
fn edit_478_a_merge_of_a_template_into_a_row_of_links_keeps_each_link_whole() {
    let note = "---\nattendees: [[Anna]], [[Ben]]\n---\nB\n";
    let out = merged(note, "---\nattendees: [[Carl]]\n---\n", &[Choice::Add]);
    let values = crate::markdown::front_matter_values(&out);
    assert_eq!(values[0].1, ["[[Anna]]", "[[Ben]]", "[[Carl]]"], "{out}");
    assert!(out.contains("\"[[Carl]]\""), "quoted, so it stays valid YAML: {out}");
}

// spec: TPL-114
#[test]
fn tpl_114_a_list_the_note_holds_already_is_the_same_and_no_question() {
    // the break: `held_lists_are_same` returns `self`
    let note = "---\ntags: [Project, decision]\n---\nB\n";
    for template in ["---\ntags: [decision]\n---\n", "---\ntags: [decision, project]\n---\n", "---\ntags: [\" DECISION \"]\n---\n"] {
        let plan = merge::plan(note, template, &Owned::default()).held_lists_are_same();
        assert!(plan.asks.is_empty(), "{template:?}");
        assert_eq!(plan.same, ["tags"], "{template:?}");
        assert_eq!(merge::apply(note, &plan, &[]), note);
    }
}

// spec: TPL-114
#[test]
fn tpl_114_a_new_entry_or_a_scalar_still_asks() {
    // the break: count a list as held when any entry of it is, or drop the `list` tests of `held_lists_are_same`
    for (note, template) in [("tags: [a, b]", "tags: [a, c]"), ("tags: [a]", "tags: a b"), ("tags: a", "tags: [b]"), ("status: open", "status: done")] {
        let plan = merge::plan(&format!("---\n{note}\n---\n"), &format!("---\n{template}\n---\n"), &Owned::default()).held_lists_are_same();
        assert_eq!(plan.asks.len(), 1, "{note} / {template}");
        assert!(plan.same.is_empty(), "{note} / {template}");
    }
}

// spec: TPL-086, TPL-114
#[test]
fn tpl_114_the_plan_of_update_from_event_still_asks_about_a_shorter_list() {
    // the break: call `held_lists_are_same` at the end of `plan`
    let plan = merge::plan("---\nattendees: [Anna, Ben]\n---\n", "---\nattendees: [Anna]\n---\n", &Owned::default());
    assert_eq!(plan.asks.len(), 1);
}
