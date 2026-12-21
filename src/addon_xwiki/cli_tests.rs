//! `publish xwiki [--dry-run]` and `export xwiki <out> [--dry-run]` through the add-on (EXT-133, EXT-141, CLI-040, CLI-041): the aliases of the sink's manifest, the
//! host's real push pipeline (the plan, the copies, the connection service, the write-back) and the real helper in process against a pretend XWiki behind a local
//! HTTP server. These are the tests of the commands of the built-in export that lived in `src/actions/xwiki.rs`.

use super::kit::{serve, Kit, ADDON, SINK};
use crate::actions::sink::{export_with, publish_with};
use crate::actions::test_support::env;
use crate::actions::{Ctx, Failure, Outcome};
use crate::busy::Cancel;
use crate::cli::exit::Exit;
use crate::cli::parse::{parse, Parsed};
use crate::sinks::writeback;
use shale_addon_xwiki::fake_host::FakeXwiki;
use std::path::Path;

fn run(kit: &Kit, args: &[&str]) -> Result<Outcome, Failure> {
    let mut all: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    all.extend(["--vault".to_string(), kit.vault.to_string_lossy().into_owned()]);
    let Parsed::Command(inv) = parse(&all) else { panic!("not a command: {args:?}") };
    let mut world = env(&kit.dir);
    world.config.enabled_addons = vec![ADDON.to_string()];
    let ctx = Ctx { env: &world, global: &inv.global, say: &|_| {}, cancel: Cancel::default(), window: None };
    match inv.command.id {
        "publish.addon" => publish_with(&kit.addons, Path::new(&kit.data), &inv, &ctx),
        "export.addon" => export_with(&kit.addons, Path::new(&kit.data), &inv, &ctx),
        other => panic!("{other} is no command of the sink"),
    }
}

// spec: EXT-133, EXT-141, CLI-041
#[test]
fn ext_133_publish_xwiki_pushes_the_chosen_notes_through_the_add_on_and_the_state_and_the_status_are_kept_in_the_vault() {
    if !crate::http_curl::tests::has_curl() {
        return;
    }
    // GET /rest/ and /rest/wikis, then for each of the two notes a GET and a PUT of its page
    let (base, xwiki, server) = serve(6, FakeXwiki::default());
    let kit = Kit::new("cli-publish", &base, true);
    kit.store_password();
    let o = run(&kit, &["publish", "xwiki"]).unwrap();
    assert_eq!(o.exit(), Exit::Done, "{}", o.text);
    assert!(o.text.contains("2 created") && o.text.contains("space Docs"), "{}", o.text);
    {
        let x = xwiki.lock().unwrap();
        let guide = &x.pages["Docs.Guide"];
        assert_eq!((guide.title.as_str(), guide.content.as_str()), ("The guide", "Some **text** and [[Other>>doc:Docs.Other.WebHome]]."));
        assert_eq!(x.pages["Docs.Other"].content, "Another note.");
    }
    let seen = server.join().unwrap();
    assert_eq!(seen.len(), 6);
    assert_eq!(seen[0], "GET /rest/");
    assert!(seen.iter().filter(|s| s.starts_with("PUT /rest/wikis/xwiki/spaces/Docs/spaces/")).count() == 2, "{seen:?}");
    // what the add-on left is the vault's: its state, per vault, and the status of the notes for the file list (EXT-138)
    let state: serde_json::Value = serde_json::from_slice(&std::fs::read(writeback::state_path(&kit.vault, ADDON, SINK)).unwrap()).unwrap();
    assert_eq!(state["pages"]["Docs.Guide.WebHome"]["version"], "1.1");
    let (status, _) = crate::push_status::model::read(&writeback::status_path(&kit.vault, ADDON, SINK)).unwrap().unwrap();
    assert!(status.at > 0 && status.entries.len() == 2 && status.entries.iter().all(|e| e.state == crate::push_status::model::State::InSync && e.sent.is_some()), "{status:?}");
}

// spec: EXT-133, EXT-141, XWIKI-041
#[test]
fn xwiki_041_a_dry_run_through_the_command_asks_the_server_and_changes_nothing_there_or_in_the_vault() {
    if !crate::http_curl::tests::has_curl() {
        return;
    }
    // GET /rest/ and /rest/wikis and a GET of each page
    let (base, xwiki, server) = serve(4, FakeXwiki::default());
    let kit = Kit::new("cli-dry", &base, true);
    kit.store_password();
    let o = run(&kit, &["publish", "xwiki", "--dry-run"]).unwrap();
    assert_eq!(o.exit(), Exit::Done, "{}", o.text);
    assert!(o.text.contains("2 would be created"), "{}", o.text);
    assert!(xwiki.lock().unwrap().pages.is_empty());
    assert_eq!(server.join().unwrap().len(), 4);
    assert!(!writeback::state_path(&kit.vault, ADDON, SINK).exists(), "a dry run keeps no state");
    assert_eq!(o.data["dryRun"], true);
}

// spec: EXT-133, EXT-141, XWIKI-041, CLI-040
#[test]
fn xwiki_041_export_xwiki_writes_the_pages_as_files_reads_no_network_and_never_over_a_file_that_is_there() {
    // no server: the mode `files` has no network, so a request would fail
    let kit = Kit::new("cli-export", "http://127.0.0.1:1", true);
    let out = kit.dir.join("out");
    let o = run(&kit, &["export", "xwiki", &out.to_string_lossy()]).unwrap();
    assert_eq!(o.exit(), Exit::Done, "{}", o.text);
    assert!(o.text.contains("2 page(s), 0 attachment(s) written."), "{}", o.text);
    let page = |name: &str| std::fs::read_to_string(out.join("Docs").join(name).join("WebHome.xwiki")).unwrap();
    assert_eq!(page("Guide"), "The guide\n\nSome **text** and [[Other>>doc:Docs.Other.WebHome]].\n");
    assert_eq!(page("Other"), "Other\n\nAnother note.\n");
    assert!(!writeback::state_path(&kit.vault, ADDON, SINK).exists(), "an export keeps no state");
    // never into a file that is there
    let again = run(&kit, &["export", "xwiki", &out.to_string_lossy()]).unwrap_err();
    assert_eq!(again.exit, Exit::Failed, "{}", again.message);
    // a dry run lists and writes nothing
    let fresh = kit.dir.join("fresh");
    let dry = run(&kit, &["export", "xwiki", &fresh.to_string_lossy(), "--dry-run"]).unwrap();
    assert!(dry.text.contains("would write Docs.Guide.WebHome") && dry.text.contains("would be written"), "{}", dry.text);
    assert!(!fresh.exists());
}

// spec: EXT-133, EXT-141, CLI-040
#[test]
fn ext_133_the_alias_is_the_manifests_and_a_word_that_is_no_alias_or_a_sink_that_is_off_says_so() {
    let kit = Kit::new("cli-alias", "http://127.0.0.1:1", true);
    let f = run(&kit, &["publish", "nothing-here"]).unwrap_err();
    assert_eq!(f.exit, Exit::Usage, "{}", f.message);
    assert!(f.message.contains("neither a command nor the alias of a sink"), "{}", f.message);
    // the same words parse to the generic commands, and the old fixed ones are still the commands they were
    for (args, id, positional) in [(vec!["publish", "xwiki"], "publish.addon", vec!["xwiki"]), (vec!["export", "xwiki", "o"], "export.addon", vec!["xwiki", "o"]), (vec!["publish", "site"], "publish.site", vec![])] {
        let all: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        let Parsed::Command(inv) = parse(&all) else { panic!("{args:?}") };
        assert_eq!((inv.command.id, inv.args.clone()), (id, positional.iter().map(|s| s.to_string()).collect::<Vec<_>>()));
    }
    // a sink that is off for the vault: the reason says where to turn it on, and no helper was started
    let off = Kit::new("cli-alias-off", "http://127.0.0.1:1", false);
    let f = run(&off, &["publish", "xwiki"]).unwrap_err();
    assert!(f.message.contains("off for this vault"), "{}", f.message);
}

// spec: XWIKI-183, XWIKI-185
#[test]
fn xwiki_185_the_command_line_has_no_option_that_overwrites_forces_or_marks() {
    for flag in ["--overwrite", "--force", "--mark", "--yes", "--confirm"] {
        for command in [&["publish", "xwiki"][..], &["push", "xwiki/push"][..]] {
            let mut args: Vec<String> = command.iter().map(|s| s.to_string()).collect();
            args.push(flag.to_string());
            let Parsed::Usage(u) = parse(&args) else { panic!("{args:?} is no usage error") };
            assert_eq!(u.message, format!("unknown option {flag}"), "{args:?}");
        }
    }
}
