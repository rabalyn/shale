//! EXT-133: `shale push <add-on>/<sink>` runs the same push as the button, and ends with the exit codes of the sink point.

use super::{push_with, split_key};
use crate::actions::test_support::env;
use crate::actions::{Ctx, Failure};
use crate::busy::Cancel;
use crate::cli::exit::Exit;
use crate::cli::parse::{parse, Parsed};
use crate::extension::app::testkit::{folders_of, linux, quick, VERSION};
use crate::extension::app::{AddonsApp, Env, Launchers};
use crate::extension::launch::Launcher;
use crate::extension::package::installer::{installer, Kind};
use crate::extension::package::store::Store;
use crate::extension::sink::testkit::{launcher, Script, Seen, ADDON};
use shale_source_protocol::{Capabilities, SinkOutcome};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use test_dir::TestDir;

/// The manifest of the test add-on, with one sink whose id is `ID`.
const SINK_TOML: &str = "
[[sinks]]
id = \"ID\"
name = \"Test sink\"
push_label = \"Push to the test sink\"
reads = [\"notes\", \"files\"]
credentials = [\"basic\", \"cookie\"]
writes_back = [\"state\", \"status\"]
[sinks.settings_schema]
type = \"object\"
[sinks.settings_schema.properties.url]
type = \"string\"
net_origin = true
[sinks.settings_schema.properties.user]
type = \"string\"
[sinks.settings_schema.properties.login]
type = \"string\"
[sinks.settings_schema.properties.password]
type = \"string\"
secret = true
[sinks.settings_schema.properties.cookie]
type = \"string\"
secret = true
";

/// Launchers whose sink helper is the test sink, and a note of how many were made and what the last saw.
struct SinkLaunchers {
    script: Script,
    made: Arc<Mutex<Vec<Arc<Seen>>>>,
}

impl Launchers for SinkLaunchers {
    fn launcher(&self, _: &str, _: PathBuf, _: Capabilities) -> io::Result<Box<dyn Launcher>> {
        Err(io::Error::other("not a source"))
    }

    fn sink_launcher(&self, _: &str, _: PathBuf, _: Capabilities, _: Vec<PathBuf>, _: Vec<PathBuf>) -> io::Result<Box<dyn Launcher>> {
        let (l, seen) = launcher(self.script.clone());
        self.made.lock().unwrap().push(seen);
        Ok(l)
    }
}

struct World {
    sink: String,
    dir: TestDir,
    vault: PathBuf,
    data: PathBuf,
    addons: AddonsApp,
    made: Arc<Mutex<Vec<Arc<Seen>>>>,
}

fn world(sink: &str, script: Script, settings_block: &str) -> World {
    let tag = format!("cli-push-{sink}");
    let dir = TestDir::new(&tag);
    let (data, shipped) = folders_of(&dir, ADDON);
    let manifest = data.join("shale").join("addon-programs").join(ADDON).join("1.2.0").join("manifest.toml");
    let text = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(&manifest, format!("{text}{}", SINK_TOML.replace("ID", sink))).unwrap();
    let made = Arc::new(Mutex::new(Vec::new()));
    let launchers = SinkLaunchers { script, made: Arc::clone(&made) };
    let installer = installer(Kind::InApp, Store::new(data.clone()), linux(), VERSION, shipped);
    let addons = AddonsApp::new(Env { installer, launchers: Box::new(launchers), allow_experimental: true, timing: quick(), data_root: data.clone(), index_save_every: Duration::ZERO });
    let vault = dir.join("v");
    std::fs::create_dir_all(vault.join(".shale")).unwrap();
    std::fs::write(vault.join(".shale/settings.json"), format!("{{\"version\": 1, \"sinks\": {{\"{ADDON}\": {{\"{sink}\": {settings_block}}}}}}}")).unwrap();
    std::fs::write(vault.join("Guide.md"), "# The guide\n\nSome text.\n").unwrap();
    std::fs::write(vault.join("Other.md"), "Another note.\n").unwrap();
    World { sink: sink.to_string(), dir, vault, data, addons, made }
}

const ENABLED: &str = r#"{"enabled": true, "rules": {"all_notes": true}, "url": "http://127.0.0.1:1", "user": "shale", "login": "basic"}"#;

fn store_password(w: &World, pw: &str) {
    let (decl, _, _) = w.addons.sink_target(ADDON, &w.sink).unwrap();
    crate::extension::sink::net::store_secret(ADDON, &decl, "password", pw).unwrap();
}

fn run(w: &World, extra: &[&str], enabled_addons: &[&str]) -> Result<super::Outcome, Failure> {
    let mut args: Vec<String> = vec!["push".into(), format!("{ADDON}/{}", w.sink), "--vault".into(), w.vault.to_str().unwrap().into()];
    args.extend(extra.iter().map(|s| s.to_string()));
    let Parsed::Command(inv) = parse(&args) else { panic!("not a command") };
    let mut world = env(&w.dir);
    world.config.enabled_addons = enabled_addons.iter().map(|s| s.to_string()).collect();
    let ctx = Ctx { env: &world, global: &inv.global, say: &|_| {}, cancel: Cancel::default(), window: None };
    push_with(&w.addons, Path::new(&w.data), &inv, &ctx)
}

// spec: EXT-133
#[test]
fn ext_133_push_ends_with_the_exit_codes_0_3_1_4() {
    // done: exit 0, the counts of the helper in the text, the helper was handed the two notes
    let w = world("done", Script::default(), ENABLED);
    store_password(&w, "pw-cli-done");
    let o = run(&w, &[], &[ADDON]).unwrap();
    assert_eq!(o.exit(), Exit::Done);
    assert!(o.text.contains("Sent 2 note(s)") && o.text.contains("sent: 2"), "{}", o.text);
    let seen = w.made.lock().unwrap()[0].clone();
    assert_eq!(seen.contents.lock().unwrap().len(), 2);
    assert_eq!(o.data["outcome"], "done");
    // partly done: exit 3
    let w = world("partly", Script { outcome: SinkOutcome::Partly, ..Script::default() }, ENABLED);
    store_password(&w, "pw-cli-partly");
    assert_eq!(run(&w, &[], &[ADDON]).unwrap().exit(), Exit::Partly);
    // failed: exit 1 with the helper's words
    let w = world("failed", Script { outcome: SinkOutcome::Failed, ..Script::default() }, ENABLED);
    store_password(&w, "pw-cli-failed");
    let f = run(&w, &[], &[ADDON]).unwrap_err();
    assert_eq!(f.exit, Exit::Failed);
    assert!(f.message.contains("Sent 2 note"), "{}", f.message);
    // a refused login: exit 4
    let w = world("auth", Script { outcome: SinkOutcome::Auth, ..Script::default() }, ENABLED);
    store_password(&w, "pw-cli-auth");
    assert_eq!(run(&w, &[], &[ADDON]).unwrap_err().exit, Exit::SignIn);
    assert_eq!([Exit::Done, Exit::Partly, Exit::Failed, Exit::SignIn].map(Exit::code), [0, 3, 1, 4]);
}

// spec: EXT-133
#[test]
fn ext_133_a_disabled_sink_or_a_second_start_says_why_and_starts_nothing() {
    let w = world("off", Script::default(), r#"{"enabled": false, "url": "http://127.0.0.1:1", "user": "shale"}"#);
    store_password(&w, "pw-cli-off");
    let f = run(&w, &[], &[ADDON]).unwrap_err();
    assert!(f.message.contains("off for this vault"), "{}", f.message);
    // the add-on switched off in Settings → Add-ons
    let w2 = world("addon-off", Script::default(), ENABLED);
    let f = run(&w2, &[], &[]).unwrap_err();
    assert!(f.message.contains("switched off"), "{}", f.message);
    // no helper was started for either
    assert!(w.made.lock().unwrap().is_empty() && w2.made.lock().unwrap().is_empty());
    // a sink that is not there, and a key that is no key
    let w3 = world("nokey", Script::default(), ENABLED);
    assert_eq!(split_key("nonsense").unwrap_err().exit, Exit::Usage);
    assert_eq!(split_key("a/b/c").unwrap_err().exit, Exit::Usage);
    assert_eq!(split_key("xwiki/push").unwrap(), ("xwiki", "push"));
    assert!(w3.made.lock().unwrap().is_empty());
}

// spec: EXT-133
#[test]
fn ext_133_no_stored_login_is_exit_4_before_anything_is_started_and_a_dry_run_is_passed_on() {
    let w = world("nologin", Script::default(), ENABLED);
    let f = run(&w, &[], &[ADDON]).unwrap_err();
    assert_eq!(f.exit, Exit::SignIn, "{}", f.message);
    assert!(f.message.contains("no login is stored"), "{}", f.message);
    assert!(w.made.lock().unwrap().is_empty(), "nothing was started");
    let w = world("dry", Script::default(), ENABLED);
    store_password(&w, "pw-cli-dry");
    let o = run(&w, &["--dry-run"], &[ADDON]).unwrap();
    assert_eq!(o.data["dryRun"], true);
    assert!(w.made.lock().unwrap()[0].params.lock().unwrap().as_ref().unwrap().dry_run);
}

// spec: EXT-151
#[test]
fn ext_151_only_passes_the_keys_to_the_helper_and_a_bad_key_is_exit_1_with_a_message() {
    let w = world("only", Script::default(), ENABLED);
    store_password(&w, "pw-cli-only");
    // `--only` is repeatable: the helper is told both keys and is handed the whole plan; it is not asked for the others
    let o = run(&w, &["--only", "Guide.md", "--only", "Other.md"], &[ADDON]).unwrap();
    assert_eq!(o.exit(), Exit::Done);
    let seen = w.made.lock().unwrap()[0].clone();
    let p = seen.params.lock().unwrap().clone().unwrap();
    assert_eq!(p.only.as_deref(), Some(&["Guide.md".to_string(), "Other.md".to_string()][..]));
    assert_eq!(p.total, 2);
    // without it the push is the full one and says nothing of `only`
    let w = world("only-none", Script::default(), ENABLED);
    store_password(&w, "pw-cli-only-none");
    run(&w, &[], &[ADDON]).unwrap();
    assert!(w.made.lock().unwrap()[0].params.lock().unwrap().as_ref().unwrap().only.is_none());
    // a key that is no note of the plan, and a key given twice: exit 1 and the helper is never asked
    for (tag, extra) in [("only-bad", vec!["--only", "Nowhere.md"]), ("only-twice", vec!["--only", "Guide.md", "--only", "Guide.md"])] {
        let w = world(tag, Script::default(), ENABLED);
        store_password(&w, "pw-cli-only-bad");
        let f = run(&w, &extra, &[ADDON]).unwrap_err();
        assert_eq!(f.exit, Exit::Failed);
        assert!(f.message.starts_with("only: "), "{}", f.message);
        assert!(w.made.lock().unwrap().iter().all(|s| s.params.lock().unwrap().is_none()), "no push was asked of the helper");
    }
}

// spec: EXT-159
#[test]
fn ext_159_the_command_line_says_a_note_with_an_unclosed_comment_is_not_sent_once_also_for_a_push_of_only_that_note() {
    let w = world("warn-once", Script::default(), ENABLED);
    std::fs::write(w.vault.join("Open.md"), "# Open\n\nsee %% SECRET never closed\n").unwrap();
    store_password(&w, "pw-cli-warn-once");
    let o = run(&w, &[], &[ADDON]).unwrap();
    let said = |t: &str| t.matches("Open.md is not sent").count();
    assert_eq!(said(&o.text), 1, "once, from the lines of the result: {}", o.text);
    assert_eq!(said(&o.warnings.join("\n")), 0, "{:?}", o.warnings);
    assert!(o.text.contains("line 3") && !o.text.contains("SECRET"), "{}", o.text);
    // the helper was handed the two notes that are fine, not this one
    let seen = w.made.lock().unwrap()[0].clone();
    assert_eq!(seen.contents.lock().unwrap().len(), 2);
    // a push of only this note: the reason is the answer, with the line
    let w = world("warn-only", Script::default(), ENABLED);
    std::fs::write(w.vault.join("Open.md"), "# Open\n\nsee %% SECRET never closed\n").unwrap();
    store_password(&w, "pw-cli-warn-only");
    let f = run(&w, &["--only", "Open.md"], &[ADDON]).unwrap_err();
    assert!(f.message.starts_with("only: Open.md is not sent: ") && f.message.contains("line 3") && !f.message.contains("SECRET"), "{}", f.message);
    assert!(w.made.lock().unwrap().iter().all(|s| s.params.lock().unwrap().is_none()), "the helper was never asked");
}

// spec: DATA-040, EXT-133
#[test]
fn data_040_a_push_of_the_command_line_and_of_the_window_reads_again_after_a_holder_and_sends_every_note() {
    let w = world("onestate", Script::default(), ENABLED);
    store_password(&w, "pw-one-state");
    let reads = crate::one_state::holder_in_the_middle(&w.vault, "Other.md");
    assert!(run(&w, &[], &[ADDON]).unwrap().text.contains("Sent 2 note(s)"));
    assert_eq!(reads.load(std::sync::atomic::Ordering::SeqCst), 2);

    let w = world("onestatewin", Script::default(), ENABLED);
    store_password(&w, "pw-one-state-window");
    let mut app = crate::app::ShaleApp::build(crate::app::Options { screenshot: None, vault: Some(w.vault.clone()), view: None, keys: None }, false);
    let made = w.made.clone();
    app.addons_app = w.addons;
    app.cfg.enabled_addons = vec![ADDON.to_string()];
    let reads = crate::one_state::holder_in_the_middle(&w.vault, "Other.md");
    app.start_sink_push(ADDON, "onestatewin", false, None, None);
    crate::ui_test_support::poll_until("the push of the window", || made.lock().unwrap().first().is_some_and(|seen| seen.contents.lock().unwrap().len() == 2));
    assert_eq!(reads.load(std::sync::atomic::Ordering::SeqCst), 2);
}

// spec: DATA-040, SYNC-200
#[test]
fn data_040_a_push_is_refused_while_a_pull_is_not_finished_and_sends_nothing() {
    let w = world("pendingpull", Script::default(), ENABLED);
    store_password(&w, "pw-pending-pull");
    std::fs::create_dir_all(w.vault.join(".git")).unwrap();
    let note = w.vault.join(".git").join(crate::git::REBASE_NOTE);
    std::fs::write(&note, "{}").unwrap();
    let Err(Failure { message: refused, .. }) = run(&w, &[], &[ADDON]) else { panic!("the push is refused") };
    assert!(refused.contains(&crate::i18n::tr("pull-pending")), "{refused}");
    assert!(w.made.lock().unwrap().iter().all(|seen| seen.contents.lock().unwrap().is_empty()), "nothing was sent");
    std::fs::remove_file(note).unwrap();
    assert!(run(&w, &[], &[ADDON]).unwrap().text.contains("Sent 2 note(s)"));
}
