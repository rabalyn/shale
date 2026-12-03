//! The `change-event` command of the CalDAV test stack (`tests/caldav-env/caldav-env.sh`, DEV-107, #961): what another CalDAV client does
//! to an event while Shale's window shows it, for the conflict scenarios of the UI tests. The tests put a stand-in `curl` first on the
//! PATH, which logs its calls and answers from files, so no server is needed; the real server is the scenarios' (`tests/ui/caldav.conf`).
//! Linux only: the stack scripts are POSIX shell for podman.
#![cfg(target_os = "linux")]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use test_dir::TestDir;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// The stand-in for `curl`: a REPORT answers with `found.xml`, a GET writes `<href name>.ics` and its `etag` header, a PUT keeps the
/// body in `put.ics` and answers with the code in `put-code`; every call is one line of `log`.
const FAKE_CURL: &str = r#"#!/bin/sh
method=GET url="" out="" hdr="" fmt="" body="" match=""
echo "curl $*" >> "$FAKE/log"
while [ $# -gt 0 ]; do
  case $1 in
    -X) method=$2; shift 2 ;;
    -o) out=$2; shift 2 ;;
    -D) hdr=$2; shift 2 ;;
    -w) fmt=$2; shift 2 ;;
    -H) case $2 in If-Match:*) echo "$2" >> "$FAKE/if-match" ;; esac; shift 2 ;;
    --data) echo "$2" > "$FAKE/report-body"; shift 2 ;;
    --data-binary) cp "${2#@}" "$FAKE/put.ics"; shift 2 ;;
    --cacert | -u) shift 2 ;;
    -q | -sS) shift ;;
    *) url=$1; shift ;;
  esac
done
echo "$method $url" >> "$FAKE/requests"
case $method in
  REPORT) [ ! -f "$FAKE/no-answer" ] || exit 7; cat "$FAKE/found.xml" ;;
  PUT) [ -z "$out" ] || : > "$out"; cat "$FAKE/put-code" ;;
  *)
    name=${url##*/}
    [ -z "$hdr" ] || printf 'HTTP/1.1 200 OK\r\nETag: %s\r\nContent-Type: text/calendar\r\n\r\n' "$(cat "$FAKE/etag-$name")" > "$hdr"
    cp "$FAKE/$name" "$out"
    ;;
esac
"#;

struct Rig {
    dir: TestDir,
}

impl Rig {
    fn new(tag: &str) -> Rig {
        let dir = TestDir::new(&format!("caldav-env-files-{tag}"));
        for sub in ["bin", "fake"] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
        }
        let curl = dir.join("bin/curl");
        std::fs::write(&curl, FAKE_CURL).unwrap();
        std::fs::set_permissions(&curl, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(dir.join("ca.crt"), "not a certificate: the stand-in curl never reads it\n").unwrap();
        std::fs::write(dir.join("fake/put-code"), "204").unwrap();
        // two events whose title contains "Server lunch": only the second is exactly that
        std::fs::write(
            dir.join("fake/found.xml"),
            "<?xml version='1.0'?><ns0:multistatus xmlns:ns0=\"DAV:\"><ns0:response><ns0:href>/shale/work/a.ics</ns0:href></ns0:response><ns0:response><ns0:href>/shale/work/b.ics</ns0:href></ns0:response></ns0:multistatus>",
        )
        .unwrap();
        Self::event(&dir, "a.ics", "Server lunch edited", "\"etag-a\"");
        Self::event(&dir, "b.ics", "Server lunch", "\"etag-b\"");
        Rig { dir }
    }

    fn event(dir: &Path, name: &str, summary: &str, etag: &str) {
        let ics = format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:{name}\r\nSUMMARY:{summary}\r\nDTSTART:20261114T100000Z\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n");
        std::fs::write(dir.join("fake").join(name), ics).unwrap();
        std::fs::write(dir.join("fake").join(format!("etag-{name}")), etag).unwrap();
    }

    fn change(&self, args: &[&str]) -> Output {
        let path = format!("{}:{}", self.dir.join("bin").display(), std::env::var("PATH").unwrap_or_default());
        Command::new("sh")
            .arg(root().join("tests/caldav-env/caldav-env.sh"))
            .arg("change-event")
            .args(args)
            .env("PATH", path)
            .env("FAKE", self.dir.join("fake"))
            .env("SHALE_CALDAV_ENV_CA", self.dir.join("ca.crt"))
            .env("SHALE_CALDAV_ENV_URL", "https://stand-in.test:1")
            .env("SHALE_CALDAV_ENV_COMPOSE", "true")
            .env("SHALE_ENV_LOCK_FILE", self.dir.join("lock"))
            .env_remove("SHALE_ENV_LOCK_TOKEN")
            .output()
            .expect("sh runs")
    }

    fn fake(&self, file: &str) -> String {
        std::fs::read_to_string(self.dir.join("fake").join(file)).unwrap_or_default()
    }
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).to_string()
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).to_string()
}

// spec: DEV-107
#[test]
fn dev_107_change_event_puts_the_new_title_with_the_etag_of_the_event_whose_title_is_exactly_the_old_one() {
    let rig = Rig::new("put");
    let out = rig.change(&["work", "Server lunch", "Server lunch changed on the server"]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    assert!(stdout(&out).contains("/shale/work/b.ics") && stdout(&out).contains("Server lunch changed on the server"), "{}", stdout(&out));
    let requests = rig.fake("requests");
    assert!(requests.contains("REPORT https://stand-in.test:1/shale/work/\n"), "{requests}");
    assert_eq!(requests.matches("PUT ").count(), 1, "one event is changed: {requests}");
    assert!(requests.contains("PUT https://stand-in.test:1/shale/work/b.ics\n"), "the event with exactly that title: {requests}");
    // the search asks for the title, and the change holds the tag of the copy it read
    assert!(rig.fake("report-body").contains(">Server lunch</C:text-match>") && rig.fake("report-body").contains("name=\"SUMMARY\""), "{}", rig.fake("report-body"));
    assert_eq!(rig.fake("if-match").trim(), "If-Match: \"etag-b\"");
    // only the title changed, and the lines still end in CRLF
    assert_eq!(rig.fake("put.ics"), "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:b.ics\r\nSUMMARY:Server lunch changed on the server\r\nDTSTART:20261114T100000Z\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n");
}

// spec: DEV-107
#[test]
fn dev_107_change_event_fails_with_exit_1_when_nothing_matches_or_the_server_refuses_or_does_not_answer() {
    // no event has that title
    let rig = Rig::new("nomatch");
    let out = rig.change(&["work", "Server", "x"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr(&out).contains("no event titled 'Server' in work"), "{}", stderr(&out));
    assert!(!rig.fake("requests").contains("PUT"), "nothing is written");
    // the event was changed meanwhile: the server refuses the stale tag
    let rig = Rig::new("refused");
    std::fs::write(rig.dir.join("fake/put-code"), "412").unwrap();
    let out = rig.change(&["work", "Server lunch", "x"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr(&out).contains("answered 412"), "{}", stderr(&out));
    // the server does not answer
    let rig = Rig::new("down");
    std::fs::write(rig.dir.join("fake/no-answer"), "").unwrap();
    let out = rig.change(&["work", "Server lunch", "x"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr(&out).contains("does not answer"), "{}", stderr(&out));
    // no certificate authority yet: the stack has not been brought up
    let rig = Rig::new("noca");
    std::fs::remove_file(rig.dir.join("ca.crt")).unwrap();
    let out = rig.change(&["work", "Server lunch", "x"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr(&out).contains("no certificate authority") && rig.fake("log").is_empty(), "{}", stderr(&out));
}

// spec: DEV-107
#[test]
fn dev_107_change_event_takes_only_a_known_calendar_and_plain_titles_and_asks_the_server_nothing_otherwise() {
    let rig = Rig::new("args");
    let cases: &[(&[&str], &str)] = &[
        (&[], "usage"),
        (&["work", "a"], "usage"),
        (&["work", "a", "b", "c"], "usage"),
        (&["trash", "a", "b"], "the calendar is work, private or moves"),
        (&["work", "", "b"], "is not empty"),
        (&["work", "a", ""], "is not empty"),
        (&["work", "a<b", "b"], "letters, digits, space"),
        (&["work", "a", "b\"c"], "letters, digits, space"),
        (&["work", "a", "b;c"], "letters, digits, space"),
        (&["work", "$(touch pwned)", "b"], "letters, digits, space"),
        (&["work", "a", "b&c"], "letters, digits, space"),
        (&["work", "a", "b\nc"], "letters, digits, space"),
    ];
    for (args, want) in cases {
        let out = rig.change(args);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {}", stderr(&out));
        assert!(stderr(&out).contains(want), "{args:?}: {want} missing in {}", stderr(&out));
    }
    assert!(rig.fake("log").is_empty(), "the server was not asked: {}", rig.fake("log"));
    assert!(!root().join("tests/caldav-env/pwned").exists());
}

// spec: DEV-107
#[test]
fn dev_107_change_event_takes_the_lock_of_the_stacks_like_up_down_and_reset() {
    let script = std::fs::read_to_string(root().join("tests/caldav-env/caldav-env.sh")).unwrap();
    assert!(script.contains("up|down|reset|change-event) . ../env-lock.sh; . ../env-up.sh; shale_env_lock"), "the commands that use the stack take the lock (DEV-034)");
    assert!(script.contains("--cacert \"$ca\"") && !script.contains(" -k ") && !script.contains("--insecure"), "the certificate is checked against the stack's own CA");
}
