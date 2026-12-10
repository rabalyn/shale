//! XWIKI-001, XWIKI-002, XWIKI-023: which notes are pushed, in which space, and what of the others never leaves.

use super::plan::{build, Plan};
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
    assert_eq!(first.hash, crate::digest::sha256_hex(bytes));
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
    assert!(on.xwiki.enabled && on.xwiki.url == "https://wiki.example.org" && on.xwiki.space == "Docs" && on.xwiki.user == "ada" && on.xwiki.rules.include_tags == ["office"]);
    let back = serde_json::to_string(&on).unwrap();
    assert!(back.contains("\"xwiki\"") && back.contains("wiki.example.org") && !back.to_lowercase().contains("password"), "{back}");
}
