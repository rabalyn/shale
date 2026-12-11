//! XWIKI-001, XWIKI-002, XWIKI-023: which notes are pushed, in which space, and what of the others never leaves.

use super::plan::{build, example_of, home_from_pick, home_of, Plan};
use crate::vault::Vault;
use test_dir::TestDir;

/// A vault `vault/` with these files, and `xwiki` settings with `rules` (members of `rules`) and `extra` (more members of `xwiki`).
fn vault(tag: &str, rules: &str, extra: &str, files: &[(&str, &str)]) -> (TestDir, Vault) {
    let d = TestDir::new(tag);
    let root = d.join("vault");
    let put = |rel: &str, bytes: &[u8]| {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        crate::fsutil::write_atomic(&path, bytes).unwrap();
    };
    put(".shale/settings.json", format!("{{\"version\": 1, \"xwiki\": {{\"enabled\": true, \"url\": \"http://127.0.0.1:1\", \"user\": \"shale\"{extra}, \"rules\": {{{rules}}}}}}}").as_bytes());
    for (rel, text) in files {
        put(rel, text.as_bytes());
    }
    let v = Vault::open(&root).unwrap();
    (d, v)
}

fn plan_of(v: &Vault) -> Result<Plan, String> {
    build(v, &crate::publish_rules::rules::read_settings(&v.root).unwrap())
}

fn refs(p: &Plan) -> Vec<String> {
    p.pages.iter().map(|p| p.page.reference()).collect()
}

// spec: XWIKI-001
#[test]
fn xwiki_001_only_chosen_notes_go_the_xwiki_property_wins_and_private_notes_wait() {
    let (_d, v) = vault(
        "xwiki-plan-rules",
        "\"include_folders\": [\"Docs\"], \"exclude_folders\": [\"Docs/Draft\"]",
        "",
        &[
            ("Docs/Guide.md", "# Guide\n\nText\n"),
            ("Docs/Draft/Wip.md", "wip\n"),
            ("Docs/Draft/Pushed.md", "---\nxwiki: true\n---\nThis one says so.\n"),
            ("Other/Mine.md", "mine\n"),
            ("Docs/Hidden.md", "---\nxwiki: false\n---\nnot this\n"),
            ("Docs/Mail.md", "---\ntype: email\n---\nPrivate mail\n"),
            ("Docs/Published.md", "---\npublish: false\n---\nthe site's property is not this one's\n"),
        ],
    );
    let p = plan_of(&v).unwrap();
    assert_eq!(refs(&p), ["vault.Docs.Draft.Pushed.WebHome", "vault.Docs.Guide.WebHome", "vault.Docs.Published.WebHome"]);
    assert_eq!(p.held_back, 1, "the e-mail waits for its kind to be ticked");
    // the site's own `publish:` property is not the XWiki's
    assert!(p.pages.iter().any(|p| p.content.contains("the site's property")));
    // switched off
    let off = TestDir::new("xwiki-plan-off");
    std::fs::create_dir_all(off.join("v/.shale")).unwrap();
    std::fs::write(off.join("v/.shale/settings.json"), "{\"version\": 1}").unwrap();
    let ov = Vault::open(&off.join("v")).unwrap();
    assert!(plan_of(&ov).unwrap_err().contains("is off"));
}

// spec: XWIKI-001
#[test]
fn xwiki_001_nothing_of_a_note_that_is_not_chosen_is_in_a_page() {
    let (_d, v) = vault(
        "xwiki-plan-privacy",
        "\"include_folders\": [\"Pub\"]",
        "",
        &[
            ("Pub/Open.md", "# Open\n\nSee [[Secret plan]] and ![[Secret plan]] and [[Pub/Other]] and ![[secret.eml]].\n"),
            ("Pub/Other.md", "other\n"),
            ("Private/Secret plan.md", "# Secret plan\n\nclassified words\n"),
            ("Pub/.hidden.md", "hidden\n"),
            ("Pub/Note (conflict 2026-01-01 1200).md", "a conflict copy\n"),
        ],
    );
    let p = plan_of(&v).unwrap();
    assert_eq!(refs(&p), ["vault.Pub.Open.WebHome", "vault.Pub.Other.WebHome"]);
    let open = &p.pages[0];
    let all: String = p.pages.iter().map(|p| format!("{}\n{}\n", p.title, p.content)).collect();
    assert!(!all.contains("classified") && !all.contains("vault.Private") && !all.contains("conflict") && !all.contains("hidden"), "{all}");
    // a link to a note that is not chosen is its text, to one that is chosen a reference
    assert!(open.content.contains("[[Pub/Other>>doc:vault.Pub.Other.WebHome]]"), "{}", open.content);
    assert!(open.content.starts_with("See Secret plan and Secret plan and"), "{}", open.content);
}

// spec: XWIKI-002
#[test]
fn xwiki_002_one_space_per_vault_the_vaults_name_unless_one_is_set_and_a_bad_name_is_refused() {
    let (_d, v) = vault("xwiki-plan-space", "\"all_notes\": true", "", &[("A.md", "a\n")]);
    assert_eq!(plan_of(&v).unwrap().space, "vault");
    let (_d2, named) = vault("xwiki-plan-space2", "\"all_notes\": true", ", \"space\": \"Office Docs\"", &[("Sub/B.md", "b\n")]);
    let p = plan_of(&named).unwrap();
    assert_eq!((p.space.as_str(), refs(&p)[0].as_str()), ("Office Docs", "Office Docs.Sub.B.WebHome"));
    let (_d3, bad) = vault("xwiki-plan-space3", "\"all_notes\": true", ", \"space\": \"A.B\"", &[("A.md", "a\n")]);
    assert!(plan_of(&bad).unwrap_err().contains("cannot take"), "a dot is a reference");
}

// spec: XWIKI-023
#[test]
fn xwiki_023_the_media_of_a_chosen_note_are_its_attachments_and_the_title_comes_from_the_note() {
    let (d, v) = vault(
        "xwiki-plan-media",
        "\"all_notes\": true",
        "",
        &[("N/One.md", "# The one\n\n![[pic.png]]\n\nAnd [[doc.pdf]] and ![[pic.png|120]] twice.\n"), ("N/Two.md", "No title here\n"), ("pic.png", "PNG"), ("doc.pdf", "PDF"), ("unused.png", "UNUSED"), ("page.html", "<script>x</script>")],
    );
    let p = plan_of(&v).unwrap();
    let one = p.pages.iter().find(|p| p.page.reference() == "vault.N.One.WebHome").unwrap();
    assert_eq!(one.title, "The one");
    let names: Vec<&str> = one.attachments.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["pic.png", "doc.pdf"], "each file once, only what the note names");
    assert_eq!(std::fs::read(&one.attachments[0].file).unwrap(), b"PNG");
    assert_eq!(one.attachments[0].hash, crate::digest::sha256_hex(b"PNG"));
    assert!(one.content.contains("[[image:pic.png]]") && one.content.contains("[[image:pic.png||width=\"120\"]]") && one.content.contains("[[doc.pdf>>attach:doc.pdf]]"), "{}", one.content);
    let two = p.pages.iter().find(|p| p.page.reference() == "vault.N.Two.WebHome").unwrap();
    assert_eq!((two.title.as_str(), two.attachments.len()), ("Two", 0), "the file name is the title of a note that has none");
    // the vault was not changed
    assert!(!d.join("vault/.shale/xwiki-state.json").exists());
}

const FLOW: &str = "flowchart LR\n    A[Write] --> B{Link it?}\n    B -->|yes| C[Done]\n";

// spec: XWIKI-069, XWIKI-071, XWIKI-072
#[test]
fn xwiki_071_a_diagram_is_an_attachment_with_a_stable_name_made_in_memory_and_the_same_text_gives_the_same_hash() {
    let _in_process = crate::mermaid::export::InProcess::on();
    let note = format!("# Flows\n\n```mermaid\n{FLOW}```\n\nText\n\n```mermaid\nflowchart TD\n    X --> Y\n```\n");
    let (d, v) = vault("xwiki-plan-mermaid", "\"all_notes\": true", "", &[("N.md", &note), ("pic.png", "PNG"), ("M.md", &note)]);
    let p = plan_of(&v).unwrap();
    let n = p.pages.iter().find(|p| p.page.reference() == "vault.N.WebHome").unwrap();
    assert!(n.content.contains("[[image:mermaid-1.png||alt=\"Diagram 1\"]]") && n.content.contains("[[image:mermaid-2.png||alt=\"Diagram 2\"]]"), "{}", n.content);
    assert!(!n.content.contains("mermaid\"}}"), "no code block is left: {}", n.content);
    let names: Vec<&str> = n.attachments.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["mermaid-1.png", "mermaid-2.png"]);
    let first = &n.attachments[0];
    let bytes = first.bytes.as_ref().expect("the picture is in memory");
    assert!(bytes.starts_with(b"\x89PNG"), "a PNG");
    assert_eq!(first.hash, crate::mermaid::png::source_hash(FLOW.trim_end_matches('\n')), "the hash is of the source and the renderer version");
    assert_ne!(first.hash, crate::digest::sha256_hex(bytes), "not of the bytes, which depend on the fonts of the computer");
    assert!(first.file.as_os_str().is_empty(), "no file");
    assert_ne!(first.hash, n.attachments[1].hash, "another diagram is another picture");
    // the same text on another page, and in another run, is the same file
    let m = p.pages.iter().find(|p| p.page.reference() == "vault.M.WebHome").unwrap();
    assert_eq!(m.attachments[0].hash, first.hash);
    assert_eq!(plan_of(&v).unwrap().pages.iter().find(|p| p.page.reference() == "vault.N.WebHome").unwrap().attachments[0].hash, first.hash);
    // the vault got no file (MERM-009)
    assert!(!d.join("vault/mermaid-1.png").exists() && !d.join("vault/.shale/xwiki-state.json").exists());
    assert!(!d.join("vault").read_dir().unwrap().any(|e| e.unwrap().file_name().to_string_lossy().contains("mermaid")));
    // a changed diagram is the same name with another hash, so it replaces its file
    let changed = note.replace("Done", "Finished");
    std::fs::write(d.join("vault/N.md"), changed).unwrap();
    let v2 = Vault::open(&v.root).unwrap();
    let again = plan_of(&v2).unwrap();
    let n2 = again.pages.iter().find(|p| p.page.reference() == "vault.N.WebHome").unwrap();
    assert_eq!((n2.attachments[0].name.as_str(), n2.attachments[1].hash == n.attachments[1].hash), ("mermaid-1.png", true));
    assert_ne!(n2.attachments[0].hash, first.hash);
}

// spec: XWIKI-070
#[test]
fn xwiki_070_a_diagram_that_cannot_be_drawn_stays_code_and_the_report_says_why() {
    let _in_process = crate::mermaid::export::InProcess::on();
    let (_d, v) = vault("xwiki-plan-mermaid-bad", "\"all_notes\": true", "", &[("N.md", "```mermaid\ngantt\n    title x\n```\n")]);
    let p = plan_of(&v).unwrap();
    assert!(p.pages[0].attachments.is_empty() && p.pages[0].content.contains("{{code language=\"mermaid\"}}"), "{:?}", p.pages[0]);
    assert!(p.warnings.iter().any(|w| w.starts_with("N.md: ") && w.contains(crate::mermaid::export::PRINTED_AS_CODE)), "{:?}", p.warnings);
}

// spec: XWIKI-023, XWIKI-001
#[test]
fn xwiki_023_a_page_or_a_picture_with_script_is_not_pushed() {
    let (_d, v) = vault(
        "xwiki-plan-active",
        "\"all_notes\": true",
        "",
        &[("N.md", "![[bad.svg]]\n\n[[page.html]]\n\n![[mail.eml]]\n"), ("bad.svg", "<svg xmlns=\"http://www.w3.org/2000/svg\"><script>alert(1)</script></svg>"), ("page.html", "<b>x</b>"), ("mail.eml", "From: a")],
    );
    let p = plan_of(&v).unwrap();
    assert!(p.pages[0].attachments.is_empty(), "{:?}", p.pages[0].attachments);
    assert!(p.warnings.iter().any(|w| w.contains("bad.svg") && w.contains("script")), "{:?}", p.warnings);
}

// spec: XWIKI-040
#[test]
fn xwiki_040_the_settings_are_a_block_of_the_vault_file_left_out_while_default_and_hold_no_password() {
    use crate::vault_state::VaultSettings;
    let off = serde_json::to_string(&VaultSettings::default()).unwrap();
    assert!(!off.contains("xwiki"), "{off}");
    let on: VaultSettings =
        serde_json::from_str("{\"version\": 1, \"xwiki\": {\"enabled\": true, \"url\": \"https://wiki.example.org\", \"wiki\": \"xwiki\", \"space\": \"Docs\", \"user\": \"ada\", \"rules\": {\"include_tags\": [\"office\"]}}}").unwrap();
    assert!(on.xwiki.enabled && on.xwiki.url == "https://wiki.example.org" && on.xwiki.space == ["Docs"] && on.xwiki.user == "ada" && on.xwiki.rules.include_tags == ["office"]);
    let back = serde_json::to_string(&on).unwrap();
    assert!(back.contains("\"xwiki\"") && back.contains("wiki.example.org") && !back.to_lowercase().contains("password"), "{back}");
}

fn sorted(p: &Plan) -> Vec<String> {
    let mut r = refs(p);
    r.sort();
    r
}

// spec: XWIKI-053, XWIKI-054, XWIKI-061
#[test]
fn xwiki_053_only_notes_in_the_home_folder_are_pushed_and_land_below_a_nested_target() {
    let (_d, v) = vault(
        "xwiki-plan-home",
        "\"all_notes\": true",
        ", \"home\": \"Wiki\", \"space\": \"Main / Departments / Team X\"",
        &[
            ("Wiki/Infra/Note.md", "# Note\n\nSee [[Out]] and [[Other note]].\n"),
            ("Wiki/Infra/Infra.md", "the folder's own page\n"),
            ("Wiki/index.md", "the home page\n"),
            ("Wiki/Other note.md", "linked\n"),
            ("Other/Out.md", "not in the home folder\n"),
            ("Top.md", "also not\n"),
        ],
    );
    let p = plan_of(&v).unwrap();
    assert_eq!(
        sorted(&p),
        ["Main.Departments.Team X.Infra.Note.WebHome", "Main.Departments.Team X.Infra.WebHome", "Main.Departments.Team X.Other note.WebHome", "Main.Departments.Team X.WebHome"],
        "a note at <home>/Infra/Note.md is the page <target>/Infra/Note, a note named like its folder or `index` is the page of the folder"
    );
    assert_eq!(p.space, "Main / Departments / Team X");
    assert_eq!(p.outside, [std::path::PathBuf::from("Other").join("Out.md"), "Top.md".into()], "the notes outside are listed, not pushed");
    // a link to a note outside the home folder is its text, to one inside a reference (SITE-007)
    let note = p.pages.iter().find(|p| p.note.ends_with("Note.md")).unwrap();
    assert!(note.content.contains("See Out and ") && note.content.contains(">>doc:Main.Departments.Team X.Other note.WebHome]]"), "{}", note.content);
    // shale never writes outside the target (XWIKI-061): every page is below it
    assert!(p.pages.iter().all(|p| p.page.0.starts_with(&["Main".to_string(), "Departments".to_string(), "Team X".to_string()])));
    // the rules of XWIKI-001 still choose among the notes of the home folder
    let (_d2, v2) = vault("xwiki-plan-home-rules", "\"include_folders\": [\"Wiki/Infra\"]", ", \"home\": \"Wiki\", \"space\": \"Main\"", &[("Wiki/Infra/A.md", "a\n"), ("Wiki/B.md", "b\n"), ("Other/C.md", "c\n")]);
    let p2 = plan_of(&v2).unwrap();
    assert_eq!((refs(&p2), p2.outside.len()), (vec!["Main.Infra.A.WebHome".to_string()], 0));
    // a home folder with slashes at its ends is the same folder
    let (_d3, v3) = vault("xwiki-plan-home-slashes", "\"all_notes\": true", ", \"home\": \"/Wiki/\", \"space\": \"Main\"", &[("Wiki/A.md", "a\n"), ("B.md", "b\n")]);
    assert_eq!(refs(&plan_of(&v3).unwrap()), ["Main.A.WebHome"]);
}

// spec: XWIKI-053
#[test]
fn xwiki_053_a_home_folder_that_is_no_folder_below_the_vault_is_refused_and_empty_is_the_whole_vault() {
    let xw = |home: &str| crate::vault_state::XwikiSettings { home: home.into(), ..Default::default() };
    assert_eq!(home_of(&xw("")).unwrap(), std::path::PathBuf::new());
    assert_eq!(home_of(&xw("  ")).unwrap(), std::path::PathBuf::new());
    assert_eq!(home_of(&xw("Work/Wiki")).unwrap(), std::path::Path::new("Work").join("Wiki"));
    assert_eq!(home_of(&xw("/Work//")).unwrap(), std::path::PathBuf::from("Work"));
    for bad in ["..", "../x", "a/../b", "a//b", ".shale", "Work/.git", "C:\\x", "a\\b", "C:", "a\u{0}b"] {
        assert!(home_of(&xw(bad)).is_err(), "{bad:?}");
    }
    let (_d, v) = vault("xwiki-plan-badhome", "\"all_notes\": true", ", \"home\": \"../Elsewhere\"", &[("A.md", "a\n")]);
    assert!(plan_of(&v).unwrap_err().contains("home folder"));
}

// spec: XWIKI-054, XWIKI-056
#[test]
fn xwiki_054_the_target_is_a_list_of_names_each_checked_and_empty_is_the_vaults_name() {
    let (_d, v) = vault("xwiki-plan-target", "\"all_notes\": true", ", \"space\": \"Main / Team X\"", &[("A.md", "a\n")]);
    assert_eq!(plan_of(&v).unwrap().target, ["Main", "Team X"]);
    let (_d2, bad) = vault("xwiki-plan-target-bad", "\"all_notes\": true", ", \"space\": \"Main / Team.X\"", &[("A.md", "a\n")]);
    let e = plan_of(&bad).unwrap_err();
    assert!(e.contains("part 2 of the target") && e.contains("cannot take") && !e.contains("Team.X"), "{e}");
    let (_d3, empty_part) = vault("xwiki-plan-target-empty", "\"all_notes\": true", ", \"space\": \"Main / \"", &[("A.md", "a\n")]);
    assert!(plan_of(&empty_part).unwrap_err().contains("part 2 of the target is empty"));
    let (_d4, none) = vault("xwiki-plan-target-none", "\"all_notes\": true", ", \"space\": \"\"", &[("A.md", "a\n")]);
    assert_eq!(plan_of(&none).unwrap().target, ["vault"], "an empty list is the vault's name, as before");
}

// spec: XWIKI-060
#[test]
fn xwiki_060_a_vault_with_one_space_name_and_no_home_folder_keeps_its_pages_and_its_state() {
    use crate::vault_state::VaultSettings;
    // the older file: `space` is a string, there is no `home`
    let old: VaultSettings = serde_json::from_str("{\"version\": 1, \"xwiki\": {\"enabled\": true, \"space\": \"Office Docs\"}}").unwrap();
    assert_eq!((old.xwiki.space.clone(), old.xwiki.home.as_str()), (vec!["Office Docs".to_string()], ""));
    let none: VaultSettings = serde_json::from_str("{\"version\": 1, \"xwiki\": {\"enabled\": true, \"space\": \"\"}}").unwrap();
    assert!(none.xwiki.space.is_empty());
    // the pages have the addresses they had: the reference does not change, so the state file's entries stay valid and a second push sends nothing
    let (_d, v) = vault("xwiki-plan-old", "\"all_notes\": true", ", \"space\": \"Office Docs\"", &[("Sub/B.md", "b\n"), ("Printers/Printers.md", "p\n"), ("index.md", "i\n")]);
    let p = plan_of(&v).unwrap();
    assert_eq!(sorted(&p), ["Office Docs.Printers.WebHome", "Office Docs.Sub.B.WebHome", "Office Docs.WebHome"]);
    assert!(p.outside.is_empty() && p.home.as_os_str().is_empty());
    // the settings are written back byte-identical to the older file's string
    let back = serde_json::to_string(&old).unwrap();
    assert!(back.contains("\"space\":\"Office Docs\""), "{back}");
    let again: VaultSettings = serde_json::from_str(&back).unwrap();
    assert_eq!(again.xwiki, old.xwiki);
}

// spec: XWIKI-054, XWIKI-060
#[test]
fn xwiki_054_the_target_is_one_string_on_disk_joined_by_slashes_so_that_an_older_shale_still_reads_the_file() {
    use crate::vault_state::VaultSettings;
    let nested: VaultSettings = serde_json::from_str("{\"version\": 1, \"xwiki\": {\"enabled\": true, \"space\": \"Main / Departments / Team X\"}}").unwrap();
    assert_eq!(nested.xwiki.space, ["Main", "Departments", "Team X"]);
    let back = serde_json::to_string(&nested).unwrap();
    assert!(back.contains("\"space\":\"Main / Departments / Team X\""), "{back}");
    assert_eq!(serde_json::from_str::<VaultSettings>(&back).unwrap().xwiki, nested.xwiki);
    // a one-name target is exactly what the file held before
    let one: VaultSettings = serde_json::from_str("{\"version\": 1, \"xwiki\": {\"enabled\": true, \"space\": \"Docs\"}}").unwrap();
    assert!(serde_json::to_string(&one).unwrap().contains("\"space\":\"Docs\""));
    // never a list: that would fail to parse in an older Shale
    assert!(!back.contains("\"space\":["), "{back}");
}

// spec: XWIKI-057
#[test]
fn xwiki_057_the_example_is_the_first_chosen_note_of_the_home_folder_or_a_made_up_one() {
    use std::path::{Path, PathBuf};
    let target: Vec<String> = ["Main", "Departments", "Infrastructure", "Team X"].map(String::from).to_vec();
    let chosen = vec![PathBuf::from("Other").join("Out.md"), Path::new("Work").join("Infra").join("My note.md"), Path::new("Work").join("Z.md")];
    assert_eq!(example_of(&target, Path::new("Work"), &chosen), "Main / Departments / Infrastructure / Team X / Infra / My note");
    assert_eq!(example_of(&target, Path::new(""), &chosen), "Main / Departments / Infrastructure / Team X / Other / Out");
    assert_eq!(example_of(&target, Path::new("Work"), &[]), "Main / Departments / Infrastructure / Team X / Infra / My note", "a made-up note");
    assert_eq!(example_of(&["Main".to_string()], Path::new("Empty"), &chosen), "Main / Infra / My note");
}

// spec: XWIKI-053
#[test]
fn xwiki_053_a_folder_that_was_picked_is_the_vault_relative_home_folder_and_one_outside_the_vault_is_refused() {
    let d = TestDir::new("xwiki-home-pick");
    let root = d.join("vault");
    let wiki = root.join("Work").join("Wiki");
    std::fs::create_dir_all(&wiki).unwrap();
    std::fs::create_dir_all(d.join("elsewhere")).unwrap();
    assert_eq!(home_from_pick(&root, &wiki).unwrap(), "Work/Wiki");
    assert_eq!(home_from_pick(&root, &root).unwrap(), "", "the vault's own folder is the whole vault");
    assert!(home_from_pick(&root, &d.join("elsewhere")).unwrap_err().contains("not inside the vault"));
}

// spec: XWIKI-104
#[test]
fn xwiki_104_narrow_keeps_one_page_and_names_the_others_as_kept() {
    let (_d, v) = vault("xwiki-plan-narrow", "\"all_notes\": true", "", &[("A.md", "a\n"), ("B.md", "b\n"), ("Hidden.md", "---\nxwiki: false\n---\nh\n")]);
    let mut p = plan_of(&v).unwrap();
    assert_eq!(p.pages.len(), 2);
    super::plan::narrow(&mut p, std::path::Path::new("B.md")).unwrap();
    assert_eq!(refs(&p), ["vault.B.WebHome"]);
    assert_eq!(p.kept, [std::path::PathBuf::from("A.md")]);
    // a note the rules do not choose, or that is no note, is refused and the plan is as it was
    let mut p = plan_of(&v).unwrap();
    assert!(super::plan::narrow(&mut p, std::path::Path::new("Hidden.md")).unwrap_err().contains("Hidden.md is not pushed"));
    assert!(super::plan::narrow(&mut p, std::path::Path::new("Nope.md")).is_err());
    assert_eq!(p.pages.len(), 2);
    assert!(p.kept.is_empty());
}
