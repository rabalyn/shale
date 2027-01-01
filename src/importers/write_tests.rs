//! EXT-147 (IMP-094, IMP-098, SEC-041, VAULT-026): how the host writes what an importer proposes: the consent is the choice of the new
//! folder, the names are the host's, the text is inert, the references become links, and it is all or nothing.

use super::run::{Collected, Note, Stop};
use super::start::{start, Request};
use super::testkit::{file, note, read, Kit, Quiet};
use super::write::plan;
use crate::media::dedup::Reuse;
use shale_source_protocol::{ImporterSummary, Property, PropertyValue, Proposal};
use std::path::Path;

fn today_media_dir(v: &Path) -> String {
    let today = crate::time::civil_from_days(crate::time::today());
    crate::vault::rel_to_string(&crate::media::MediaFolder::load(v).rel_dir(today))
}

fn import(kit: &Kit, folder: &str) -> Result<super::start::Done, Stop> {
    let importer = kit.importer();
    let source = kit.dir.join("src");
    std::fs::create_dir_all(&source).unwrap();
    let request = Request { importer: &importer, source: &source, vault_root: &kit.vault, folder: Path::new(folder), dry_run: false };
    start(&kit.system.world(), &request, &mut Quiet::default())
}

fn collected(notes: &[(&str, &str)]) -> Collected {
    Collected { notes: notes.iter().map(|(p, t)| Note { path: p.to_string(), text: t.to_string(), properties: Vec::new() }).collect(), ..Collected::default() }
}

// spec: EXT-147
#[test]
fn ext_147_choosing_the_folder_is_the_consent_and_no_grant_dialog_appears_and_nothing_is_stored() {
    let kit = Kit::new("consent");
    kit.script.proposes(vec![note("Wiki.md", "# Wiki"), note("Import report.md", "# Report")]);
    let done = import(&kit, "Old wiki").unwrap();
    assert_eq!((done.notes, done.media, done.folder.as_str()), (2, 0, "Old wiki"));
    assert_eq!(read(kit.vault.join("Old wiki/Wiki.md")), "# Wiki");
    // the run wrote nowhere but the new folder, and kept nothing: no grant, no setting, no state of the vault, no file of the add-on
    assert_eq!(Kit::tree(&kit.vault), [".shale", "Old wiki", "Old wiki/Import report.md", "Old wiki/Wiki.md"]);
    assert!(Kit::tree(&kit.system.data_root).iter().all(|p| !p.contains("run-")), "{:?}", Kit::tree(&kit.system.data_root));
}

// spec: EXT-147
#[test]
fn ext_147_a_second_import_asks_again_by_choosing_a_folder_again() {
    let kit = Kit::new("second");
    kit.script.proposes(vec![note("A.md", "one")]);
    import(&kit, "First").unwrap();
    let Err(Stop::Failed(why)) = import(&kit, "First") else { panic!("the same folder twice") };
    assert!(why.contains("in the vault already"), "{why}");
    assert_eq!(read(kit.vault.join("First/A.md")), "one", "nothing was replaced");
    // another folder is another consent
    import(&kit, "Second").unwrap();
    assert!(kit.vault.join("Second/A.md").is_file());
    // an import with no folder of its own is no import
    assert!(matches!(import(&kit, ""), Err(Stop::Failed(why)) if why.contains("folder of its own")));
}

// spec: EXT-147
#[test]
fn ext_147_a_write_outside_the_chosen_folder_and_the_media_folder_is_refused_and_so_is_a_folder_that_existed() {
    let kit = Kit::new("outside");
    // names that climb, are absolute, hidden, or that a platform cannot hold refuse the whole import
    for bad in ["../x.md", "/abs.md", "a/../../b.md", ".shale/x.md", ".hidden.md", "a//b.md", "con.md", "a:b.md", "x\\y.md", "trailing .md", "dot./x.md", "no-extension", "x.txt"] {
        let got = plan(&collected(&[("Fine.md", "x"), (bad, "y")]), &kit.vault, Path::new("Wiki"), &Reuse::Never);
        assert!(got.is_err(), "{bad:?} was accepted");
        assert!(!kit.vault.join("Wiki").exists());
    }
    // a name twice, also with other capitals
    assert!(plan(&collected(&[("A.md", "x"), ("a.md", "y")]), &kit.vault, Path::new("Wiki"), &Reuse::Never).unwrap_err().contains("twice"));
    // a folder that exists is refused, and nothing in it is touched
    std::fs::create_dir_all(kit.vault.join("Taken")).unwrap();
    std::fs::write(kit.vault.join("Taken/Mine.md"), "mine").unwrap();
    let e = plan(&collected(&[("A.md", "x")]), &kit.vault, Path::new("Taken"), &Reuse::Never).unwrap_err();
    assert!(e.contains("in the vault already"), "{e}");
    // the folder itself must be a name that works everywhere and is not hidden
    for folder in ["a/.hidden", ".shale", "x/con", "q:r"] {
        assert!(plan(&collected(&[("A.md", "x")]), &kit.vault, Path::new(folder), &Reuse::Never).is_err(), "{folder}");
    }
    assert_eq!(read(kit.vault.join("Taken/Mine.md")), "mine");
}

// spec: EXT-147
#[test]
fn ext_147_an_existing_folder_or_a_name_that_escapes_is_refused_and_no_file_is_replaced() {
    let kit = Kit::new("replace");
    // a media file that is there already is kept and the new one is numbered
    let media_dir = today_media_dir(&kit.vault);
    std::fs::create_dir_all(kit.vault.join(&media_dir)).unwrap();
    std::fs::write(kit.vault.join(&media_dir).join("manual.pdf"), "MINE").unwrap();
    kit.script.writes("media/0", b"PDF-BYTES");
    kit.script.proposes(vec![note("Page.md", "see !{{file:manual.pdf}}"), file("manual.pdf", "media/0", b"PDF-BYTES")]);
    import(&kit, "Office").unwrap();
    assert_eq!(read(kit.vault.join(&media_dir).join("manual.pdf")), "MINE", "an existing file is kept");
    assert_eq!(read(kit.vault.join(&media_dir).join("manual 2.pdf")), "PDF-BYTES");
    assert!(read(kit.vault.join("Office/Page.md")).contains("[[") && read(kit.vault.join("Office/Page.md")).contains("manual 2.pdf|manual 2.pdf]]"));
    // a media id that would climb is a name, never a path
    let c = Collected { files: vec![super::run::File { media_id: "../../evil:..\\x.png".into(), path: kit.dir.join("none"), size: 0, sha256: String::new() }], ..collected(&[("A.md", "x")]) };
    let got = plan(&c, &kit.vault, Path::new("Other"), &Reuse::Never).unwrap();
    let paths = got.media_paths();
    assert!(paths[0].starts_with(&format!("{media_dir}/")) && !paths[0][media_dir.len() + 1..].contains(['/', '\\', ':']), "{paths:?}");
}

// spec: EXT-147, IMP-098
#[test]
fn ext_147_a_failed_write_leaves_the_vault_as_it_was_and_the_stage_is_removed() {
    let kit = Kit::new("rollback");
    kit.script.writes("media/0", b"PNG");
    kit.script.proposes(vec![note("Page.md", "x"), file("a.png", "media/0", b"PNG")]);
    // the media folder of the plan is below a file: placing the first media file fails after the notes were put in place
    let top = today_media_dir(&kit.vault).split('/').next().unwrap().to_string();
    std::fs::write(kit.vault.join(&top), "a file where the media folder should be").unwrap();
    let Err(Stop::Failed(why)) = import(&kit, "Office") else { panic!("the write fails") };
    assert!(why.contains("nothing was imported"), "{why}");
    assert!(!kit.vault.join("Office").exists(), "the notes that were put in place are removed again");
    assert_eq!(read(kit.vault.join(&top)), "a file where the media folder should be");
    assert!(!kit.vault.join(".shale/import-stage").exists(), "the stage is removed");
    assert_eq!(Kit::tree(&kit.vault), [".shale".to_string(), top]);
}

// spec: EXT-147, DATA-003
#[test]
fn ext_147_an_import_that_fails_late_takes_back_only_what_nobody_changed_and_names_the_rest() {
    use shale_fsio::fault::{also, arm, Fault, Step};
    let kit = Kit::new("rollback-changed");
    let out = kit.dir.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let mut c = collected(&[("A.md", "one"), ("sub/B.md", "two")]);
    for name in ["a.png", "b.png", "c.png"] {
        std::fs::write(out.join(name), name).unwrap();
        c.files.push(super::run::File { media_id: name.into(), path: out.join(name), size: name.len() as u64, sha256: crate::digest::sha256_hex(name.as_bytes()) });
    }
    let plan = plan(&c, &kit.vault, Path::new("Wiki"), &Reuse::Never).unwrap();
    // once two media files are in place, another program saves a note and a picture of the import, adds a note of its own and takes the name of the
    // third picture, so that this one cannot be placed
    let (wiki, media) = (kit.vault.join("Wiki"), kit.vault.join(today_media_dir(&kit.vault)));
    let their = std::rc::Rc::new({
        let (wiki, media) = (wiki.clone(), media.clone());
        move || {
            if media.join("b.png").exists() && !media.join("c.png").exists() {
                std::fs::write(wiki.join("A.md"), "one, and the words of a person").unwrap();
                std::fs::write(wiki.join("Mine.md"), "mine").unwrap();
                std::fs::write(media.join("a.png"), "drawn on").unwrap();
                std::fs::write(media.join("c.png"), "their picture").unwrap();
            }
        }
    });
    let armed = arm(Step::Rename, 0, Fault::Run(Box::new(|| {})));
    for k in 1..100 {
        let their = their.clone();
        also(Step::Rename, k, Fault::Run(Box::new(move || their())));
    }
    // the break: `remove_file` of every placed file and `remove_dir_all` of the folder
    let why = super::write::write(&plan, &kit.vault).unwrap_err();
    drop(armed);
    assert_eq!(read(wiki.join("A.md")), "one, and the words of a person");
    assert_eq!(read(wiki.join("Mine.md")), "mine");
    assert_eq!(read(media.join("a.png")), "drawn on");
    assert_eq!(read(media.join("c.png")), "their picture");
    assert!(!wiki.join("sub").exists() && !media.join("b.png").exists(), "what nobody touched is taken back: {:?}", Kit::tree(&kit.vault));
    assert!(["Wiki/A.md", "Wiki/Mine.md", "a.png"].iter().all(|n| why.contains(n)) && !why.contains("B.md") && !why.contains("nothing was imported"), "{why}");
    assert!(!kit.vault.join(".shale/import-stage").exists(), "the stage is removed");
}

// spec: SEC-047, SEC-056, SEC-079, EXT-147
#[test]
fn sec_056_a_linked_media_folder_gets_no_file_and_the_import_is_rolled_back() {
    let kit = Kit::new("linked-media");
    kit.script.writes("media/0", b"PNG");
    kit.script.proposes(vec![note("Page.md", "x"), file("a.png", "media/0", b"PNG")]);
    let outside = kit.dir.join("elsewhere");
    std::fs::create_dir_all(&outside).unwrap();
    let top = today_media_dir(&kit.vault).split('/').next().unwrap().to_string();
    if !crate::test_links::link_dir(&outside, &kit.vault.join(&top)) {
        return;
    }
    let Err(Stop::Failed(why)) = import(&kit, "Office") else { panic!("a linked media folder refuses the import") };
    assert!(why.contains("nothing was imported"), "{why}");
    assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0, "nothing reached the folder behind the link");
    assert!(!kit.vault.join("Office").exists());
}

// spec: EXT-147, SEC-041
#[test]
fn ext_147_sec_041_a_body_with_a_wiki_link_or_an_embed_is_neutralised_and_only_a_reference_becomes_a_link() {
    let kit = Kit::new("sec-041");
    kit.script.writes("media/0", b"PNG");
    let body = "[[Private note]] ![[@Library/secret.png]] <script>alert(1)</script> file:///etc/passwd\n\nSee {{note:Other}} and !{{file:pic.png|120}} and {{note:../escape}} and {{note:gone}}.\n";
    kit.script.proposes(vec![note("Page.md", body), note("Other.md", "o"), file("pic.png", "media/0", b"PNG")]);
    import(&kit, "Office").unwrap();
    let text = read(kit.vault.join("Office/Page.md"));
    let media = today_media_dir(&kit.vault);
    assert!(text.contains("\\[[Private note]]") && text.contains("!\\[[@Library/secret.png]]") && text.contains("\\<script>alert(1)\\</script>") && text.contains("file\\:///etc/passwd"), "{text}");
    // the references the host resolved are the only links: a note of this import, a file of it; what is not in the import is text
    assert!(text.contains("See [[Office/Other]] and ![[") && text.contains(&format!("![[{media}/pic.png|120]]")), "{text}");
    assert!(text.contains("and escape and gone."), "a reference to nothing of this import is its text: {text}");
    // a label cannot close the link it is in or add a target
    kit.script.proposes(vec![note("L.md", "{{note:L|a]] [[Private|b}} {{note:L|x\ny}}"), note("M.md", "x")]);
    import(&kit, "Labels").unwrap();
    let text = read(kit.vault.join("Labels/L.md"));
    assert!(text.contains("[[Labels/L|a ") && text.contains("[[Labels/L|x y]]") && !text.contains("[[Private") && !text.contains("|b]]"), "{text}");
}

// spec: EXT-147
#[test]
fn ext_147_media_are_named_numbered_and_placed_by_the_host() {
    let kit = Kit::new("media");
    for (i, bytes) in [b"1", b"2", b"3"].iter().enumerate() {
        kit.script.writes(&format!("media/{i}"), *bytes);
    }
    kit.script.proposes(vec![note("P.md", "!{{file:ns:a.png}} !{{file:ns-a.png}} {{file:b.pdf|The b}} !{{file:b.pdf||T}}"), file("ns:a.png", "media/0", b"1"), file("ns-a.png", "media/1", b"2"), file("b.pdf", "media/2", b"3")]);
    import(&kit, "Office").unwrap();
    let dir = today_media_dir(&kit.vault);
    // `-` for `:`, ` 2` for a name that another file of the import has, never a replaced file
    assert_eq!(read(kit.vault.join(&dir).join("ns-a.png")), "1");
    assert_eq!(read(kit.vault.join(&dir).join("ns-a 2.png")), "2");
    assert_eq!(read(kit.vault.join(&dir).join("b.pdf")), "3");
    let text = read(kit.vault.join("Office/P.md"));
    assert_eq!(text, format!("![[{dir}/ns-a.png]] ![[{dir}/ns-a 2.png]] [[{dir}/b.pdf|The b]] [[{dir}/b.pdf|T]]"));
}

// spec: EXT-484
#[cfg(unix)]
#[test]
fn ext_484_a_media_file_the_helper_marked_executable_arrives_in_the_vault_as_a_plain_file() {
    use std::os::unix::fs::PermissionsExt;
    let kit = Kit::new("media-mode");
    kit.script.executable.store(true, std::sync::atomic::Ordering::SeqCst);
    kit.script.writes("media/0", b"#!/bin/sh\n");
    kit.script.proposes(vec![note("P.md", "{{file:ns:run.pdf}}"), file("ns:run.pdf", "media/0", b"#!/bin/sh\n")]);
    import(&kit, "Office").unwrap();
    let to = kit.vault.join(today_media_dir(&kit.vault)).join("ns-run.pdf");
    assert_eq!(std::fs::metadata(&to).unwrap().permissions().mode() & 0o111, 0);
}

// spec: EXT-147, IMP-099, IMP-101, IMP-103
#[test]
fn ext_147_a_media_file_the_vault_holds_already_is_linked_and_not_written_again() {
    let kit = Kit::new("dedup");
    let bytes: Vec<u8> = (0..6000u32).map(|i| (i % 251) as u8).collect();
    // the vault holds these bytes already below its media folder, and the index lists them
    std::fs::create_dir_all(kit.vault.join("z_media/old")).unwrap();
    std::fs::write(kit.vault.join("z_media/old/first.png"), &bytes).unwrap();
    crate::media::dedup::record(&kit.vault, Path::new("z_media/old/first.png"));
    kit.script.writes("media/0", &bytes);
    kit.script.writes("media/1", b"small");
    kit.script.proposes(vec![note("P.md", "!{{file:ns:again.png}} {{file:ns:again.png}} !{{file:tiny.png}}"), file("ns:again.png", "media/0", &bytes), file("tiny.png", "media/1", b"small")]);
    import(&kit, "Office").unwrap();
    let text = read(kit.vault.join("Office/P.md"));
    let new = today_media_dir(&kit.vault);
    // the first copy is linked, with the source's own file name as the text of a link; no second copy was made
    assert!(text.starts_with("![[z_media/old/first.png]] [[z_media/old/first.png|again.png]] "), "{text}");
    assert!(!kit.vault.join(&new).join("ns-again.png").exists(), "nothing was written for it");
    // a file below the size that is looked up (IMP-106) is written as always
    assert!(text.contains(&format!("![[{new}/tiny.png]]")) && kit.vault.join(&new).join("tiny.png").is_file(), "{text}");
}

// spec: EXT-147
#[test]
fn ext_147_the_properties_are_one_scalar_each_and_a_value_with_a_line_break_is_quoted() {
    let kit = Kit::new("properties");
    let props = vec![
        Property { key: "source".into(), value: PropertyValue::Text("start\nwith: a \"colon\"".into()) },
        Property { key: "created".into(), value: PropertyValue::Date("2023-11-14".into()) },
        Property { key: "modified".into(), value: PropertyValue::Date("tomorrow\n--- x".into()) },
        Property { key: "tags".into(), value: PropertyValue::List(vec!["a, b".into(), "c".into()]) },
        Property { key: "empty".into(), value: PropertyValue::List(Vec::new()) },
    ];
    kit.script.proposes(vec![Proposal::Note { path: "P.md".into(), name_hint: "P".into(), text: "body".into(), properties: props, text_blob: None }]);
    import(&kit, "Office").unwrap();
    assert_eq!(read(kit.vault.join("Office/P.md")), "---\nsource: \"start with: a \\\"colon\\\"\"\ncreated: 2023-11-14\nmodified: \"tomorrow --- x\"\ntags:\n  - \"a, b\"\n  - \"c\"\n---\n\nbody");
}

// spec: EXT-147
#[test]
fn ext_147_the_report_note_is_in_the_import_folder_and_the_summary_is_plain() {
    let kit = Kit::new("report");
    *kit.script.summary.lock().unwrap() = ImporterSummary { headline: "2 pages\nand more".into(), lines: vec!["kept as text: <fancy>\n(1 page)".into()], findings: 1, notes: vec!["a\tnote".into()], report: Some("Report.md".into()) };
    kit.script.proposes(vec![note("A.md", "x"), note("Report.md", "# Report")]);
    let done = import(&kit, "Office").unwrap();
    assert!(kit.vault.join("Office/Report.md").is_file());
    assert_eq!(done.summary.report.as_deref(), Some("Report.md"));
    assert_eq!((done.summary.headline.as_str(), done.summary.lines[0].as_str(), done.summary.notes[0].as_str()), ("2 pages and more", "kept as text: <fancy> (1 page)", "a note"));
    // a report that is no note of the import is dropped
    *kit.script.summary.lock().unwrap() = ImporterSummary { report: Some("Nothing.md".into()), ..ImporterSummary::default() };
    assert_eq!(import(&kit, "Again").unwrap().summary.report, None);
}

// spec: EXT-147, EXT-148, IMP-093
#[test]
fn ext_148_imp_093_a_reference_becomes_the_link_of_the_old_importer() {
    let kit = Kit::new("links");
    kit.script.proposes(vec![
        note("Office.md", "See {{note:printers/printers}} and {{note:it/network|the network}} and {{note:printers/printers#Setup|how}} and {{note:#local}} and !{{note:it/network}}"),
        note("printers/printers.md", "p"),
        note("it/network.md", "n"),
    ]);
    import(&kit, "Office").unwrap();
    assert_eq!(read(kit.vault.join("Office/Office.md")), "See [[Office/printers/printers]] and [[Office/it/network|the network]] and [[Office/printers/printers#Setup|how]] and [[#local]] and ![[Office/it/network]]");
}

// spec: EXT-482
#[test]
fn ext_482_a_media_file_that_changed_after_the_run_looked_at_it_refuses_the_import_and_leaves_nothing_in_the_vault() {
    let kit = Kit::new("changed-media");
    let out = kit.dir.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let from = out.join("a.png");
    let collected = |bytes: &[u8]| {
        std::fs::write(&from, bytes).unwrap();
        let mut c = collected(&[("A.md", "one")]);
        c.files.push(super::run::File { media_id: "a.png".into(), path: from.clone(), size: bytes.len() as u64, sha256: crate::digest::sha256_hex(bytes) });
        c
    };
    // another content of the same size, a longer one, a shorter one
    for after in [&b"picture-B"[..], b"picture-A and more", b"pic"] {
        let plan = plan(&collected(b"picture-A"), &kit.vault, Path::new("Wiki"), &Reuse::Never).unwrap();
        std::fs::write(&from, after).unwrap();
        let why = super::write::write(&plan, &kit.vault).unwrap_err();
        assert!(why.contains("not what the importer said"), "{why}");
        assert_eq!(Kit::tree(&kit.vault), [".shale"], "nothing is in the vault, no stage is left");
    }
}

// spec: EXT-482
#[cfg(unix)]
#[test]
fn ext_482_a_media_file_that_became_a_link_is_not_followed() {
    let kit = Kit::new("linked-media");
    let out = kit.dir.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let (from, other) = (out.join("a.png"), kit.dir.join("other"));
    std::fs::write(&from, "same").unwrap();
    std::fs::write(&other, "same").unwrap();
    let mut c = collected(&[("A.md", "one")]);
    c.files.push(super::run::File { media_id: "a.png".into(), path: from.clone(), size: 4, sha256: crate::digest::sha256_hex(b"same") });
    let plan = plan(&c, &kit.vault, Path::new("Wiki"), &Reuse::Never).unwrap();
    std::fs::remove_file(&from).unwrap();
    std::os::unix::fs::symlink(&other, &from).unwrap();
    assert!(super::write::write(&plan, &kit.vault).is_err());
    assert_eq!(Kit::tree(&kit.vault), [".shale"]);
}

// spec: EXT-480, EXT-482
#[test]
fn ext_480_a_full_disk_while_the_media_are_staged_ends_the_import_with_a_message_and_nothing_in_the_vault() {
    let kit = Kit::new("full-disk");
    let out = kit.dir.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let from = out.join("a.png");
    std::fs::write(&from, "picture").unwrap();
    let mut c = collected(&[]);
    c.files.push(super::run::File { media_id: "a.png".into(), path: from, size: 7, sha256: crate::digest::sha256_hex(b"picture") });
    let plan = plan(&c, &kit.vault, Path::new("Wiki"), &Reuse::Never).unwrap();
    let full = shale_fsio::fault::arm(shale_fsio::fault::Step::Write, 0, shale_fsio::fault::Fault::NoSpace);
    let why = super::write::write(&plan, &kit.vault).unwrap_err();
    drop(full);
    assert!(why.contains("nothing was imported"), "{why}");
    assert_eq!(Kit::tree(&kit.vault), [".shale"]);
}

// spec: DATA-050
#[test]
fn data_050_an_import_whose_vault_goes_during_the_run_puts_nothing_in_place() {
    // the break: `write_path` without `place::check_noted` (the notes are renamed into the empty folder)
    fn take_away(root: &Path) {
        std::fs::rename(root, root.with_extension("away")).unwrap();
        std::fs::create_dir(root).unwrap();
    }
    let kit = Kit::new("vault-goes");
    crate::vault::place::note(&kit.vault);
    let away = kit.vault.with_extension("away");
    let plan = plan(&collected(&[("A.md", "one")]), &kit.vault, Path::new("Wiki"), &Reuse::Never).unwrap();

    super::write::BEFORE_PLACE.set(Some(take_away));
    let why = super::write::write(&plan, &kit.vault).unwrap_err();
    assert!(why.contains("nothing was imported"), "{why}");
    assert!(Kit::tree(&kit.vault).is_empty(), "nothing is made in the empty folder");
    assert!(!away.join("Wiki").exists(), "nothing was put in place");

    // away before the run starts: nothing is staged either
    let why = super::write::write(&plan, &kit.vault).unwrap_err();
    assert!(why.contains("nothing was imported"), "{why}");
    assert!(Kit::tree(&kit.vault).is_empty());
    crate::vault::place::forget(&kit.vault);
}
