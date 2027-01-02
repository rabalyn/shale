//! ADDON-044, ADDON-036, EXT-200: a file that a private note links counts as private for a sink too, when that note is not one the sink sends. The plan, the tree of
//! a note, the list of files and `sink/open` ask one rule; the result names the file once for each note, without the private note; and the helper is told which files
//! are held back, so that it never deletes one it sent earlier.

use super::choose::{build_with, settle_refused, Built, Docs, Refused};
use super::choose_tests::{decl, keys, no_render, rules, vault_of, with_values};
use super::plan::{memory_entry, HashCache, Plan};
use super::settings::SinkSettings;
use super::spool::Spool;
use crate::vault::Vault;
use crate::vault_state::VaultSettings;
use serde_json::json;
use shale_source_protocol::doc::Doc;
use shale_source_protocol::{EntryKind, SinkEntry, SinkHeld, SinkLimits, SinkOpen};
use test_dir::TestDir;

const FILE: &str = "z_media/plan.pdf";
/// An e-mail: a private kind that the rules of the sink do not take unless they tick it.
const MAIL: &str = "---\ntype: email\n---\nThe contract: [[z_media/plan.pdf]]\n";

fn words(note: &str) -> String {
    format!("{note}: {FILE} is not sent: a private note links it, or a note that cannot be read may link it")
}

fn plan_of(vault: &Vault, sink: &SinkSettings, extra: serde_json::Value, blocks: bool) -> Built {
    let mut d = extra;
    if blocks {
        d["note_form"] = json!("blocks");
    }
    build_with(vault, &VaultSettings::default(), sink, &decl(d), &no_render, Docs { make: Some(&crate::sink_doc::make_json), render_version: "", overlay: None }, &mut HashCache::default()).unwrap()
}

fn held_of(file_note: &str) -> Vec<SinkHeld> {
    vec![SinkHeld { note: file_note.into(), files: vec![FILE.into()] }]
}

fn plan_warnings(built: &Built) -> Vec<&String> {
    built.warnings.iter().filter(|w| w.contains("plan.pdf")).collect()
}

/// The copy of the note `key` as `sink/open` serves it (the tree as JSON), and whether the file `FILE` can be opened.
fn served(dir: &TestDir, built: Built, key: &str) -> (String, Result<(), String>) {
    let mut spool = Spool::new(dir.join("in"), built.plan, 1 << 20);
    let note = spool.open(&SinkOpen { run: "r1".into(), key: key.into(), block: None }).unwrap();
    let copy = std::fs::read_to_string(dir.join("in").join(note.spool_path)).unwrap();
    (copy, spool.open(&SinkOpen { run: "r1".into(), key: FILE.into(), block: None }).map(|_| ()))
}

// spec: ADDON-044, ADDON-036
#[test]
fn addon_044_a_file_that_a_chosen_and_an_unsent_private_note_link_is_in_no_tree_no_list_no_copy_and_is_said_once_for_the_note() {
    let dir = TestDir::new("sinks-private-files");
    let note = "# A\n\n![[z_media/plan.pdf]]\n\nSee [[z_media/plan.pdf]] and again [[z_media/plan.pdf]].\n";
    let vault = vault_of(&dir, &[("A.md", note), ("Mail.md", MAIL), (FILE, "pdf-bytes")]);
    let sink = rules(|r| r.all_notes = true);
    for blocks in [true, false] {
        let built = plan_of(&vault, &sink, json!({}), blocks);
        assert_eq!(keys(&built), [("A.md".to_string(), EntryKind::Note)], "blocks {blocks}: the file is not an entry of the plan");
        // once for the note, whatever the number of links, with the reason and without the private note
        assert_eq!(plan_warnings(&built), [&words("A.md")], "blocks {blocks}");
        assert!(built.warnings.iter().all(|w| !w.contains("Mail")), "{:?}", built.warnings);
        assert_eq!(built.plan.held, held_of("A.md"), "the helper is told, for the note that shows it");
        if blocks {
            let dir_in = TestDir::new("sinks-private-files-open");
            let (json, opened) = served(&dir_in, built, "A.md");
            let doc: Doc = serde_json::from_str(&json).unwrap();
            // the break: take the `Verdict::Private` arm out of `verdict` (choose.rs): the file is then in `held` of no note and the list below is empty
            assert!(doc.files.is_empty() && !json.contains("\"key\""), "no file and no link target in the tree: {json}");
            assert!(opened.unwrap_err().contains("not in the plan"), "sink/open does not serve it");
        } else {
            assert!(built.plan.find(FILE, None).is_none());
        }
    }
}

// spec: ADDON-044
#[test]
fn addon_044_the_private_note_is_sent_too_so_its_file_goes_with_the_page_that_shows_it() {
    let dir = TestDir::new("sinks-private-files-chosen");
    let vault = vault_of(&dir, &[("A.md", "# A\n\n[[z_media/plan.pdf]]\n"), ("Mail.md", MAIL), (FILE, "pdf-bytes")]);
    let sink = rules(|r| {
        r.all_notes = true;
        r.private_types = vec!["email".into()];
    });
    for blocks in [true, false] {
        let built = plan_of(&vault, &sink, json!({}), blocks);
        // the break: build `published` in `build_pass` from an empty set instead of `sent`: the e-mail is then a private note that is not sent, and the file stays out
        assert!(keys(&built).contains(&(FILE.to_string(), EntryKind::File)), "blocks {blocks}: {:?}", keys(&built));
        assert!(plan_warnings(&built).is_empty() && built.plan.held.is_empty(), "{:?}", built.warnings);
    }
}

// spec: ADDON-044
#[test]
fn addon_044_a_private_note_that_is_chosen_but_lies_outside_the_home_folders_does_not_publish_its_file() {
    let dir = TestDir::new("sinks-private-files-homes");
    let vault = vault_of(&dir, &[("Team/A.md", "# A\n\n![[z_media/plan.pdf]]\n"), ("Mail.md", MAIL), (FILE, "pdf-bytes")]);
    let sink = with_values(
        rules(|r| {
            r.all_notes = true;
            r.private_types = vec!["email".into()];
        }),
        json!({ "home": "Team" }),
    );
    let built = plan_of(&vault, &sink, json!({"home_keys": "home"}), true);
    // the break: build `sent` in `build_pass` from every note of the vault, not from the chosen notes after the homes
    assert_eq!(keys(&built), [("Team/A.md".to_string(), EntryKind::Note)], "the e-mail is chosen, but it is not sent from here");
    assert_eq!(plan_warnings(&built), [&words("Team/A.md")]);
    assert_eq!(built.plan.held, held_of("Team/A.md"));
}

// spec: ADDON-044, EXT-159
#[test]
fn addon_044_a_private_note_that_is_chosen_but_refused_by_the_gate_does_not_publish_its_file() {
    let dir = TestDir::new("sinks-private-files-gate");
    let refused = "---\ntype: email\n---\n%% a comment that never closes [[z_media/plan.pdf]]\n";
    let vault = vault_of(&dir, &[("A.md", "# A\n\n![[z_media/plan.pdf]]\n"), ("Mail.md", refused), (FILE, "pdf-bytes")]);
    let sink = rules(|r| {
        r.all_notes = true;
        r.private_types = vec!["email".into()];
    });
    let built = plan_of(&vault, &sink, json!({}), true);
    // the break: leave `!gated_out.contains(*r)` out of the filter that makes `sent` in `build_pass`
    assert_eq!(keys(&built), [("A.md".to_string(), EntryKind::Note)]);
    assert!(built.plan.left_out.iter().any(|l| l.key == "Mail.md"), "{:?}", built.plan.left_out);
    assert_eq!(plan_warnings(&built), [&words("A.md")]);
    assert_eq!(built.plan.held, held_of("A.md"));
}

// spec: ADDON-044, EXT-134
#[test]
fn addon_044_a_private_note_that_the_size_limit_leaves_out_does_not_publish_its_file_but_an_ordinary_big_note_changes_nothing() {
    let dir = TestDir::new("sinks-private-files-size");
    let big_mail = format!("{MAIL}{}\n", "x".repeat(400));
    let big_plain = format!("# Big\n\n[[z_media/other.pdf]]\n{}\n", "y".repeat(400));
    let vault = vault_of(&dir, &[("A.md", "# A\n\n![[z_media/plan.pdf]]\n![[z_media/other.pdf]]\n"), ("Mail.md", big_mail.as_str()), ("Big.md", big_plain.as_str()), (FILE, "pdf-bytes"), ("z_media/other.pdf", "other-bytes")]);
    let sink = rules(|r| {
        r.all_notes = true;
        r.private_types = vec!["email".into()];
    });
    let built = plan_of(&vault, &sink, json!({"limits": {"note_bytes": 200}}), false);
    // the break: return `Ok(pass.built)` in `build_with` right after the first `build_pass`, so a note that was counted as sent is never taken out
    let names: Vec<String> = keys(&built).into_iter().map(|(k, _)| k).collect();
    assert_eq!(names, ["A.md", "z_media/other.pdf"], "the e-mail and the big note are over the limit; the file the e-mail links is held back, the other is sent");
    let left: Vec<&str> = built.plan.left_out.iter().map(|l| l.key.as_str()).collect();
    assert!(left.contains(&"Mail.md") && left.contains(&"Big.md"), "{left:?}");
    assert_eq!(plan_warnings(&built), [&words("A.md")]);
    assert_eq!(built.plan.held, held_of("A.md"));
}

// spec: ADDON-044, ADDON-036
#[test]
fn addon_044_the_set_is_the_sinks_not_the_websites_a_note_that_is_published_on_the_site_only_still_makes_its_file_private_here() {
    let dir = TestDir::new("sinks-private-files-site");
    let site_mail = "---\ntype: email\npublish: true\n---\n[[z_media/plan.pdf]]\n";
    let vault = vault_of(&dir, &[("A.md", "# A\n\n![[z_media/plan.pdf]]\n"), ("Mail.md", site_mail), (FILE, "pdf-bytes")]);
    let site: std::collections::HashSet<&std::path::Path> = ["A.md", "Mail.md"].iter().map(std::path::Path::new).collect();
    assert!(crate::publish_rules::rules::private_linked_files(&vault, &VaultSettings::default(), &site).unwrap().is_empty(), "the site publishes the e-mail with its file");
    let built = plan_of(&vault, &rules(|r| r.all_notes = true), json!({}), true);
    // the break: build `published` in `build_pass` from the notes the website publishes (`publish: true`) and not from the notes this sink sends
    assert_eq!(keys(&built), [("A.md".to_string(), EntryKind::Note)]);
    assert_eq!(built.plan.held, held_of("A.md"));
}

// spec: ADDON-044, EXT-133
#[test]
fn addon_044_a_sink_that_sends_the_whole_vault_sends_the_file_as_it_did() {
    let dir = TestDir::new("sinks-private-files-all");
    let refused = "---\ntype: email\n---\n%% a comment that never closes [[z_media/plan.pdf]]\n";
    let vault = vault_of(&dir, &[("A.md", "# A\n\n![[z_media/plan.pdf]]\n"), ("Mail.md", refused), (FILE, "pdf-bytes")]);
    let mut sink = rules(|_| {});
    sink.all_confirmed = true;
    let built = plan_of(&vault, &sink, json!({"choose": "all"}), true);
    // the break: take `decl.choose != SinkChoose::All &&` out of `counted` in `build_pass`: the e-mail is not sent (the gate), so the file would be held
    assert!(keys(&built).contains(&(FILE.to_string(), EntryKind::File)), "{:?}", keys(&built));
    assert!(plan_warnings(&built).is_empty() && built.plan.held.is_empty(), "{:?}", built.warnings);
}

// spec: ADDON-044, EXT-156
#[test]
fn addon_044_the_hash_of_a_note_outside_the_homes_is_made_with_the_same_files_as_the_plan_and_so_equals_the_hash_of_its_entry() {
    let dir = TestDir::new("sinks-private-files-outside");
    let outside = "---\nxwiki: true\n---\n# B\n\n![[z_media/plan.pdf]]\n";
    let vault = vault_of(&dir, &[("Team/A.md", "# A\n\n![[z_media/plan.pdf]]\n"), ("Out/B.md", outside), ("Mail.md", MAIL), (FILE, "pdf-bytes")]);
    let extra = || json!({"home_keys": "home", "note_property": "xwiki"});
    let away = with_values(rules(|r| r.all_notes = true), json!({ "home": "Team" }));
    let listed = plan_of(&vault, &away, extra(), true).plan.outside;
    let home = with_values(rules(|r| r.all_notes = true), json!({ "home": "Out" }));
    let inside = plan_of(&vault, &home, extra(), true);
    let entry = inside.plan.page(0).entries.into_iter().find(|e| e.key == "Out/B.md").unwrap();
    // the break: pass an empty set as `held` in the `outside::Ctx` of `build_pass`: B's embed is then the file's name, and the hash is another
    assert_eq!(listed.iter().map(|o| (o.key.as_str(), o.sha256.as_str())).collect::<Vec<_>>(), [("Out/B.md", entry.sha256.as_str())]);
}

// spec: ADDON-044
#[test]
fn addon_044_an_embed_that_is_held_back_does_not_write_the_files_name_and_a_formula_picture_is_its_source() {
    let dir = TestDir::new("sinks-private-files-embed");
    let formula = crate::math::svg::write("x^2", false, "A.md").unwrap();
    std::fs::create_dir_all(dir.join("media")).unwrap();
    std::fs::write(dir.join("media/f.svg"), &formula).unwrap();
    let note = "# A\n\nbefore ![[media/f.svg]] after\n\n![[media/f.svg]]\n\n![[z_media/plan.pdf|a plan]]\n\n![[z_media/plan.pdf]]\n\nand ![the alt](z_media/plan.pdf) here\n";
    let vault = vault_of(&dir, &[("A.md", note), ("Mail.md", "---\ntype: email\n---\n[[z_media/plan.pdf]] [[media/f.svg]]\n"), (FILE, "pdf-bytes")]);
    let built = plan_of(&vault, &rules(|r| r.all_notes = true), json!({}), true);
    assert_eq!(keys(&built), [("A.md".to_string(), EntryKind::Note)]);
    let (json, _) = served(&TestDir::new("sinks-private-files-embed-open"), built, "A.md");
    let doc: Doc = serde_json::from_str(&json).unwrap();
    // the break: take the `held` branch out of `embed_inline` (sink_doc.rs): the page then holds the name of the file as the text of the embed
    assert!(!json.contains("plan.pdf") && !json.contains("f.svg") && doc.files.is_empty(), "no name, no path, no file: {json}");
    assert!(json.contains("a plan") && json.contains("the alt"), "the person's own words stay: {json}");
    // the break: make `VaultTargets::held` answer `Held::File` for a formula picture: it vanishes instead of falling back to its TeX
    assert_eq!(json.matches("\"tex\":\"x^2\"").count(), 2, "the formula is its source, in the line and as a block: {json}");
}

// spec: ADDON-044, ADDON-036
#[test]
fn addon_044_xwiki_194_a_hidden_file_a_note_shows_is_said_in_the_same_words_is_no_entry_and_is_held() {
    let dir = TestDir::new("sinks-private-files-hidden");
    let vault = vault_of(&dir, &[("A.md", "# A\n\n[[m.eml]]\n"), ("m.eml", "mail")]);
    let built = plan_of(&vault, &rules(|r| r.all_notes = true), json!({}), false);
    // the break: return `Verdict::Skip` for `Verdict::Hidden` in `file_entries` (choose.rs): it was dropped without a word before
    assert_eq!(keys(&built), [("A.md".to_string(), EntryKind::Note)]);
    assert!(built.warnings.iter().any(|w| w == "A.md: m.eml is not sent: it is a hidden file, a conflict copy, debris or a mail original"), "{:?}", built.warnings);
    // spec: XWIKI-194
    // the break: insert into `refused.held` only for `Verdict::Private` (choose.rs): a version sent before the file was hidden is then deleted
    assert_eq!(built.plan.held, [SinkHeld { note: "A.md".into(), files: vec!["m.eml".into()] }], "a version sent earlier stays on the target");
}

// spec: XWIKI-194, EXT-200
// the break: insert into `refused.held` only for `Verdict::Private`, or not for a readable `Verdict::Active` (choose.rs), or take `|| !said.held.is_empty()` out of `build_pass`
#[test]
fn xwiki_194_a_web_page_or_a_program_is_held_for_every_note_that_shows_it_and_said_once() {
    let dir = TestDir::new("sinks-private-files-active");
    let script = "<svg xmlns='http://www.w3.org/2000/svg'><script>alert(1)</script></svg>";
    let vault = vault_of(&dir, &[("A.md", "![[evil.svg]]\n"), ("B.md", "![[evil.svg]]\n"), ("evil.svg", script)]);
    let built = plan_of(&vault, &rules(|r| r.all_notes = true), json!({}), true);
    let held = |note: &str| SinkHeld { note: note.into(), files: vec!["evil.svg".into()] };
    assert_eq!(built.plan.held, [held("A.md"), held("B.md")]);
    assert_eq!(built.warnings.iter().filter(|w| w.starts_with("evil.svg is not sent")).count(), 1, "{:?}", built.warnings);
}

// spec: XWIKI-194, EXT-149
// the break: take the loop over `find_links` out of `build_gated` (sink_doc.rs): the tree lists no file, and the helper deletes one it sent earlier
#[test]
fn xwiki_194_a_file_linked_only_in_a_heading_or_a_property_is_listed_in_the_tree() {
    for (tag, note) in [("sinks-files-heading", "# The [[z_media/plan.pdf]]\n\ntext\n"), ("sinks-files-property", "---\ncover: \"[[z_media/plan.pdf]]\"\n---\n# A\n")] {
        let dir = TestDir::new(tag);
        let vault = vault_of(&dir, &[("A.md", note), (FILE, "pdf-bytes")]);
        let built = plan_of(&vault, &rules(|r| r.all_notes = true), json!({}), true);
        assert!(keys(&built).contains(&(FILE.to_string(), EntryKind::File)) && built.plan.held.is_empty(), "{tag}: {:?}", built.warnings);
        let (json, _) = served(&TestDir::new(&format!("{tag}-served")), built, "A.md");
        let doc: Doc = serde_json::from_str(&json).unwrap();
        assert_eq!(doc.files.iter().map(|f| f.key.as_str()).collect::<Vec<_>>(), [FILE], "{tag}: {json}");
    }
}

// spec: EXT-200, ADDON-044
#[test]
fn ext_200_a_list_over_the_byte_budget_is_refused_by_the_host_in_words_a_person_understands_and_a_list_under_it_is_told() {
    let entry = SinkEntry { key: "A.md".into(), kind: EntryKind::Note, size: 0, sha256: String::new(), title: "A".into(), block: None, source_sha256: None, format: None };
    let plan = Plan::build(vec![memory_entry(entry, b"x".to_vec())], &SinkLimits::default()).unwrap();
    let said = |files: std::collections::BTreeSet<String>| {
        let mut by = std::collections::BTreeMap::new();
        by.insert("A.md".to_string(), Refused { words: Vec::new(), held: files });
        settle_refused(&plan, by, &mut Vec::new())
    };
    // 4000 files of 200 bytes are under the count caps and over the budget of bytes
    // the break: leave `|| bytes > MAX_HELD_BYTES` out of `settle_refused`: the list is told and the line of the push is too long
    let err = said((0..4000).map(|i| format!("{i:0>200}")).collect()).unwrap_err();
    assert!(err.contains("4000 files of 1 note(s) are held back") && err.contains("send those private notes too, bring the missing files back, or narrow the rules"), "{err}");
    let held = said((0..1000).map(|i| format!("z_media/{i:0>40}.pdf")).collect()).unwrap();
    assert_eq!(held.len(), 1);
}

/// The plan of a sink with the property `xwiki` whose rules choose nothing, with the texts of `overlay` for the notes ticked in the window (EXT-331).
fn overlay_plan(vault: &Vault, overlay: &std::collections::HashMap<std::path::PathBuf, String>, blocks: bool) -> Built {
    let form = if blocks { "blocks" } else { "markdown" };
    let docs = Docs { make: Some(&crate::sink_doc::make_json), render_version: "", overlay: Some(overlay) };
    build_with(vault, &VaultSettings::default(), &rules(|_| {}), &decl(json!({"note_property": "xwiki", "note_form": form})), &no_render, docs, &mut HashCache::default()).unwrap()
}

// spec: ADDON-044, EXT-331
#[test]
fn addon_044_a_file_that_the_text_of_a_ticked_note_links_and_an_unsent_private_note_links_too_is_held_back_for_that_note() {
    let dir = TestDir::new("sinks-private-files-overlay-held");
    // the file of T has no link: only the text it has in the window does, and an e-mail that is not sent links the file as well
    let vault = vault_of(&dir, &[("T.md", "# T\n"), ("Mail.md", MAIL), (FILE, "pdf-bytes")]);
    let overlay = std::collections::HashMap::from([(std::path::PathBuf::from("T.md"), super::links::marked("# T\n\n![[z_media/plan.pdf]]\n", "xwiki"))]);
    for blocks in [true, false] {
        let built = overlay_plan(&vault, &overlay, blocks);
        // the break: let `shown_by` (choose.rs) read `&note.text` in place of the overlay's text: T shows no file, so nothing is held and nothing is said
        assert_eq!(keys(&built), [("T.md".to_string(), EntryKind::Note)], "blocks {blocks}: the file is not an entry, the e-mail is not sent");
        assert_eq!(built.plan.held, held_of("T.md"), "blocks {blocks}");
        assert_eq!(plan_warnings(&built), [&words("T.md")], "blocks {blocks}");
        if blocks {
            let dir_in = TestDir::new("sinks-private-files-overlay-open");
            let (json, opened) = served(&dir_in, built, "T.md");
            let doc: Doc = serde_json::from_str(&json).unwrap();
            assert!(doc.files.is_empty() && !json.contains("plan.pdf"), "its name is not in the tree: {json}");
            assert!(opened.unwrap_err().contains("not in the plan"));
        }
    }
}

// spec: ADDON-044, EXT-331
#[test]
fn addon_044_a_private_note_that_is_ticked_counts_as_sent_so_a_file_only_it_links_is_sent() {
    let dir = TestDir::new("sinks-private-files-overlay-sent");
    let vault = vault_of(&dir, &[("Mail.md", MAIL), (FILE, "pdf-bytes")]);
    let nobody = std::collections::HashMap::new();
    assert!(keys(&overlay_plan(&vault, &nobody, true)).is_empty(), "the e-mail is not ticked: nothing is sent");
    // ticked in the window, the e-mail goes with its mark, and the file that only it links goes with it
    let overlay = std::collections::HashMap::from([(std::path::PathBuf::from("Mail.md"), super::links::marked(MAIL, "xwiki"))]);
    for blocks in [true, false] {
        let built = overlay_plan(&vault, &overlay, blocks);
        // the break: build `published` in `build_pass` from an empty set: the e-mail is then a private note that is not sent and holds its own file back
        assert_eq!(keys(&built), [("Mail.md".to_string(), EntryKind::Note), (FILE.to_string(), EntryKind::File)], "blocks {blocks}");
        assert!(built.plan.held.is_empty() && plan_warnings(&built).is_empty(), "blocks {blocks}: {:?}", built.warnings);
    }
}

// spec: PPL-061
#[test]
fn ppl_061_the_wiki_plan_holds_no_waiting_file_even_when_a_note_links_it() {
    use crate::people::waiting::leak_fixture;
    let dir = TestDir::new("sinks-waiting-files");
    let vault = vault_of(&dir, &[("Adressbuch/Anna.md", "---\ntype: person\ncity: Kiel\n---\n# Anna\n"), ("control.dat", "control")]);
    std::fs::write(dir.join("Home.md"), format!("{}\n![[control.dat]]\n", leak_fixture::linked(&dir))).unwrap();
    let vault = Vault::open(&vault.root).unwrap();
    let sink = rules(|r| r.all_notes = true);
    for blocks in [true, false] {
        let built = plan_of(&vault, &sink, json!({}), blocks);
        // (the control: a file the note embeds does go)
        assert!(keys(&built).contains(&("control.dat".to_string(), EntryKind::File)), "blocks {blocks}: {:?}", keys(&built));
        assert!(!keys(&built).iter().any(|(k, _)| k.contains(".waiting")), "blocks {blocks}: {:?}", keys(&built));
    }
}

// spec: ADDON-044, ADDON-036
#[test]
fn addon_044_a_file_that_a_note_which_cannot_be_read_may_link_is_held_back_and_a_note_that_cannot_be_opened_stops_the_plan() {
    let dir = TestDir::new("sinks-private-files-unread");
    let note = "# A\n\n![[z_media/plan.pdf]]\n![[z_media/open.pdf]]\n";
    let vault = vault_of(&dir, &[("A.md", note), (FILE, "pdf-bytes"), ("z_media/open.pdf", "open")]);
    // damaged: one byte that is not UTF-8, among letters that are; no `type:` and in no private folder
    std::fs::write(dir.join("Bad.md"), b"# B\xc3\xa4d \xc3\xbc\xc3\xb6 \xff\n\n[[Z_MEDIA/PLAN.PDF]]\n").unwrap();
    let vault = Vault::open(&vault.root).unwrap();
    assert!(vault.notes[std::path::Path::new("Bad.md")].unreadable.is_some());
    let sink = rules(|r| r.all_notes = true);
    let built = plan_of(&vault, &sink, json!({}), true);
    // the break: take the `add_may_link` call out of `private_linked_files`: the plan has the PDF
    assert_eq!(keys(&built), [("A.md".to_string(), EntryKind::Note), ("z_media/open.pdf".to_string(), EntryKind::File)]);
    assert_eq!(built.plan.held, held_of("A.md"));
    assert_eq!(plan_warnings(&built), [&words("A.md")]);
    // a file that cannot be read at all (a folder of its name stands there now): no plan, so nothing is sent and nothing deleted
    std::fs::remove_file(dir.join("Bad.md")).unwrap();
    std::fs::create_dir(dir.join("Bad.md")).unwrap();
    let docs = Docs { make: Some(&crate::sink_doc::make_json), render_version: "", overlay: None };
    // the break: answer the error of `fsutil::read` in `add_may_link` with `continue`: there is a plan, and it has the PDF
    let err = build_with(&vault, &VaultSettings::default(), &sink, &decl(json!({})), &no_render, docs, &mut HashCache::default()).err().unwrap();
    assert!(err.contains("Bad.md") && err.contains("nothing is published"), "{err}");
}
