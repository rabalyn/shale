//! The feeds test stack (`tests/feeds-env/`, DEV-179, DEV-180, DEV-181, #1350): GoToSocial as the Mastodon server, a front that fills
//! only the gaps of `gaps.json`, a Bluesky stand-in, and the report of the filled gaps for the owner. No container is started: the
//! script runs with a stand-in for the compose command, and the Python parts run against stand-ins on 127.0.0.1 (`selftest.py`;
//! python3 is needed, a test without it says so and passes). The running stack is the first start's (#1350).
//! Linux only: the stack scripts are POSIX shell for podman.
#![cfg(target_os = "linux")]

use std::collections::BTreeSet;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Output};
use test_dir::TestDir;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn env_dir() -> PathBuf {
    root().join("tests/feeds-env")
}

fn read(path: PathBuf) -> String {
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn have(tool: &str) -> bool {
    Command::new(tool).arg("--version").output().is_ok()
}

/// A stand-in for the compose command: logs its arguments and the settings it was given, and answers the sign-in tokens.
const FAKE_COMPOSE: &str = r#"#!/bin/sh
echo "compose $*" >> "$FAKE/log"
echo "env project=$SHALE_FEEDS_ENV_PROJECT port=$SHALE_FEEDS_ENV_PORT dir=$SHALE_FEEDS_ENV_DIR" >> "$FAKE/log"
case "$*" in
  *"seed.py token anna"*) echo tok-anna ;;
  *"seed.py token tom"*) echo tok-tom ;;
esac
exit 0
"#;

struct Rig {
    dir: TestDir,
}

impl Rig {
    fn new(tag: &str) -> Rig {
        let dir = TestDir::new(&format!("feeds-env-{tag}"));
        std::fs::create_dir_all(dir.join("fake")).unwrap();
        let compose = dir.join("compose");
        std::fs::write(&compose, FAKE_COMPOSE).unwrap();
        std::fs::set_permissions(&compose, std::fs::Permissions::from_mode(0o755)).unwrap();
        Rig { dir }
    }

    fn run(&self, args: &[&str], data: &str, project: &str) -> Output {
        Command::new("sh")
            .arg(env_dir().join("feeds-env.sh"))
            .args(args)
            .env("SHALE_FEEDS_ENV_COMPOSE", self.dir.join("compose"))
            .env("SHALE_FEEDS_ENV_DIR", self.dir.join(data))
            .env("SHALE_FEEDS_ENV_PROJECT", project)
            .env("SHALE_FEEDS_ENV_PORT", "29443")
            .env("FAKE", self.dir.join("fake"))
            .env("SHALE_ENV_LOCK_FILE", self.dir.join("lock"))
            .env_remove("SHALE_ENV_LOCK_TOKEN")
            .output()
            .expect("sh runs")
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.dir.join("fake/log")).unwrap_or_default()
    }
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).to_string()
}

// spec: DEV-179
#[test]
fn dev_179_both_images_are_pinned_by_tag_and_digest_and_no_other_image_is_named() {
    let compose = read(env_dir().join("compose.yaml"));
    let images: Vec<&str> = compose.lines().filter_map(|l| l.trim().strip_prefix("image:")).map(str::trim).collect();
    assert_eq!(
        images,
        [
            "docker.io/superseriousbusiness/gotosocial:0.22.6@sha256:6bf55df3624400b791f33a18eceb4aa6405cefc1f2fdadd1b0092653fdc55aea",
            "docker.io/library/python:3.14.11-alpine@sha256:16db4fe526246b79c545d570d7498eb99a7f35d34d5fce8704d8a071dfd3d30d"
        ]
    );
    assert!(!compose.contains("build:"), "nothing is built");
}

// spec: DEV-179
#[test]
fn dev_179_ports_are_published_on_127_0_0_1_only_and_nothing_has_a_fixed_name() {
    let compose = read(env_dir().join("compose.yaml"));
    let ports: Vec<&str> = compose.lines().map(str::trim).filter(|l| l.starts_with("- \"") && l.contains(':') && l.contains("443")).collect();
    assert!(!ports.is_empty());
    assert!(ports.iter().all(|p| p.starts_with("- \"127.0.0.1:")), "{ports:?}");
    assert!(!compose.contains("container_name"), "a fixed container name would be shared by two copies");
    assert!(compose.contains("name: ${SHALE_FEEDS_ENV_PROJECT:-shale-feeds-env}") && compose.contains("${SHALE_FEEDS_ENV_PORT:-19443}"));
    assert!(!compose.contains("name: shale-"), "no fixed volume names: they come from the project name");
}

// spec: DEV-179
#[test]
fn dev_179_unknown_verbs_are_refused_and_up_takes_the_machine_wide_lock() {
    let rig = Rig::new("verbs");
    for args in [&["frobnicate"][..], &[], &["token", "mallory"], &["token"], &["code", "http://elsewhere.test/", "anna"], &["code", "https://social.shale.test/oauth/authorize?x=1", "nobody"]] {
        let out = rig.run(args, "data", "shale-feeds-env");
        assert_eq!(out.status.code(), Some(2), "{args:?}: {}", stderr(&out));
        assert!(rig.log().is_empty(), "{args:?} called nothing");
    }
    if !have("flock") {
        eprintln!("skipped the lock check: flock is not installed");
        return;
    }
    let out = rig.run(&["status"], "data", "shale-feeds-env");
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(!rig.dir.join("lock").exists(), "status takes no lock");
    let out = rig.run(&["down"], "data", "shale-feeds-env");
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(!read(rig.dir.join("lock")).trim().is_empty(), "down took the lock (its token is in the lock file)");
    let script = read(env_dir().join("feeds-env.sh"));
    assert!(script.contains("up|down|reset|seed|signin) . ../env-lock.sh"), "up, down, reset, seed and signin take the lock");
    // a variable the seed reads inside the container is passed in, not left in this shell
    assert!(script.contains("-e \"SHALE_FEEDS_NO_BACKDATE="), "the seed gets SHALE_FEEDS_NO_BACKDATE");
}

// spec: DEV-179
#[test]
fn dev_179_two_copies_use_their_own_project_port_and_folder_and_reset_refuses_a_folder_it_did_not_make() {
    let rig = Rig::new("copies");
    let out = rig.run(&["down"], "data-b", "shale-feeds-copy-b");
    assert!(out.status.success(), "{}", stderr(&out));
    let log = rig.log();
    assert!(log.contains("-p shale-feeds-copy-b -f compose.yaml down") && log.contains("project=shale-feeds-copy-b port=29443") && log.contains("data-b"), "{log}");
    // a folder of somebody else's: nothing is touched, nothing is called
    let foreign = rig.dir.join("foreign");
    std::fs::create_dir_all(foreign.join("state")).unwrap();
    std::fs::write(foreign.join("state/precious.txt"), "x").unwrap();
    let before = rig.log();
    let out = rig.run(&["reset"], "foreign", "shale-feeds-copy-b");
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(stderr(&out).contains("not a folder of this stack"), "{}", stderr(&out));
    assert!(foreign.join("state/precious.txt").exists() && rig.log() == before, "reset of a foreign folder touches nothing");
    // a folder the script made: reset takes down this project's volumes and removes state and out, not the certificates
    let out = rig.run(&["seed"], "mine", "shale-feeds-copy-b");
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(rig.dir.join("mine/.shale-feeds-env").is_file(), "the marker file");
    std::fs::create_dir_all(rig.dir.join("mine/certs")).unwrap();
    std::fs::write(rig.dir.join("mine/state/x"), "x").unwrap();
    let out = rig.run(&["reset"], "mine", "shale-feeds-copy-b");
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(rig.log().contains("-p shale-feeds-copy-b -f compose.yaml down -v"));
    assert!(!rig.dir.join("mine/state").exists() && rig.dir.join("mine/certs").is_dir());
}

// spec: DEV-179
#[test]
fn dev_179_a_project_name_that_is_not_of_this_stack_is_refused_before_anything_is_called() {
    let rig = Rig::new("prefix");
    for name in ["other-stack", "shale-feeds-", "shale-feeds-A", "shale-feeds-x y", "shale-mail-env"] {
        let out = rig.run(&["reset"], "data", name);
        assert_eq!(out.status.code(), Some(2), "{name:?}: {}", stderr(&out));
        assert!(stderr(&out).contains("SHALE_FEEDS_ENV_PROJECT"), "{}", stderr(&out));
    }
    assert!(rig.log().is_empty() && !rig.dir.join("data").exists(), "nothing was called or made");
    assert_eq!(rig.run(&["down"], "data", "shale-feeds-big").status.code(), Some(0));
}

// spec: DEV-179
#[test]
fn dev_179_the_sign_in_entries_are_what_shale_reads_and_the_pretend_secret_tool_finds_the_token() {
    let rig = Rig::new("signin");
    let out = rig.run(&["signin"], "data", "shale-feeds-env");
    assert!(out.status.success(), "{}", stderr(&out));
    let toml = read(rig.dir.join("data/out/accounts.toml"));
    assert!(
        toml.contains(
            "[[social_accounts]]\nid = \"mastodon:anna@social.shale.test\"\nnetwork = \"mastodon\"\nserver = \"https://social.shale.test\"\nhandle = \"anna@social.shale.test\"\ndisplay_name = \"Anna Vogt\"\nscopes = \"read write\""
        ),
        "{toml}"
    );
    assert!(toml.contains("id = \"bluesky:tom.bsky.shale.test\"") && toml.contains("server = \"https://bsky.shale.test\""), "{toml}");
    // the entry as the pretend `secret-tool` (tests/ui-env/secret-tool) is asked for it: the attributes of src/secrets.rs
    let looked_up = |server: &str, handle: &str| {
        let out = Command::new("sh")
            .arg(root().join("tests/ui-env/secret-tool"))
            .args(["lookup", "--", "application", "shale-addon/shale", "server", &format!("social:{}:{server}:{handle}", server.len()), "user", "secret"])
            .env("FAKE_SECRET_DIR", rig.dir.join("data/out/fake-secrets"))
            .output()
            .unwrap();
        (out.status.success(), String::from_utf8_lossy(&out.stdout).to_string())
    };
    assert_eq!(looked_up("https://social.shale.test", "anna@social.shale.test"), (true, "tok-anna".to_string()));
    assert_eq!(looked_up("https://social.shale.test", "tom@social.shale.test"), (true, "tok-tom".to_string()));
    assert_eq!(looked_up("https://bsky.shale.test", "anna.bsky.shale.test"), (true, "tcvw-3mpa-qk7n-hd2x".to_string()));
    assert!(!looked_up("https://social.shale.test", "grace@social.shale.test").0, "only the two signed-in accounts have an entry");
    let secrets = std::fs::metadata(rig.dir.join("data/out/fake-secrets")).unwrap().permissions().mode() & 0o777;
    assert_eq!(secrets, 0o700, "the folder with the tokens is the owner's only");
    // the token verb prints the token and nothing else on standard output
    let out = rig.run(&["token", "anna"], "data", "shale-feeds-env");
    assert_eq!(String::from_utf8_lossy(&out.stdout), "tok-anna\n");
}

// spec: DEV-179
#[test]
fn dev_179_the_certificate_has_the_names_and_the_stack_ignores_its_data_folder() {
    let script = read(env_dir().join("setup-certs.sh"));
    for name in ["DNS:social.shale.test", "DNS:bsky.shale.test", "DNS:localhost", "IP:127.0.0.1", "DNS:plc.directory", "DNS:video.bsky.app"] {
        assert!(script.contains(name), "{name}");
    }
    assert!(read(env_dir().join(".gitignore")).lines().any(|l| l == "data/"), "the CA key, the tokens and the state are never committed");
    // the stack's own names, nothing else, are what the seed and the script name
    for file in ["seed.py", "bsky.py", "feeds-env.sh", "compose.yaml", "gaps.json"] {
        let text = read(env_dir().join(file));
        for bad in ["mastodon.social", "bsky.social", "gmail.", "fosstodon", "hachyderm", "@yahoo", "@outlook", "ada@", "bob@"] {
            assert!(!text.contains(bad), "{file} names {bad}");
        }
    }
}

// spec: DEV-179
#[test]
fn dev_179_the_seed_has_invented_people_only_and_example_test_addresses() {
    let seed = read(env_dir().join("seed.py"));
    for name in ["Anna Vogt", "Tom Berger", "Grace Lindqvist", "Mira Okafor", "Harbour Post"] {
        assert!(seed.contains(name), "{name}");
    }
    let hosts = regex::Regex::new(r"[a-z0-9-]+(\.[a-z0-9-]+)*\.(com|org|net|io|social|app|de|info|dev)\b").unwrap();
    // (www.w3.org is the name of the JSON-LD context of a DID document, a text and no server)
    let allowed = ["plc.directory", "video.bsky.app", "www.w3.org"];
    for file in ["seed.py", "bsky.py"] {
        for m in hosts.find_iter(&read(env_dir().join(file))) {
            assert!(allowed.contains(&m.as_str()), "{file}: the host {}", m.as_str());
        }
    }
}

fn python_part(part: &str) -> Option<String> {
    if !have("python3") {
        eprintln!("skipped {part}: python3 is not installed");
        return None;
    }
    let out = Command::new("python3").arg("-I").arg(env_dir().join("selftest.py")).arg(part).output().expect("python3 runs");
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(out.status.success(), "selftest {part} failed:\n{text}\n{}", stderr(&out));
    Some(text)
}

// spec: DEV-179
#[test]
fn dev_179_a_seed_that_stopped_half_way_is_refused_and_not_called_done() {
    if let Some(text) = python_part("seed") {
        for line in ["a half-made seed is refused", "a finished seed is left alone"] {
            assert!(text.contains(&format!("ok {line}")), "{line}: {text}");
        }
    }
}

// spec: DEV-179, DEV-180
#[test]
fn dev_180_the_front_passes_a_request_and_its_answer_on_unchanged() {
    if let Some(text) = python_part("front") {
        for line in ["front passes a request and its answer unchanged", "front passes a file unchanged", "front passes an error"] {
            assert!(text.contains(&format!("ok {line}")), "{text}");
        }
    }
}

// spec: DEV-180
#[test]
fn dev_180_the_front_fills_each_listed_gap_and_only_that() {
    if let Some(text) = python_part("fills") {
        let gaps: serde_json::Value = serde_json::from_str(&read(env_dir().join("gaps.json"))).unwrap();
        for g in gaps["gaps"].as_array().unwrap() {
            let id = g["id"].as_str().unwrap();
            assert!(text.lines().any(|l| l == format!("ok {id}")), "no proof for the gap {id}:\n{text}");
        }
    }
}

// spec: DEV-180
#[test]
fn dev_180_the_front_refuses_a_gap_in_one_of_the_two_places_only() {
    if let Some(text) = python_part("gaps") {
        for line in ["the front refuses a handler without an entry", "front.py --check refuses a gap list that does not match the handlers", "an entry that is not listed does not act", "gaps.json and the handlers agree"] {
            assert!(text.contains(&format!("ok {line}")), "{text}");
        }
    }
}

fn report_sections(report: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vec![];
    for line in report.lines() {
        if let Some(id) = line.strip_prefix("### `").and_then(|l| l.strip_suffix('`')) {
            out.push((id.to_string(), String::new()));
        } else if line.starts_with("## ") {
            out.push((String::new(), String::new()));
        } else if let Some(last) = out.last_mut() {
            last.1.push_str(line);
            last.1.push('\n');
        }
    }
    out.retain(|(id, _)| !id.is_empty());
    out
}

// spec: DEV-180
#[test]
fn dev_180_gaps_json_and_the_report_hold_exactly_the_same_ids_and_every_entry_is_whole() {
    let gaps: serde_json::Value = serde_json::from_str(&read(env_dir().join("gaps.json"))).unwrap();
    let mut json_ids = BTreeSet::new();
    for g in gaps["gaps"].as_array().unwrap() {
        for field in ["id", "title", "kind", "feature", "catches", "evidence", "checked_by", "clip"] {
            assert!(!g[field].is_null() && g[field] != "" && g[field] != serde_json::json!([]), "{}: {field}", g["id"]);
        }
        assert!(json_ids.insert(g["id"].as_str().unwrap().to_string()), "an id twice: {}", g["id"]);
    }
    let report = read(root().join("docs/screenshots/mastodon-gaps.md"));
    let sections = report_sections(&report);
    let report_ids: BTreeSet<String> = sections.iter().map(|(id, _)| id.clone()).collect();
    assert_eq!(json_ids, report_ids, "gaps.json and docs/screenshots/mastodon-gaps.md must hold the same ids");
    assert_eq!(sections.len(), report_ids.len(), "an id twice in the report");
    for (id, body) in &sections {
        for label in [
            "**Feature in Shale:**",
            "**GoToSocial 0.22.6:**",
            "**What the stub invents:**",
            "**Clip:**",
            "**Check it yourself:**",
            "**Expected result in Shale:**",
            "**Status:**",
            "**Your finding:**",
            "**Date and Mastodon version of the server:**",
        ] {
            assert!(body.contains(label), "{id} has no {label}");
        }
        // the owner changes the status when they have looked (the report says how): both are whole entries
        assert!(body.contains("**Status:** not checked") || body.contains("**Status:** checked: "), "{id}: the status is \"not checked\" or \"checked: …\"");
        assert!(body.contains("**Only reads.**") || body.contains("**Posts or changes something"), "{id} has no step that says what it does");
        assert!(body.contains("1. "), "{id}: numbered steps");
    }
    // the report names no real server, account or person
    for bad in ["mastodon.social", "mas.to", "@gmail", "bsky.social"] {
        assert!(!report.contains(bad), "the report names {bad}");
    }
    // the table of the README has the id of every gap in its verdict column
    let readme = read(env_dir().join("README.md"));
    for id in &json_ids {
        assert!(readme.contains(&format!("`{id}`")), "README.md: the table does not name {id}");
    }
}

// spec: DEV-181
#[test]
fn dev_181_the_bluesky_stand_in_answers_what_shale_calls_and_keeps_a_like_a_post_and_its_deletion() {
    if let Some(text) = python_part("bsky") {
        for line in
            ["createSession", "getTimeline", "like and delete the like", "repost", "post and the record key", "reply and quote", "delete a post", "notifications", "handle, DID document, blob and video service", "state kept in a file"]
        {
            assert!(text.lines().any(|l| l == format!("ok {line}")), "{line}:\n{text}");
        }
    }
}
