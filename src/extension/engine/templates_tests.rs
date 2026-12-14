//! A template set built by a `latex` engine (EXT-273, EXT-274): the call with a helper that proposes a set (the test engine of `testkit.rs`), what the host checks of the proposed set
//! before it takes it, cancel and the wall limit, and the check of the folder on its own.

use super::call::Ticket;
use super::folder::InputFolder;
use super::templates::{build, check_set, Proposed, TemplatesJob, TemplatesRun};
use super::testkit::{latex_engine, launcher as fake, Act, Script, Ticks};
use crate::busy::Cancel;
use crate::extension::engine::run::EngineError;
use serde_json::{json, Value};
use shale_source_protocol::{EngineOutcome, LatexOptions, SetSummary, TaskProgress, TemplateInput, TemplateRecipe, TemplateSource, TemplatesResult};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;
use test_dir::TestDir;

pub(crate) const KIND: &str = "name = \"Thesis\"\nmapping = \"article\"\nclass = \"uni\"\n";
pub(crate) const SET_TOML: &str = "name = \"Uni Test\"\nimported_at = \"2026-12-13\"\n\n[source]\nkind = \"local\"\npath = \"/somewhere\"\n";

/// The files of a good proposed set.
pub(crate) fn good_files() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("set.toml", SET_TOML.as_bytes().to_vec()),
        ("README.md", b"# Uni".to_vec()),
        ("settings.toml", b"accent = \"2\"\n".to_vec()),
        ("tex/uni.cls", b"\\ProvidesClass{uni}".to_vec()),
        ("tex/img/logo.png", b"png".to_vec()),
        ("kinds/thesis.toml", KIND.as_bytes().to_vec()),
        ("starters/thesis.md", b"# Mine".to_vec()),
    ]
}

pub(crate) fn summary_of(files: &[(&str, Vec<u8>)]) -> SetSummary {
    let mut kinds: Vec<String> = files.iter().filter_map(|(f, _)| f.strip_prefix("kinds/").and_then(|k| k.strip_suffix(".toml")).map(String::from)).collect();
    kinds.sort();
    SetSummary { id: "uni-test".into(), name: "Uni Test".into(), version: None, kinds, files: files.len() as u32, bytes: files.iter().map(|(_, b)| b.len() as u64).sum(), logo_needed: false, packages: vec![] }
}

pub(crate) fn put_all(dir: &Path, files: &[(&str, Vec<u8>)]) {
    for (rel, bytes) in files {
        let path = rel.split('/').fold(dir.to_path_buf(), |p, part| p.join(part));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
}

/// The recipe of an entry that has nothing but its name, a note and its settings.
pub(crate) fn recipe(id: &str) -> TemplateRecipe {
    TemplateRecipe {
        id: id.into(),
        name: "Uni Test".into(),
        version: None,
        signature: None,
        version_class: None,
        adapter: false,
        copy: vec![],
        ins: vec![],
        wrappers: vec![],
        kinds: vec![],
        starters: vec![],
        settings: "accent = \"2\"\n".into(),
        readme: "# Uni".into(),
        packages: vec![],
        logo_file: None,
        accent: None,
    }
}

fn run() -> TemplatesRun {
    TemplatesRun {
        input: TemplateInput::Archive { file: "archive".into() },
        recipe: Some(recipe("uni-test")),
        known: vec![],
        source: TemplateSource::Local { path: "/somewhere".into() },
        name: None,
        imported_at: "2026-12-13".into(),
        single_root: true,
    }
}

pub(crate) fn done_value(summary: SetSummary) -> Value {
    serde_json::to_value(TemplatesResult::done(summary)).unwrap()
}

/// A job for an engine with the wall limit `wall`: the archive is in the input folder, a scratch folder is made; the base of the run.
fn rig(tag: &str, wall: u64) -> (TestDir, TemplatesJob, PathBuf) {
    let dir = TestDir::new(tag);
    let mut input = InputFolder::create(&dir.join("data")).unwrap().with_scratch().unwrap();
    input.put_text("archive", b"PK fake archive").unwrap();
    let base = input.dirs().base.clone();
    let latex = LatexOptions::new(&dir.join("tex-bin").display().to_string());
    (dir, TemplatesJob::new(latex_engine(wall, 100, 1 << 20), input, latex, run()), base)
}

fn no_progress(_: &TaskProgress) {}

pub(crate) fn answering(value: Value, set: Vec<(&str, Vec<u8>)>) -> Script {
    Script { act: Act::Answer(value), set: set.into_iter().map(|(n, b)| (n.to_string(), b)).collect(), ..Script::default() }
}

fn taken(r: Result<Proposed, EngineError>) -> Proposed {
    r.unwrap_or_else(|e| panic!("the set was not taken: {e}"))
}

fn rejected(r: Result<Proposed, EngineError>) -> String {
    match r {
        Err(EngineError::Rejected(why)) => why,
        other => panic!("expected a rejection, got {other:?}"),
    }
}

// spec: EXT-273, EXT-274
#[test]
fn ext_273_a_done_build_gives_the_checked_set_and_the_helper_got_the_folders_and_the_request() {
    let (_dir, job, base) = rig("templates-run-done", 600);
    let files = good_files();
    let (launcher, seen) = fake(Script { progress: true, ..answering(done_value(summary_of(&files)), good_files()) });
    let heard = std::sync::Mutex::new(Vec::new());
    let proposed = taken(build(launcher, job, &Cancel::default(), &|p| heard.lock().unwrap().push(p.key.clone())));
    assert_eq!(proposed.summary, summary_of(&files));
    assert_eq!(heard.lock().unwrap().as_slice(), ["testengine/latex-templates"]);
    assert_eq!(std::fs::read(proposed.dir().join("tex/uni.cls")).unwrap(), b"\\ProvidesClass{uni}");
    assert_eq!(proposed.dir(), base.join("out").join("set"));
    // what the helper was asked
    let asked = seen.templates.lock().unwrap().clone().expect("templates/build came");
    assert_eq!((asked.in_dir.as_str(), asked.out_dir.as_str()), (base.join("in").to_str().unwrap(), base.join("out").to_str().unwrap()));
    assert_eq!(asked.scratch_dir, base.join("scratch").to_string_lossy());
    assert_eq!((asked.entry.as_deref(), asked.single_root, asked.wall_seconds, asked.imported_at.as_str()), (Some("uni-test"), true, 600, "2026-12-13"));
    assert_eq!(asked.recipe, Some(recipe("uni-test")), "the helper has no catalogue: the recipe of the entry is in the request");
    assert!(asked.known.is_empty());
    assert_eq!(asked.input, TemplateInput::Archive { file: "archive".into() });
    assert_eq!(seen.input.lock().unwrap().as_slice(), ["archive"]);
    assert!(base.exists(), "the proposed set is in the run folder until it is placed");
    drop(proposed);
    assert!(!base.exists(), "the folders of the run go with the proposed set");
}

// spec: EXT-273
#[test]
fn ext_273_a_set_that_is_no_entry_carries_the_recipes_it_may_be_recognised_as() {
    let (_dir, mut job, _base) = rig("templates-run-known", 600);
    let tuda = TemplateRecipe { signature: Some("tudapub.cls".into()), ..recipe("tuda") };
    job.run.recipe = None;
    job.run.known = vec![tuda.clone()];
    let files = good_files();
    let (launcher, seen) = fake(answering(done_value(summary_of(&files)), good_files()));
    taken(build(launcher, job, &Cancel::default(), &no_progress));
    let asked = seen.templates.lock().unwrap().clone().expect("templates/build came");
    assert_eq!((asked.entry, asked.recipe, asked.known), (None, None, vec![tuda]));
}

// spec: EXT-273
#[test]
fn ext_273_a_build_that_says_the_archive_is_broken_is_told_from_a_failed_one() {
    let (_dir, job, base) = rig("templates-run-broken", 600);
    let (launcher, _) = fake(answering(serde_json::to_value(TemplatesResult::broken("the zip file is damaged")).unwrap(), vec![]));
    match build(launcher, job, &Cancel::default(), &no_progress) {
        Err(EngineError::BrokenArchive(why)) => assert!(why.contains("the zip file is damaged"), "{why}"),
        other => panic!("{other:?}"),
    }
    assert!(!base.exists(), "the folders of the run are gone");
}

// spec: EXT-273
#[test]
fn ext_273_a_failed_cancelled_or_limited_build_gives_no_set_and_the_folders_are_gone() {
    let failed = serde_json::to_value(TemplatesResult::failed("no class or package files see [[Private]] file:///etc/passwd\nmore")).unwrap();
    let (_dir, job, base) = rig("templates-run-failed", 600);
    let (launcher, _) = fake(answering(failed, vec![]));
    match build(launcher, job, &Cancel::default(), &no_progress) {
        Err(EngineError::Failed { message, diagnostics, log }) => {
            assert!(message.contains("no class or package files") && message.contains("\\[[Private]]") && !message.contains("file:/") && !message.contains('\n'), "{message}");
            assert_eq!((diagnostics.len(), log), (1, None));
        }
        other => panic!("{other:?}"),
    }
    assert!(!base.exists());
    for (outcome, want) in [(EngineOutcome::Cancelled, "cancelled"), (EngineOutcome::Limit, "limit")] {
        let (_dir, job, base) = rig("templates-run-ended", 600);
        let (launcher, _) = fake(answering(serde_json::to_value(TemplatesResult::ended(outcome, "stopped at the time limit")).unwrap(), vec![]));
        match (build(launcher, job, &Cancel::default(), &no_progress), want) {
            (Err(EngineError::Cancelled), "cancelled") => {}
            (Err(EngineError::Limit(why)), "limit") => assert!(why.contains("time limit"), "{why}"),
            (other, _) => panic!("{other:?}"),
        }
        assert!(!base.exists());
    }
}

// spec: EXT-273, EXT-274
#[test]
fn ext_274_an_answer_that_is_not_a_result_or_proposes_a_set_that_fails_the_check_is_rejected() {
    // not a result at all, a field that is not listed, a done build with no set
    for (tag, value) in [("not-a-result", json!({"outcome": 5})), ("extra-field", json!({"outcome": "done", "files": []})), ("done-without-set", json!({"outcome": "done"}))] {
        let (_dir, job, base) = rig(&format!("templates-run-bad-{tag}"), 600);
        let (launcher, _) = fake(answering(value, vec![]));
        assert!(rejected(build(launcher, job, &Cancel::default(), &no_progress)).contains("not one"), "{tag}");
        assert!(!base.exists());
    }
    // a set that says it is done but has a file a set may not have
    let mut files = good_files();
    files.push(("tex/run.exe", b"MZ".to_vec()));
    let (_dir, job, base) = rig("templates-run-exe", 600);
    let (launcher, _) = fake(answering(done_value(summary_of(&files)), files));
    let why = rejected(build(launcher, job, &Cancel::default(), &no_progress));
    assert!(why.contains("was not taken") && why.contains("tex/run.exe"), "{why}");
    assert!(!base.exists(), "the folders of a rejected set are gone");
    // a set that says it is done and left nothing
    let (_dir, job, _) = rig("templates-run-empty", 600);
    let (launcher, _) = fake(answering(done_value(summary_of(&good_files())), vec![]));
    assert!(rejected(build(launcher, job, &Cancel::default(), &no_progress)).contains("left no set"));
}

// spec: EXT-225, EXT-273
#[test]
fn ext_225_cancel_stops_a_build_and_the_wall_limit_ends_the_helper() {
    let (_dir, mut job, base) = rig("templates-run-cancel", 600);
    let (launcher, seen) = fake(Script { act: Act::AnswerAfterCancel(json!({"outcome": "cancelled"})), progress: true, ..Script::default() });
    job.cancel_grace = Duration::from_secs(10);
    let cancel = Cancel::default();
    let result = build(launcher, job, &cancel, &|_| cancel.cancel());
    assert_eq!(result.unwrap_err(), EngineError::Cancelled);
    assert_eq!(seen.got_cancel.load(Ordering::SeqCst), 1);
    assert!(!base.exists());
    // a helper that never answers: the budget is counted, not timed
    let (_dir, mut job, base) = rig("templates-run-limit", 3);
    let (launcher, seen) = fake(Script::default());
    let ticks = Arc::new(Ticks::new(&seen));
    job.clock = Box::new(Arc::clone(&ticks));
    match build(launcher, job, &Cancel::default(), &no_progress) {
        Err(EngineError::Limit(why)) => assert!(why.contains("3 seconds") && why.contains("ended"), "{why}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(ticks.looks(), 4);
    crate::ui_test_support::poll_until("the helper has been ended", || seen.ended.load(Ordering::SeqCst));
    assert!(!base.exists());
}

// spec: EXT-273
#[test]
fn ext_273_a_ticket_that_is_not_a_latex_one_does_not_build_a_set() {
    let dir = TestDir::new("templates-ticket");
    let folder = InputFolder::create(&dir.join("data")).unwrap();
    let (launcher, seen) = fake(Script::default());
    let ticket = Ticket::new(latex_engine(60, 10, 1 << 20), folder, launcher);
    let cancel = Cancel::default();
    let r = ticket.build_templates(run(), super::call::Run { cancel: &cancel, progress: &no_progress, options: Default::default() });
    assert!(matches!(&r, Err(EngineError::Start(why)) if why.contains("latex_source")), "{r:?}");
    assert!(seen.templates.lock().unwrap().is_none(), "the helper was not asked");
}

// ---------------------------------------------------------------- the check of a proposed set on its own

/// A folder with `files`, and the summary that fits it.
fn proposed_dir(tag: &str, files: &[(&str, Vec<u8>)]) -> (TestDir, SetSummary) {
    let dir = TestDir::new(tag);
    put_all(&dir, files);
    (dir, summary_of(files))
}

fn check(tag: &str, mutate: impl Fn(&mut Vec<(&'static str, Vec<u8>)>)) -> Result<(), String> {
    let mut files = good_files();
    mutate(&mut files);
    let (dir, summary) = proposed_dir(tag, &files);
    check_set(&dir, &summary)
}

// spec: EXT-274
#[test]
fn ext_274_a_good_set_passes_and_each_refusal_names_what_is_wrong() {
    assert_eq!(check("check-good", |_| {}), Ok(()));
    // a place or a kind of file a set may not have
    let mut names = vec![("top", "extra.txt"), ("logo", "logo/me.pdf"), ("escape", "tex/../x.sty"), ("exe", "tex/tool.EXE"), ("script", "starters/run.sh")];
    // (names Windows cannot hold, or holds as another name)
    if cfg!(unix) {
        names.extend([("colon", "tex/a:b.sty"), ("backslash", "tex/a\\b.sty"), ("space", "tex/b.cls ")]);
    }
    for (tag, name) in names {
        let e = check(&format!("check-bad-{tag}"), |f| f.push((&*Box::leak(name.to_string().into_boxed_str()), b"x".to_vec()))).unwrap_err();
        assert!(e.contains("not a file a template set may have"), "{name}: {e}");
    }
    // what a set must have
    for (tag, missing) in [("set", "set.toml"), ("readme", "README.md")] {
        let e = check(&format!("check-missing-{tag}"), |f| f.retain(|(n, _)| *n != missing)).unwrap_err();
        assert!(e.contains("lacks set.toml, README.md or the folder tex"), "{missing}: {e}");
    }
    assert!(check("check-no-tex", |f| f.retain(|(n, _)| !n.starts_with("tex/"))).unwrap_err().contains("lacks"));
    // manifests that do not parse as the host reads them
    assert!(check("check-set-toml", |f| f[0].1 = b"name = 5".to_vec()).unwrap_err().contains("set.toml is not a set's manifest"));
    assert!(check("check-settings", |f| f[2].1 = b"accent = [1]\n".to_vec()).unwrap_err().contains("settings.toml"));
    assert!(check("check-settings-check", |f| f[2].1 = b"logo = \"../x.pdf\"\n".to_vec()).unwrap_err().contains("settings.toml"));
    assert!(check("check-kind", |f| f[5].1 = b"name = \"T\"\nmapping = \"article\"\nclass = \"x y\"\n".to_vec()).unwrap_err().contains("kinds/thesis.toml"));
    assert!(check("check-kind-text", |f| f[5].1 = b"not toml at all [[".to_vec()).unwrap_err().contains("kinds/thesis.toml"));
    // a file of kinds/ that is no kind
    assert!(check("check-kind-name", |f| f.push(("kinds/readme.md", b"x".to_vec()))).unwrap_err().contains("not a document kind"));
    let deep = check("check-kind-deep", |f| f.push(("kinds/sub/a.toml", KIND.as_bytes().to_vec()))).unwrap_err();
    // (the summary that names "sub/a" as a kind is already refused by its own check)
    assert!(deep.contains("sub/a"), "{deep}");
}

// spec: EXT-274
#[test]
fn ext_274_the_summary_must_say_what_the_folder_holds() {
    let files = good_files();
    let (dir, summary) = proposed_dir("check-summary", &files);
    for (what, changed) in [
        ("files", SetSummary { files: summary.files + 1, ..summary.clone() }),
        ("bytes", SetSummary { bytes: summary.bytes + 1, ..summary.clone() }),
        ("kinds", SetSummary { kinds: vec!["other".into()], ..summary.clone() }),
        ("no kinds", SetSummary { kinds: vec![], ..summary.clone() }),
        ("id", SetSummary { id: "../up".into(), ..summary.clone() }),
    ] {
        assert!(check_set(&dir, &changed).is_err(), "{what} was accepted");
    }
    assert_eq!(check_set(&dir, &summary), Ok(()));
    // too many bytes in a file or in all, too many files: refused before any of them is read
    assert!(check_set(&dir.join("not-there"), &summary).unwrap_err().contains("left no set"));
}

// spec: EXT-274
#[test]
fn ext_274_the_name_and_version_of_set_toml_are_the_ones_the_host_filtered() {
    let files = good_files();
    let (dir, mut summary) = proposed_dir("check-rename", &files);
    summary.name = "Uni \\[[Test]]".into();
    summary.version = Some("2".into());
    assert_eq!(check_set(&dir, &summary), Ok(()));
    let text = std::fs::read_to_string(dir.join("set.toml")).unwrap();
    let meta: crate::pdf::tex::sets::SetMeta = toml::from_str(&text).unwrap();
    assert_eq!((meta.name.as_str(), meta.version.as_deref()), ("Uni \\[[Test]]", Some("2")), "{text}");
    assert_eq!(meta.imported_at, "2026-12-13", "the rest of the file is as the helper wrote it");
}

// spec: EXT-274
#[cfg(unix)]
#[test]
fn ext_274_a_link_or_a_special_file_in_the_proposed_set_is_refused() {
    let files = good_files();
    let (dir, summary) = proposed_dir("check-link", &files);
    std::os::unix::fs::symlink("/etc/passwd", dir.join("tex/evil.sty")).unwrap();
    assert!(check_set(&dir, &summary).unwrap_err().contains("is a link"));
    std::fs::remove_file(dir.join("tex/evil.sty")).unwrap();
    // a link as a folder of the set
    std::os::unix::fs::symlink("/etc", dir.join("tex/etc")).unwrap();
    assert!(check_set(&dir, &summary).unwrap_err().contains("is a link"));
    std::fs::remove_file(dir.join("tex/etc")).unwrap();
    assert_eq!(check_set(&dir, &summary), Ok(()));
    // the folder of the set itself a link
    let other = TestDir::new("check-link-root");
    let behind = other.join("behind");
    std::fs::create_dir_all(&behind).unwrap();
    put_all(&behind, &files);
    std::os::unix::fs::symlink(&behind, other.join("set")).unwrap();
    assert!(check_set(&other.join("set"), &summary).unwrap_err().contains("link or not a folder"));
}
