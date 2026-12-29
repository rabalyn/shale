//! Tests of the app's add-on state, the model of Settings → Add-ons and the vault's `requires` list (EXT-086 to EXT-088, EXT-001,
//! EXT-002, EXT-039). A helper is stood in for by an in-process source over the same protocol; the installer is the real one
//! over a folder of shipped helpers and a data folder with a downloaded add-on.

#![cfg(test)]

use super::grant::{revoke, GrantView, WriteGrant};
use super::page::{capability_words, name_of, permission_words, Page, Source, State, CAPABILITIES_UNKNOWN};
use super::requires::{needs, notice, record, Fix};
use super::testkit::{fixture, linux, plain, quick, strings, wait_for, waker, with_manifest, VERSION};
use super::{shipped_dir, Check};
use crate::extension::host::Status;
use crate::extension::package::installer::Kind;
use crate::extension::supervise::Timing;
use crate::vault_state::{VaultData, VaultSettings};
use shale_source_protocol::Capabilities;
use shale_source_protocol::Manifest;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::SeqCst;
use std::time::Duration;
use test_dir::TestDir;

// ---------------------------------------------------------------- EXT-086: the state

// spec: EXT-086, EXT-083, FORGE-038
#[test]
fn ext_086_the_list_has_the_shipped_and_the_downloaded_add_ons_at_their_versions() {
    let f = plain("list");
    let listed: Vec<(String, String)> = f.app.installed().into_iter().map(|s| (s.id, s.version)).collect();
    assert_eq!(listed, vec![("paper".to_string(), "1.2.0".to_string()), ("zammad".to_string(), VERSION.to_string())]);
    assert!(f.app.ships("zammad") && !f.app.ships("paper"));
    assert!(f.app.is_installed("paper") && f.app.is_installed("zammad") && !f.app.is_installed("ghost"));
    assert!(!f.app.is_installed("../zammad"), "an id is a plain name");
    assert!(f.app.capabilities("paper").unwrap().network, "the manifest of a downloaded add-on");
    assert_eq!(f.app.capabilities("zammad"), None, "a shipped helper whose manifest file is not beside it has none (EXT-106)");
    assert_eq!(f.app.kind(), Kind::InApp);
}

// spec: EXT-086, EXT-083, EXT-106
#[test]
fn ext_086_the_helpers_ship_in_the_folder_of_the_executable_and_in_development_above_deps() {
    let exe = Path::new("bundle").join("Contents").join("MacOS").join("shale");
    assert_eq!(shipped_dir(&exe, false), Path::new("bundle").join("Contents").join("MacOS"));
    assert_eq!(shipped_dir(&exe, true), Path::new("bundle").join("Contents").join("MacOS"), "development changes nothing for an executable that is not in deps");
    let test_binary = Path::new("target").join("debug").join("deps").join("shale-abc123");
    assert_eq!(shipped_dir(&test_binary, true), Path::new("target").join("debug"), "a test binary: the helpers are in target/<profile>");
    assert_eq!(shipped_dir(&test_binary, false), Path::new("target").join("debug").join("deps"), "an installed build never looks above its folder");
    let new_layout = Path::new("target").join("debug").join("build").join("shale").join("abc123").join("out").join("shale-abc123");
    assert_eq!(shipped_dir(&new_layout, true), Path::new("target").join("debug"), "the new layout of cargo's build folder");
    assert_eq!(shipped_dir(&new_layout, false), new_layout.parent().unwrap(), "an installed build never looks above its folder");
    let other_out = Path::new("somewhere").join("out").join("shale");
    assert_eq!(shipped_dir(&other_out, true), Path::new("somewhere").join("out"), "an `out` folder that is not in a build folder");
    assert_eq!(shipped_dir(Path::new("shale"), true), PathBuf::new());
}

// spec: EXT-086
#[test]
fn ext_086_the_enabled_list_is_a_setting_that_is_left_out_while_empty_and_round_trips() {
    use crate::config::{text, Config};
    assert!(Config::default().enabled_addons.is_empty(), "an add-on is off until the person turns it on");
    assert!(!text::to_toml(&Config::default()).contains("enabled_addons ="), "nothing written for the default");
    let c = Config { enabled_addons: strings(&["zammad", "gone"]), ..Config::default() };
    let written = text::to_toml(&c);
    assert!(written.contains("enabled_addons = [\"zammad\", \"gone\"]"), "{written}");
    assert!(written.contains("# The add-ons that are switched on"), "described: {written}");
    let (back, _) = Config::parse_text(&written).unwrap();
    assert_eq!(back.enabled_addons, strings(&["zammad", "gone"]), "the id of an add-on that is not installed is kept");
}

// ---------------------------------------------------------------- EXT-001 and EXT-002: running them

// spec: EXT-002
#[test]
fn ext_002_nothing_starts_until_something_asks() {
    let mut f = plain("lazy");
    let enabled = strings(&["zammad", "paper"]);
    assert!(f.app.tick(&enabled).is_empty());
    assert_eq!(f.app.status("zammad"), None);
    let page = Page::build(&f.app, &enabled, None);
    assert!(page.rows.iter().all(|r| r.state == State::Ready && r.can_start && !r.can_stop), "{page:?}");
    assert!(f.made.lock().unwrap().is_empty(), "no launcher was made: nothing was asked");
}

// spec: EXT-001, EXT-002
#[test]
fn ext_001_the_app_starts_the_helper_of_the_installer_through_its_launcher_and_the_host_runs_it() {
    let mut f = plain("start");
    let enabled = strings(&["zammad", "paper"]);
    f.app.start("paper", &enabled, &waker()).unwrap();
    wait_for("paper to run", || f.app.status("paper") == Some(Status::Running));
    let made = f.made.lock().unwrap().clone();
    assert_eq!(made.len(), 1, "only the add-on that was asked for");
    assert_eq!(made[0].0, "paper");
    assert_eq!(made[0].1, f.dir.join("data").join("shale").join("addon-programs").join("paper").join("1.2.0").join(linux().helper_name("paper")), "the program is the installer's");
    assert!(made[0].2.network && made[0].2.oauth && !made[0].2.programs, "the capabilities of its manifest");
    assert_eq!(f.app.status("zammad"), None, "another add-on stays down");
    f.app.start("zammad", &enabled, &waker()).unwrap();
    wait_for("zammad to run", || f.app.status("zammad") == Some(Status::Running));
    assert_eq!(f.made.lock().unwrap()[1].2, Capabilities::default(), "a shipped helper has none: the narrowest sandbox");
    f.app.start("zammad", &enabled, &waker()).unwrap();
    assert_eq!(f.made.lock().unwrap().len(), 2, "asking again does not make another host");
    f.app.stop("zammad");
    assert_eq!(f.app.status("zammad"), None);
}

// spec: EXT-002, EXT-029
#[test]
fn ext_002_a_start_of_an_add_on_that_is_not_installed_or_not_switched_on_says_why() {
    let mut f = plain("refuse");
    let why = f.app.start("ghost", &strings(&["ghost"]), &waker()).unwrap_err();
    assert_eq!(why, "Ghost is not installed");
    let why = f.app.start("zammad", &[], &waker()).unwrap_err();
    assert!(why.starts_with("Zammad is switched off") && why.contains("Settings → Add-ons"), "{why}");
    let why = f.app.start("../zammad", &strings(&["../zammad"]), &waker()).unwrap_err();
    assert!(why.contains("not installed"), "{why}");
    assert!(f.made.lock().unwrap().is_empty() && f.app.status("zammad").is_none(), "nothing was started");
}

// spec: EXT-002
#[test]
fn ext_002_an_add_on_that_is_switched_off_is_stopped_by_the_next_tick() {
    let mut f = plain("off");
    f.app.start("zammad", &strings(&["zammad"]), &waker()).unwrap();
    wait_for("zammad to run", || f.app.status("zammad") == Some(Status::Running));
    assert!(f.app.tick(&strings(&["zammad"])).is_empty() && f.app.status("zammad").is_some());
    assert!(f.app.tick(&[]).is_empty());
    assert_eq!(f.app.status("zammad"), None, "its host is gone, and with it the helper");
}

// spec: EXT-002
#[test]
fn ext_002_an_idle_add_on_is_stopped_by_its_host_and_starts_again_when_asked() {
    let mut f = fixture("idle", Kind::InApp, Timing { idle_timeout: Duration::from_millis(150), ..quick() }, false);
    let enabled = strings(&["zammad"]);
    f.app.start("zammad", &enabled, &waker()).unwrap();
    // (a host that was just made says Stopped until its thread has begun: wait for the run, then for the idle stop)
    wait_for("zammad to run", || f.app.status("zammad") == Some(Status::Running));
    wait_for("the idle stop", || f.app.status("zammad") == Some(Status::Stopped));
    let page = Page::build(&f.app, &enabled, None);
    assert_eq!(page.rows.iter().find(|r| r.id == "zammad").unwrap().state, State::Ready, "an idle add-on is ready, not off");
    f.app.start("zammad", &enabled, &waker()).unwrap();
    wait_for("zammad to run again", || f.app.status("zammad") == Some(Status::Running));
    assert_eq!(f.made.lock().unwrap().len(), 1, "the same host started the helper again");
}

// spec: EXT-002, EXT-087
#[test]
fn ext_002_a_ping_check_starts_the_add_on_and_shows_that_it_answered() {
    let mut f = plain("check");
    let enabled = strings(&["zammad"]);
    f.app.start("zammad", &enabled, &waker()).unwrap();
    assert_eq!(f.app.check_of("zammad"), None, "no check before one was asked for");
    f.app.check("zammad");
    assert_eq!(f.app.check_of("zammad"), Some(Check::Waiting));
    wait_for("the answer", || {
        f.app.tick(&enabled);
        f.app.check_of("zammad") == Some(Check::Answered)
    });
    let page = Page::build(&f.app, &enabled, None);
    assert_eq!(page.rows.iter().find(|r| r.id == "zammad").unwrap().check.as_deref(), Some("started and answered"));
    assert_eq!(f.app.status("zammad"), Some(Status::Running));
}

// spec: EXT-002, EXT-087
#[test]
fn ext_002_a_crash_loop_is_told_once_has_a_banner_with_retry_and_retry_starts_it_again() {
    let mut f = plain("crash");
    let enabled = strings(&["zammad"]);
    f.broken.store(true, SeqCst);
    f.app.start("zammad", &enabled, &waker()).unwrap();
    let mut notices = Vec::new();
    wait_for("the crash loop", || {
        notices.extend(f.app.tick(&enabled));
        f.app.status("zammad") == Some(Status::CrashLoop)
    });
    notices.extend(f.app.tick(&enabled));
    assert_eq!(notices.len(), 1, "told once, not at every frame: {notices:?}");
    assert!(notices[0].starts_with("Zammad keeps stopping"), "{notices:?}");
    let page = Page::build(&f.app, &enabled, None);
    let row = page.rows.iter().find(|r| r.id == "zammad").unwrap();
    assert_eq!(row.state, State::CrashLoop);
    let banner = row.banner.as_ref().expect("the banner of EXT-002");
    assert!(banner.can_retry && banner.text.eq_ignore_ascii_case(&notices[0]), "{banner:?}");
    // the person retries and this time it runs
    f.broken.store(false, SeqCst);
    f.app.retry("zammad");
    wait_for("zammad to run", || f.app.status("zammad") == Some(Status::Running));
    assert!(f.app.tick(&enabled).is_empty());
    assert!(Page::build(&f.app, &enabled, None).rows.iter().all(|r| r.banner.is_none()));
}

// spec: EXT-002, EXT-031, EXT-087
#[test]
fn ext_031_a_system_that_cannot_confine_the_helper_shows_the_reason_and_runs_nothing() {
    let mut f = fixture("refused", Kind::InApp, quick(), true);
    let enabled = strings(&["zammad"]);
    f.app.start("zammad", &enabled, &waker()).unwrap();
    wait_for("the refusal", || matches!(f.app.status("zammad"), Some(Status::Refused(_))));
    let page = Page::build(&f.app, &enabled, None);
    let row = page.rows.iter().find(|r| r.id == "zammad").unwrap();
    assert_eq!(row.state, State::Refused);
    let banner = row.banner.as_ref().unwrap();
    assert!(banner.text.contains("this system cannot confine it") && !banner.can_retry, "{banner:?}");
    assert!(!row.can_start && row.can_stop, "a refused add-on is not offered a Start that would do nothing, but can be stopped");
}

// ---------------------------------------------------------------- EXT-087: the page

fn vault_with_grants() -> VaultSettings {
    let mut v = VaultSettings::default();
    v.addon_grants.insert("zammad".into(), WriteGrant { folders: strings(&["addons/Zammad", "addons/Zammad-Kontakte"]) });
    v.addon_grants.insert("paper".into(), WriteGrant { folders: strings(&["Tickets", "Docs"]) });
    v
}

// spec: EXT-087
#[test]
fn ext_087_a_shipped_a_downloaded_and_a_disabled_add_on_are_listed_with_their_words() {
    let f = plain("page");
    let page = Page::build(&f.app, &strings(&["zammad"]), None);
    assert_eq!(page.rows.len(), 2);
    let paper = &page.rows[0];
    assert_eq!((paper.id.as_str(), paper.name.as_str(), paper.version.as_str()), ("paper", "paper", "1.2.0"));
    assert_eq!(paper.source, Source::Downloaded);
    assert_eq!(paper.source.text(), "downloaded");
    assert!(!paper.enabled && paper.state == State::Off && !paper.can_start && !paper.can_stop, "off: it never starts");
    assert_eq!(paper.state.text(), "off");
    assert_eq!(paper.capabilities, "may reach the network, sign in through the browser (OAuth)");
    let zammad = &page.rows[1];
    assert_eq!((zammad.name.as_str(), zammad.version.as_str()), ("zammad", VERSION));
    assert_eq!(zammad.source, Source::Ships);
    assert_eq!(zammad.source.text(), "ships with Shale");
    assert!(zammad.enabled && zammad.state == State::Ready && zammad.can_start);
    assert_eq!(zammad.capabilities, CAPABILITIES_UNKNOWN);
    assert_eq!(zammad.grant, GrantView::NoVault, "no vault is open");
    assert_eq!(page.intro, super::page::SHIPS_WITH_SHALE);
    assert!(page.needs.is_empty());
}

// spec: EXT-120, EXT-087
#[test]
fn ext_120_settings_shows_the_stored_folders() {
    let f = plain("grant-folders");
    let mut vault = vault_with_grants();
    let page = Page::build(&f.app, &[], Some(&vault));
    // the stored folders, vault-relative, with Revoke
    assert_eq!(page.rows[1].grant.text(), "may write notes in addons/Zammad, addons/Zammad-Kontakte");
    assert!(page.rows[1].grant.can_revoke());
    // a grant that names no folder is not a grant: it is shown as not granted and has nothing to revoke
    vault.addon_grants.insert("zammad".into(), WriteGrant::default());
    let row = &Page::build(&f.app, &[], Some(&vault)).rows[1];
    assert_eq!(row.grant, GrantView::NotAsked);
    assert!(!row.grant.can_revoke() && !row.grant.text().contains("anywhere"));
}

// spec: EXT-087, EXT-033
#[test]
fn ext_087_the_grant_is_shown_for_the_open_vault_and_revoking_removes_it() {
    let f = plain("grant");
    let mut vault = vault_with_grants();
    let page = Page::build(&f.app, &[], Some(&vault));
    assert_eq!(page.rows[0].grant, GrantView::Folders(strings(&["Tickets", "Docs"])));
    assert_eq!(page.rows[0].grant.text(), "may write notes in Tickets, Docs");
    assert_eq!(page.rows[1].grant, GrantView::Folders(strings(&["addons/Zammad", "addons/Zammad-Kontakte"])));
    assert_eq!(page.rows[1].grant.text(), "may write notes in addons/Zammad, addons/Zammad-Kontakte");
    assert!(page.rows[1].grant.can_revoke());
    let empty = VaultSettings::default();
    assert_eq!(Page::build(&f.app, &[], Some(&empty)).rows[0].grant, GrantView::NotAsked);
    assert!(!GrantView::NotAsked.can_revoke() && !GrantView::NoVault.can_revoke());
    assert!(revoke(&mut vault.addon_grants, "zammad") && !revoke(&mut vault.addon_grants, "zammad"));
    assert_eq!(Page::build(&f.app, &[], Some(&vault)).rows[1].grant, GrantView::NotAsked);
    // the grants live in the vault's settings file and come back
    let dir = TestDir::new("addons-app-grants");
    let (mut d, _) = VaultData::load(&dir);
    d.settings.addon_grants = vault_with_grants().addon_grants;
    d.save().unwrap();
    assert_eq!(VaultData::load(&dir).0.settings.addon_grants, vault_with_grants().addon_grants);
}

// spec: EXT-087, EXT-036, EXT-037
#[test]
fn ext_087_the_page_says_why_nothing_is_installed_where_the_build_ships_its_add_ons() {
    for (kind, word) in [(Kind::MacBundle, "macOS"), (Kind::Flatpak, "Flatpak")] {
        let f = fixture("kinds", kind, quick(), false);
        let page = Page::build(&f.app, &[], None);
        assert!(page.intro.contains(word), "{}", page.intro);
        assert_eq!(f.app.kind(), kind);
        assert_eq!(page.rows.len(), 1, "only what the build ships is listed: the helpers next to the program");
        assert_eq!(page.rows[0].source, Source::Ships);
    }
    let words = capability_words(&Capabilities { network: true, notify: true, ..Capabilities::default() });
    assert_eq!(words, "may reach the network, notify you");
    assert_eq!(capability_words(&Capabilities::default()), "none: it cannot reach the network or start programs");
    assert_eq!(name_of("git-sync"), "Git sync");
    assert_eq!(name_of("zammad"), "Zammad");
}

// spec: EXT-490
#[test]
fn ext_490_the_permissions_of_an_add_on_with_storage_say_that_it_keeps_files_and_how_much() {
    let manifest = |tail: &str| toml::from_str::<Manifest>(&format!("id = \"x\"\nname = \"X\"\nversion = \"1.0.0\"\nfamilies = [\"chat\"]\nprotocol = {{ min = \"1.0\", max = \"1.0\" }}\n{tail}")).unwrap();
    let plain = "none: it cannot reach the network or start programs";
    assert_eq!(permission_words(&manifest("")), plain);
    assert_eq!(permission_words(&manifest("[storage]\nwhy = \"Keys\"\nmax_size = 1073741824\n[[storage.files]]\nglob = \"*.db\"")), format!("{plain}; keeps files of its own on this computer (up to 1.0 GB): Keys"));
}

// spec: EXT-493
#[test]
fn ext_493_harm_in_the_folder_refuses_a_start_and_stops_a_running_add_on_until_the_person_starts_it() {
    let storage = "[storage]\nwhy = \"Keys\"\nmax_size = 1073741824\n[[storage.files]]\nglob = \"*.db\"\nkind = \"sqlite\"\n";
    let mut f = with_manifest("watch", "paper", "", storage);
    let on = strings(&["paper"]);
    let folder = crate::extension::launch::work_dir(&f.data, "paper");
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("keys.db");
    std::fs::write(&file, [b'x'; 600]).unwrap();
    let why = f.app.start("paper", &on, &waker()).unwrap_err();
    assert!(why.contains("keys.db should be a database"), "{why}");
    assert!(f.app.status("paper").is_none() && f.app.is_stopped_by_person("paper") && f.app.why_stopped("paper") == why);
    assert_eq!(f.app.why_held("paper"), why, "a chat that waits is told the reason, not that the person stopped it");
    std::fs::remove_file(&file).unwrap();
    f.app.allow_start("paper");
    f.app.start("paper", &on, &waker()).unwrap();
    wait_for("the add-on to run", || f.app.status("paper") == Some(Status::Running));
    std::fs::write(&file, [b'x'; 600]).unwrap();
    let mut told = Vec::new();
    wait_for("the watcher to stop it", || {
        told.extend(f.app.tick(&on));
        f.app.status("paper").is_none()
    });
    assert!(told.iter().any(|t| t.starts_with("Paper was stopped because keys.db")), "{told:?}");
    assert!(f.app.is_stopped_by_person("paper") && file.exists());
    f.app.allow_start("paper");
    f.app.stop_by_person("paper");
    assert!(f.app.why_held("paper").ends_with("was stopped in Settings → Add-ons: start it there"), "{}", f.app.why_held("paper"));
}

// ---------------------------------------------------------------- EXT-039: the words

/// `text` without its `{...}` placeholders, which name variables of the code (`{extension}`), not words.
fn without_placeholders(text: &str) -> String {
    let (mut out, mut depth) = (String::new(), 0);
    for c in text.chars() {
        match c {
            '{' => depth += 1,
            '}' if depth > 0 => depth -= 1,
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

/// Every string literal of the source text `src` that is not in a comment.
fn literals(src: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in src.lines().filter(|l| !l.trim_start().starts_with("//")) {
        let mut parts = line.split('"');
        parts.next();
        out.extend(parts.step_by(2).map(without_placeholders));
    }
    out
}

// spec: EXT-039
#[test]
fn ext_039_every_sentence_of_the_page_says_add_on_and_never_extension() {
    let mut said = Vec::new();
    let mut f = plain("words");
    f.broken.store(true, SeqCst);
    let enabled = strings(&["zammad", "paper"]);
    f.app.start("zammad", &enabled, &waker()).unwrap();
    wait_for("the crash loop", || f.app.status("zammad") == Some(Status::CrashLoop));
    f.app.tick(&enabled);
    let mut vault = vault_with_grants();
    vault.requires = strings(&["ghost", "paper"]);
    said.extend(Page::build(&f.app, &enabled, Some(&vault)).words());
    said.extend(Page::build(&f.app, &[], Some(&vault)).words());
    let refused = fixture("words-refused", Kind::InApp, quick(), true);
    let mut refused_app = refused.app;
    refused_app.start("zammad", &enabled, &waker()).unwrap();
    wait_for("the refusal", || matches!(refused_app.status("zammad"), Some(Status::Refused(_))));
    said.extend(Page::build(&refused_app, &enabled, None).words());
    for kind in [Kind::MacBundle, Kind::Flatpak] {
        said.extend(Page::build(&fixture("words-kind", kind, quick(), false).app, &[], Some(&vault)).words());
    }
    said.extend(notice(&Page::build(&f.app, &[], Some(&vault)).needs));
    for c in [Check::Waiting, Check::Answered, Check::Failed("the add-on stopped".into())] {
        said.push(c.text());
    }
    assert!(said.len() > 30, "{said:?}");
    for s in &said {
        assert!(!s.to_lowercase().contains("extension"), "{s:?} says extension, the person's word is add-on (EXT-039)");
    }
    assert!(said.iter().any(|s| s.contains("add-on")), "{said:?}");
    // what the page draws and what its model says are literals of these files
    for (name, src) in [
        ("settings/addons.rs", include_str!("../../settings/addons.rs")),
        ("extension/app/page.rs", include_str!("page.rs")),
        ("extension/app/requires.rs", include_str!("requires.rs")),
        ("extension/app/grant.rs", include_str!("grant.rs")),
        ("app/addons.rs", include_str!("../../app/addons.rs")),
    ] {
        for lit in literals(src) {
            assert!(!lit.to_lowercase().contains("extension"), "{name}: {lit:?} says extension (EXT-039)");
        }
    }
    // the words of the host that reach the page: refusals of the sandbox and of the handshake
    for (name, src) in [("extension/sandbox.rs", include_str!("../sandbox.rs")), ("extension/services/banner.rs", include_str!("../services/banner.rs")), ("extension/services/propose.rs", include_str!("../services/propose.rs"))] {
        for lit in literals(src).into_iter().filter(|l| l.contains(' ')) {
            assert!(!lit.contains("xtension"), "{name}: {lit:?} says extension (EXT-039)");
        }
    }
}

// ---------------------------------------------------------------- EXT-088: requires and "needs add-on X"

// spec: EXT-088
#[test]
fn ext_088_the_requires_list_is_written_once_sorted_and_comes_back_from_the_settings_file() {
    let dir = TestDir::new("addons-app-requires");
    let (mut d, _) = VaultData::load(&dir);
    assert!(d.settings.requires.is_empty());
    d.save().unwrap();
    let file = std::fs::read_to_string(VaultData::settings_path(&dir)).unwrap();
    assert!(!file.contains("requires"), "left out while empty: {file}");
    assert!(record(&mut d.settings, "zammad") && record(&mut d.settings, "paper"));
    assert!(!record(&mut d.settings, "zammad"), "no id twice");
    assert_eq!(d.settings.requires, strings(&["paper", "zammad"]), "sorted");
    d.save().unwrap();
    let file = std::fs::read_to_string(VaultData::settings_path(&dir)).unwrap();
    assert!(file.contains("\"requires\""), "{file}");
    let (back, problems) = VaultData::load(&dir);
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(back.settings.requires, strings(&["paper", "zammad"]), "read when the vault opens");
}

// spec: EXT-088, EXT-029
#[test]
fn ext_088_a_missing_add_on_and_a_switched_off_one_make_a_note_with_the_fix_that_exists() {
    let installed = strings(&["paper", "zammad"]);
    let got = needs(["ghost", "paper", "zammad", "ghost"], &installed, &strings(&["zammad"]), "Not here.");
    assert_eq!(got.len(), 2, "zammad is installed and on: no note; no id twice");
    assert_eq!((got[0].id.as_str(), got[0].fix.clone()), ("ghost", Fix::Unavailable("Not here.".into())));
    assert_eq!((got[1].id.as_str(), got[1].fix.clone()), ("paper", Fix::Enable));
    assert_eq!(got[0].text(), "This vault needs the add-on Ghost, which is not installed. Not here.");
    assert_eq!(got[1].text(), "This vault needs the add-on Paper, which is switched off.");
    assert_eq!(notice(&got[1..]).unwrap(), "This vault needs the add-on Paper, which is switched off. Settings → Add-ons has what you can do about it.");
    let both = notice(&got).unwrap();
    assert!(both.contains("Ghost, Paper") && both.contains("Settings → Add-ons"), "{both}");
    assert_eq!(notice(&[]), None);
}

// spec: EXT-088
#[test]
fn ext_088_the_page_lists_what_the_vault_requires_and_what_its_saved_tabs_asked_for() {
    let mut f = plain("needs");
    let mut vault = VaultSettings::default();
    record(&mut vault, "paper");
    let page = Page::build(&f.app, &[], Some(&vault));
    assert_eq!(page.needs.len(), 1);
    assert_eq!(page.needs[0].fix, Fix::Enable);
    assert!(Page::build(&f.app, &strings(&["paper"]), Some(&vault)).needs.is_empty(), "switched on: nothing to say");
    assert!(Page::build(&f.app, &[], None).needs.is_empty(), "no vault, no note");
    f.app.missing_views.insert("ghost".into());
    let page = Page::build(&f.app, &strings(&["paper"]), Some(&vault));
    assert_eq!(page.needs.len(), 1);
    assert_eq!(page.needs[0].id, "ghost");
    assert!(matches!(&page.needs[0].fix, Fix::Unavailable(why) if why == super::page::SHIPS_WITH_SHALE_WHY), "{:?}", page.needs[0].fix);
    // nothing was started or installed by looking
    assert!(f.made.lock().unwrap().is_empty());
}
