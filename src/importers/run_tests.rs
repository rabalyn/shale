//! EXT-146: the helper's run over the protocol: what it is told, the pages, the checks of every proposal, cancel. The helper is a fake that
//! does what a script says, so a helper that lies is tested too.

use super::run::{run, Job, Stop, MAX_FILE_BYTES};
use super::testkit::{file, note, Kit, Quiet};
use shale_source_protocol::{BlobHandle, Proposal};
use std::path::Path;
use std::sync::atomic::Ordering;

fn go(kit: &Kit, control: &mut Quiet) -> Result<super::run::Collected, Stop> {
    let importer = kit.importer();
    let output = kit.dir.join("out");
    std::fs::create_dir_all(&output).unwrap();
    let mut launcher = kit.system.launchers.importer("wiki", importer.helper.clone(), shale_source_protocol::Capabilities::default(), &kit.dir.join("in"), &output).unwrap();
    run(&Job { importer: &importer, input: &kit.dir.join("in"), output: &output, folder_name: "Wiki", source_name: "wiki.tar", left_out: &[] }, launcher.as_mut(), control)
}

// spec: EXT-146
#[test]
fn ext_146_the_helper_reads_only_the_input_and_writes_only_the_output_and_proposes_notes_files_and_a_report() {
    let kit = Kit::new("run-good");
    kit.script.writes("media/0", b"PNG-BYTES");
    kit.script.proposes(vec![note("Wiki.md", "# Wiki"), note("sub/Page.md", "text"), file("ns:pic.png", "media/0", b"PNG-BYTES"), note("Import report.md", "# Report")]);
    kit.script.summary.lock().unwrap().headline = "2 pages and 1 media file".into();
    let mut control = Quiet::default();
    let got = go(&kit, &mut control).unwrap();
    assert_eq!(got.notes.iter().map(|n| n.path.as_str()).collect::<Vec<_>>(), ["Wiki.md", "sub/Page.md", "Import report.md"]);
    assert_eq!(got.files.len(), 1);
    assert_eq!((got.files[0].media_id.as_str(), got.files[0].size), ("ns:pic.png", 9));
    assert_eq!(std::fs::read(&got.files[0].path).unwrap(), b"PNG-BYTES");
    assert!(got.files[0].path.starts_with(kit.dir.join("out")), "a file is one of the output folder");
    assert_eq!(got.summary.headline, "2 pages and 1 media file");
    assert_eq!(control.steps, ["reading"], "the helper's progress reaches the caller");
    // the helper is told the folders and the key of its task; the key is `<add-on>/<importer>-run`
    let said = kit.script.runs.lock().unwrap()[0].clone();
    assert_eq!((said.task.as_str(), said.output.as_str()), ("wiki/import-run", kit.dir.join("out").to_str().unwrap()));
}

// spec: EXT-146
#[test]
fn ext_146_the_proposals_come_in_pages_and_every_page_is_taken() {
    let kit = Kit::new("run-pages");
    *kit.script.per_page.lock().unwrap() = Some(2);
    kit.script.proposes((0..5).map(|i| note(&format!("n{i}.md"), "x")).collect());
    let got = go(&kit, &mut Quiet::default()).unwrap();
    assert_eq!(got.notes.len(), 5);
    assert_eq!(got.notes[4].path, "n4.md");
}

// spec: EXT-146
#[test]
fn ext_146_a_proposal_over_the_limits_is_refused_with_the_reason() {
    let refused = |tag: &str, script: &dyn Fn(&Kit), expect: &str| {
        let kit = Kit::new(tag);
        script(&kit);
        let Err(Stop::Failed(why)) = go(&kit, &mut Quiet::default()) else { panic!("{tag}: it was accepted") };
        assert!(why.contains(expect), "{tag}: {why}");
    };
    // a file that is not what the helper said: another size, another hash
    refused(
        "hash",
        &|k| {
            k.script.writes("media/0", b"OTHER");
            k.script.proposes(vec![file("a.png", "media/0", b"PNG-BYTES")]);
        },
        "size or SHA-256",
    );
    refused("missing", &|k| k.script.proposes(vec![file("a.png", "media/missing", b"x")]), "cannot be read");
    // a path that climbs out of the output folder, or is absolute, is no path of a blob
    for path in ["../secret", "/etc/passwd", "a/../../b", "C:/x"] {
        refused("climb", &|k| k.script.proposes(vec![Proposal::File { media_id: "a".into(), blob: BlobHandle { path: path.into(), size: 1, sha256: "0".repeat(64) } }]), "plain relative path");
    }
    // a note of a path that is no path
    refused("bad-note", &|k| k.script.proposes(vec![note("../x.md", "x")]), "plain relative path");
    // a file over the size limit of one file
    refused("big", &|k| k.script.proposes(vec![Proposal::File { media_id: "a".into(), blob: BlobHandle { path: "media/0".into(), size: MAX_FILE_BYTES + 1, sha256: "0".repeat(64) } }]), "larger than");
    // a link in the output folder is no file of it
    #[cfg(unix)]
    refused(
        "link",
        &|k| {
            std::fs::create_dir_all(k.dir.join("out/media")).unwrap();
            std::fs::write(k.dir.join("elsewhere"), b"SECRET").unwrap();
            std::os::unix::fs::symlink(k.dir.join("elsewhere"), k.dir.join("out/media/0")).unwrap();
            k.script.proposes(vec![file("a.png", "media/0", b"SECRET")]);
        },
        "not a plain file",
    );
}

// spec: EXT-146
#[test]
fn ext_146_the_limits_of_the_manifest_cap_the_entries_and_the_host_caps_the_manifest() {
    let kit = Kit::new("run-caps");
    let mut importer = kit.importer();
    importer.decl.limits.entries = Some(2);
    kit.script.proposes((0..3).map(|i| note(&format!("n{i}.md"), "x")).collect());
    let output = kit.dir.join("out");
    std::fs::create_dir_all(&output).unwrap();
    let mut launcher = kit.system.launchers.importer("wiki", importer.helper.clone(), shale_source_protocol::Capabilities::default(), &kit.dir, &output).unwrap();
    let job = Job { importer: &importer, input: &kit.dir, output: &output, folder_name: "W", source_name: "w", left_out: &[] };
    let Err(Stop::Failed(why)) = run(&job, launcher.as_mut(), &mut Quiet::default()) else { panic!("three entries over a limit of two") };
    assert!(why.contains("more than 2 entries"), "{why}");
    // a manifest that asks for more than the host allows gets the host's limit
    importer.decl.limits.entries = Some(u64::MAX);
    importer.decl.limits.bytes = Some(u64::MAX);
    let mut launcher = kit.system.launchers.importer("wiki", importer.helper.clone(), shale_source_protocol::Capabilities::default(), &kit.dir, &output).unwrap();
    let job = Job { importer: &importer, input: &kit.dir, output: &output, folder_name: "W", source_name: "w", left_out: &[] };
    assert_eq!(run(&job, launcher.as_mut(), &mut Quiet::default()).unwrap().notes.len(), 3);
}

// spec: EXT-146
#[test]
fn ext_146_a_cancelled_import_writes_nothing() {
    let kit = Kit::new("run-cancel");
    kit.script.hang.store(true, Ordering::SeqCst);
    kit.script.proposes(vec![note("A.md", "text")]);
    let mut control = Quiet { cancel_on_progress: true, ..Quiet::default() };
    assert_eq!(go(&kit, &mut control).unwrap_err(), Stop::Cancelled);
    assert_eq!(*kit.script.cancels.lock().unwrap(), ["wiki/import-run"], "the helper is told which task to stop");
    // through the whole import: the vault is as it was
    let importer = kit.importer();
    let before = Kit::tree(&kit.vault);
    let source = kit.dir.join("src");
    std::fs::create_dir_all(&source).unwrap();
    let request = super::start::Request { importer: &importer, source: &source, vault_root: &kit.vault, folder: Path::new("Wiki"), dry_run: false };
    let mut control = Quiet { cancel_on_progress: true, ..Quiet::default() };
    assert_eq!(super::start::start(&kit.system.world(), &request, &mut control).unwrap_err(), Stop::Cancelled);
    assert_eq!(Kit::tree(&kit.vault), before);
    assert!(Kit::tree(&kit.system.data_root).iter().all(|p| !p.contains("run-")), "the output folder is gone");
}

// spec: EXT-146, EXT-004
#[test]
fn ext_146_a_helper_that_is_not_the_add_on_or_lacks_the_feature_or_ends_early_is_refused() {
    let kit = Kit::new("run-hello");
    *kit.script.id.lock().unwrap() = Some("other".into());
    let Err(Stop::Failed(why)) = go(&kit, &mut Quiet::default()) else { panic!("another add-on") };
    assert!(why.contains("not \"wiki\""), "{why}");
    *kit.script.id.lock().unwrap() = None;
    *kit.script.features.lock().unwrap() = Some(Vec::new());
    let Err(Stop::Failed(why)) = go(&kit, &mut Quiet::default()) else { panic!("no importers feature") };
    assert!(why.contains("update them together"), "{why}");
    *kit.script.features.lock().unwrap() = None;
    kit.script.die.store(true, Ordering::SeqCst);
    let Err(Stop::Failed(why)) = go(&kit, &mut Quiet::default()) else { panic!("a helper that ends") };
    assert!(why.contains("ended before it answered"), "{why}");
}

// spec: EXT-146, EXT-031, EXT-145, EXT-480
#[test]
fn ext_146_the_sandbox_policy_of_an_importer_reads_the_input_and_writes_only_its_own_folder() {
    use crate::extension::launch::{work_dir, ProcessLauncher};
    let d = test_dir::TestDir::new("importer-policy");
    let (input, data_root) = (d.join("in"), d.join("data"));
    std::fs::create_dir_all(&input).unwrap();
    let output = d.join("out");
    let launcher = ProcessLauncher::new("wiki", d.join("shale-source-wiki"), data_root.clone()).unwrap().reads(input.clone()).writes(output.clone());
    let dir = std::path::absolute(work_dir(&data_root, "wiki")).unwrap();
    let policy = launcher.policy(&dir);
    let input = std::path::absolute(&input).unwrap();
    assert!(policy.read.contains(&input), "the input folder is read");
    assert!(!policy.write.contains(&input) && !policy.write.iter().any(|w| input.starts_with(w) && w != Path::new("/dev/null")), "and never written");
    let output = std::path::absolute(&output).unwrap();
    assert!(policy.write.iter().all(|w| w == Path::new("/dev/null") || w.starts_with(&dir) || *w == output), "the helper writes its own folder and the run's output folder: {:?}", policy.write);
    assert!(!policy.network && policy.ports.is_empty(), "no network");
    // a launcher that was not given the folder gives no read access to it
    let other = ProcessLauncher::new("wiki", d.join("shale-source-wiki"), data_root).unwrap().policy(&dir);
    assert!(!other.read.contains(&input));
}

// spec: EXT-482
#[test]
fn ext_482_the_text_of_a_note_is_checked_on_the_very_bytes_that_are_used() {
    let d = test_dir::TestDir::new("importer-proposed");
    let (path, said) = (d.join("note"), crate::digest::sha256_hex(b"proposed"));
    std::fs::write(&path, b"proposed").unwrap();
    assert_eq!(super::run::proposed_bytes(&path, 8, &said).unwrap(), b"proposed");
    // another file of the same length took its place after it was looked at
    std::fs::write(&path, b"replaced").unwrap();
    assert!(super::run::proposed_bytes(&path, 8, &said).is_err());
}

// spec: EXT-482
#[cfg(unix)]
#[test]
fn ext_482_a_link_in_the_place_of_a_note_text_is_not_followed() {
    let d = test_dir::TestDir::new("importer-proposed-link");
    std::fs::write(d.join("other"), b"proposed").unwrap();
    std::os::unix::fs::symlink(d.join("other"), d.join("note")).unwrap();
    assert!(super::run::proposed_bytes(&d.join("note"), 8, &crate::digest::sha256_hex(b"proposed")).is_err());
}

// spec: EXT-480
#[cfg(not(windows))]
#[test]
fn ext_480_the_output_folder_of_an_importer_is_in_the_cores_place_and_what_a_killed_run_left_is_removed() {
    use super::start::{start, Request};
    let kit = Kit::new("output-place");
    kit.script.proposes(vec![note("A.md", "one")]);
    let place = crate::extension::launch::host_dir(&kit.system.data_root, "wiki");
    let base = crate::fsutil::private_temp_root_in(
        &{
            std::fs::create_dir_all(&place).unwrap();
            place.clone()
        },
        "shale-importer-out",
    )
    .unwrap();
    let (old, new) = (base.join("run-old"), base.join("run-new"));
    for d in [&old, &new] {
        std::fs::create_dir(d).unwrap();
    }
    let long_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(8 * 24 * 60 * 60);
    std::fs::File::open(&old).unwrap().set_modified(long_ago).unwrap();
    let importer = kit.importer();
    let source = kit.dir.join("src");
    std::fs::create_dir_all(&source).unwrap();
    let request = Request { importer: &importer, source: &source, vault_root: &kit.vault, folder: Path::new("Wiki"), dry_run: false };
    start(&kit.system.world(), &request, &mut Quiet::default()).unwrap();
    assert!(!old.exists() && new.exists(), "only what is older than a week goes");
    let left: Vec<_> = std::fs::read_dir(&base).unwrap().flatten().map(|e| e.file_name()).collect();
    assert_eq!(left, ["run-new"], "the run's own folder is gone");
}
