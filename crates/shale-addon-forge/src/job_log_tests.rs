// spec: FRG-234
//! The tests of the end of a job's log (FRG-234, EXT-416): bytes to lines, with every kind of escape sequence of a terminal, a carriage return, controls, bidi and
//! zero-width characters, half a character, the first line of a cut log, the limits of 200 lines and 500 characters, GitLab's markers, and the hostile log of the pretend forges.

use super::*;
use crate::fake_logs;
use shale_source_protocol::validate::Validate;

fn lines_of(text: &str) -> Vec<String> {
    answer(text.as_bytes(), text.len() as u64).lines
}

fn one(text: &str) -> String {
    let lines = lines_of(text);
    assert!(lines.len() <= 1, "{text:?} -> {lines:?}");
    lines.into_iter().next().unwrap_or_default()
}

#[test]
fn frg_234_a_short_log_is_all_its_lines_with_the_colours_gone() {
    let log = fake_logs::short();
    let a = answer(&log, log.len() as u64);
    assert_eq!(a.lines, ["Set up job", "Build started", "cargo test", "test failed: one thing went wrong", "Process completed with exit code 1."]);
    assert!(!a.cut);
    assert_eq!(a.bytes, log.len() as u64);
    a.validate().unwrap();
}

#[test]
fn frg_234_each_kind_of_escape_sequence_goes_with_what_it_holds() {
    let cases: [(&str, &str); 17] = [
        ("a\x1b[31mred\x1b[0mb", "aredb"),
        ("\x1b[1;32;40mgreen", "green"),
        ("x\x1b[2Ky", "xy"),
        ("x\x1b[?25ly", "xy"),
        ("x\u{9b}31my", "xy"),
        ("a\x1b]0;title\x07b", "ab"),
        ("a\x1b]8;;https://evil.example/\x1b\\b", "ab"),
        ("a\x1b]0;t\u{9c}b", "ab"),
        ("a\u{9d}0;t\x07b", "ab"),
        ("a\x1bPq data\x1b\\b", "ab"),
        ("a\x1bXsos text\x1b\\b", "ab"),
        ("a\x1b^pm text\x07b", "ab"),
        ("a\x1b_apc text\x1b\\b", "ab"),
        ("a\u{90}dcs\u{9c}b", "ab"),
        ("a\x1b7b", "ab"),
        ("x\x1b(By", "xy"),
        ("x\x1b\\y", "xy"),
    ];
    for (input, expected) in cases {
        assert_eq!(one(input), expected, "{input:?}");
    }
}

#[test]
fn frg_234_an_unfinished_sequence_goes_to_the_end_of_its_line_and_no_further() {
    for input in ["text\x1b[31", "text\x1b]0;never ends", "text\x1bP never ends", "text\x1b", "text\u{9b}", "text\x1b(", "text\u{9d}0;title"] {
        assert_eq!(one(input), "text", "{input:?}");
    }
    assert_eq!(lines_of("a\x1b]0;x\nnext"), ["a", "next"], "the sequence does not run over the line");
    assert_eq!(lines_of("a\x1b[31\nnext"), ["a", "next"]);
    assert_eq!(lines_of("a\x1b]0;x\rnext"), ["a", "next"], "nor over a carriage return");
}

#[test]
fn frg_234_a_carriage_return_ends_a_line_so_that_nothing_is_overwritten_unseen() {
    assert_eq!(lines_of("progress 10%\rprogress 100%\n"), ["progress 10%", "progress 100%"]);
    assert_eq!(lines_of("a\r\nb\n"), ["a", "b"]);
    assert_eq!(lines_of("a\rb\r\nc"), ["a", "b", "c"]);
    assert_eq!(lines_of("x\r\r\ny"), ["x", "", "y"]);
    assert_eq!(lines_of("secret\roverwritten"), ["secret", "overwritten"], "what a terminal would draw over is still seen");
}

#[test]
fn frg_234_controls_bidi_and_zero_width_characters_go_and_a_tab_is_a_space() {
    assert_eq!(one("t\tb"), "t b");
    assert_eq!(one("a\u{7}b\u{0}c\u{7f}d\u{8}e"), "abcde");
    assert_eq!(one("bidi \u{202E}rev\u{200B}x\u{2066}y\u{2069}z\u{200F}"), "bidi revxyz");
    assert_eq!(one("zero\u{200C}\u{200D}\u{2060}\u{FEFF}width"), "zerowidth");
    assert_eq!(one("a\u{85}b\u{2028}c\u{2029}d"), "abcd", "C1 controls and the line and paragraph separators");
    // what is left holds nothing the host's check refuses
    let a = answer("t\tb\u{202E}\u{7}\x1b[31m".as_bytes(), 12);
    a.validate().unwrap();
}

#[test]
fn frg_234_html_links_and_javascript_addresses_stay_text() {
    let line = "<script>alert(1)</script> [[Private note]] javascript:alert(1) ![x](https://tracker.example.test/p.png) <a href=\"file:///etc/passwd\">x</a>";
    assert_eq!(one(line), line);
}

#[test]
fn frg_234_half_a_character_is_one_replacement_character_and_is_gone_with_the_first_line_of_a_cut_log() {
    // the cut fell inside the four bytes of an emoji: the first line is dropped, and with it what is left of the character
    let mut kept = vec![0x98, 0x80];
    kept.extend_from_slice(b"rest of the first line\nsecond\n");
    let a = answer(&kept, kept.len() as u64 + 1000);
    assert_eq!((a.lines.as_slice(), a.cut), (["second".to_string()].as_slice(), true));
    // bytes that are no UTF-8 in the middle of a log become U+FFFD
    assert_eq!(answer(b"bad \xff byte\n", 11).lines, ["bad \u{FFFD} byte"]);
}

#[test]
fn frg_234_the_first_line_goes_only_when_the_log_was_cut() {
    let kept = b"half line\nfull\n";
    let whole = answer(kept, kept.len() as u64);
    assert_eq!((whole.lines.as_slice(), whole.cut), (["half line".to_string(), "full".to_string()].as_slice(), false));
    let cut = answer(kept, kept.len() as u64 + 10);
    assert_eq!((cut.lines.as_slice(), cut.cut, cut.bytes), (["full".to_string()].as_slice(), true, kept.len() as u64 + 10));
    // one long line without an end, cut: all of it may be half a line
    let one_line = answer(b"no end of line at all", 5000);
    assert_eq!((one_line.lines.len(), one_line.cut), (0, true));
    assert_eq!(answer(b"", 0).lines.len(), 0);
}

#[test]
fn frg_234_at_most_200_lines_of_500_characters_are_kept_and_the_answer_says_when_it_left_out() {
    let many: String = (1..=250).map(|n| format!("line {n}\n")).collect();
    let a = answer(many.as_bytes(), many.len() as u64);
    assert_eq!((a.lines.len(), a.lines[0].as_str(), a.lines[199].as_str(), a.cut), (200, "line 51", "line 250", true));
    let exact: String = (1..=200).map(|n| format!("line {n}\n")).collect();
    let a = answer(exact.as_bytes(), exact.len() as u64);
    assert_eq!((a.lines.len(), a.cut), (200, false), "200 lines are all there is room for, and none was left out");
    let long = format!("{}\nshort\n", "x".repeat(600));
    let a = answer(long.as_bytes(), long.len() as u64);
    assert_eq!((a.lines[0].chars().count(), a.lines[1].as_str(), a.cut), (500, "short", true));
    let exactly = format!("{}\n", "y".repeat(500));
    let a = answer(exactly.as_bytes(), exactly.len() as u64);
    assert_eq!((a.lines[0].chars().count(), a.cut), (500, false));
    // the character count, not the bytes
    let wide = format!("{}\n", "ü".repeat(500));
    assert_eq!(answer(wide.as_bytes(), wide.len() as u64).lines[0].chars().count(), 500);
    a.validate().unwrap();
}

#[test]
fn frg_234_the_empty_lines_at_the_end_go_and_the_ones_in_the_middle_stay() {
    assert_eq!(lines_of("a\n\n\n   \n"), ["a"]);
    assert_eq!(lines_of("a\n\nb\n"), ["a", "", "b"]);
    assert_eq!(lines_of("\n\n"), Vec::<String>::new());
    assert_eq!(lines_of("a\n\x1b[0K\nb"), ["a", "b"], "a line of nothing but an escape sequence is no line");
}

#[test]
fn frg_234_the_marker_lines_of_gitlab_are_not_text() {
    let log = "section_start:1700000000:prepare_executor\r\x1b[0K\x1b[36;1mPreparing the executor\x1b[0;m\nsection_end:1700000001:prepare_executor\r\x1b[0K\nrest";
    assert_eq!(lines_of(log), ["Preparing the executor", "rest"]);
    // a line that only starts like a marker is text
    assert_eq!(lines_of("section_start: is a word\nsection_end:abc:name\n"), ["section_start: is a word", "section_end:abc:name"]);
}

#[test]
fn frg_234_the_hostile_log_comes_out_as_plain_text_that_the_host_accepts() {
    let log = fake_logs::hostile();
    let a = answer(&log, log.len() as u64);
    assert_eq!(
        a.lines,
        [
            "plain line",
            "red text",
            "after the title",
            "a link",
            "progress 10%",
            "progress 100%",
            "bidi reversed zero width",
            "c1 not red",
            "<script>alert(1)</script> [[Private note]] javascript:alert(1) ![x](https://tracker.example.test/p.png)",
            "unfinished ",
        ]
    );
    a.validate().unwrap();
}

#[test]
fn frg_234_the_end_of_a_big_log_is_its_last_200_lines_and_says_how_long_the_whole_was() {
    let log = fake_logs::big();
    let kept = &log[log.len() - crate::job_log::TAIL_BYTES as usize..];
    let a = answer(kept, log.len() as u64);
    assert_eq!((a.lines.len(), a.cut, a.bytes), (200, true, log.len() as u64));
    assert_eq!(a.lines.last().map(String::as_str), Some(fake_logs::BIG_LAST));
    assert!(a.lines.iter().all(|l| l.starts_with("step ") || l == fake_logs::BIG_LAST));
    a.validate().unwrap();
}

#[test]
fn frg_234_a_hostile_amount_of_escape_characters_is_read_once_and_gives_nothing() {
    // (the work is linear in the input: every character is looked at once; a quadratic reading of these would not end)
    for unit in ["\x1b", "\x1b[", "\x1b]", "\u{9b}", "\x1b]0;"] {
        let text = unit.repeat(65_536 / unit.len());
        let a = answer(text.as_bytes(), text.len() as u64);
        assert!(a.lines.is_empty(), "{unit:?}: {:?}", a.lines.len());
    }
}

#[test]
fn frg_234_the_answer_names_no_text_of_the_log_in_its_debug_output() {
    let a = answer(b"password=hunter2 is printed here\n", 33);
    let shown = format!("{a:?}");
    assert!(!shown.contains("hunter2") && shown.contains("lines") && shown.contains("33"), "{shown}");
}

// The request itself, per forge: one request, to the address of the log, only its end, never again and never kept.

use crate::account::AccountConfig;
use crate::backend::{backend_for, Cx};
use crate::client::Client;
use crate::clock::ManualClock;
use crate::error::ForgeError;
use crate::net::Net;
use crate::testkit::{record, rig, ACCOUNT, START_MS};
use serde_json::Value;
use shale_source_protocol::framing::{RpcError, INTERNAL_ERROR};
use shale_source_protocol::{ForgeJobLogParams, Header, HttpRequest, HttpResponse, LargeBody};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// What the pretend host does with the one request.
#[derive(Clone)]
enum Says {
    Status(u16, &'static str),
    Lost,
    Large,
}

struct OneAnswer {
    says: Says,
    requests: Mutex<Vec<HttpRequest>>,
    waits: Mutex<usize>,
}

impl Net for OneAnswer {
    fn http(&self, request: &HttpRequest) -> Result<HttpResponse, RpcError> {
        self.requests.lock().unwrap().push(request.clone());
        let plain = |status, body: &str| {
            let mut answer = fake_logs::response(request, status, body.as_bytes());
            answer.headers.push(Header { name: "Retry-After".into(), value: "1".into() });
            answer
        };
        match &self.says {
            Says::Status(status, body) => Ok(plain(*status, body)),
            Says::Lost => Err(RpcError::new(INTERNAL_ERROR, "the connection broke while the answer was coming in")),
            Says::Large => Ok(HttpResponse { large: Some(LargeBody { handle: 1, size: 600_000, sha256: "ab".repeat(32) }), ..plain(200, "") }),
        }
    }

    fn notify(&self, _method: &str, _params: Value) {}

    fn wait(&self, _duration: Duration) {
        *self.waits.lock().unwrap() += 1;
    }
}

const FORGES: [(&str, &str, &str); 4] = [
    ("github", "https://github.com", "https://api.github.com/repos/o/n/actions/jobs/77/logs"),
    ("forgejo", "https://forge.example.org", "https://forge.example.org/api/v1/repos/o/n/actions/jobs/77/logs"),
    ("gitea", "https://gitea.example.org", "https://gitea.example.org/api/v1/repos/o/n/actions/jobs/77/logs"),
    ("gitlab", "https://gitlab.example.org", "https://gitlab.example.org/api/v4/projects/o%2Fn/jobs/77/trace"),
];

fn asked(kind: &str, url: &str, job: &str, says: Says) -> (Result<shale_source_protocol::ForgeJobLogAnswer, ForgeError>, Arc<OneAnswer>) {
    let account = AccountConfig::from_record(ACCOUNT, &record(url, kind)).expect("an account");
    let client = Client::new(Arc::new(ManualClock::new(START_MS)));
    let net = Arc::new(OneAnswer { says, requests: Mutex::default(), waits: Mutex::default() });
    let p = ForgeJobLogParams { account: ACCOUNT.into(), repo: "o/n".into(), job: job.into() };
    let answer = backend_for(account.kind).unwrap().job_log(&Cx { net: &*net, client: &client, account: &account }, &p);
    (answer, net)
}

#[test]
fn frg_234_each_forge_asks_for_the_end_of_the_log_at_its_own_address_once() {
    for (kind, url, expected) in FORGES {
        let (answer, net) = asked(kind, url, "77", Says::Status(200, "one\ntwo\n"));
        assert_eq!(answer.unwrap().lines, ["one", "two"], "{kind}");
        let requests = net.requests.lock().unwrap();
        assert_eq!(requests.len(), 1, "{kind}");
        let r = &requests[0];
        assert_eq!((r.method.as_str(), r.url.as_str(), r.tail_bytes, r.body.as_ref(), r.to_blob), ("GET", expected, Some(65536), None, false), "{kind}");
        r.validate().unwrap();
        let accept = r.headers.iter().find(|h| h.name == "Accept").map(|h| h.value.as_str());
        // (GitHub asks for its own media type and answers the redirect to the storage; the others serve plain text)
        assert!(if kind == "github" { accept.is_some_and(|a| a.contains("github")) } else { accept == Some("*/*") }, "{kind}: {accept:?}");
    }
}

#[test]
fn frg_234_no_answer_of_a_forge_is_asked_again_and_no_error_holds_the_body() {
    const BODY: &str = "SECRET-OF-A-JOB";
    for (kind, url, _) in FORGES {
        for says in [Says::Status(401, BODY), Says::Status(403, BODY), Says::Status(404, BODY), Says::Status(410, BODY), Says::Status(429, BODY), Says::Status(500, BODY), Says::Status(503, BODY), Says::Lost, Says::Large] {
            let status = match says {
                Says::Status(code, _) => code,
                _ => 0,
            };
            let large = matches!(says, Says::Large);
            let (answer, net) = asked(kind, url, "77", says);
            let error = answer.unwrap_err();
            assert_eq!((net.requests.lock().unwrap().len(), *net.waits.lock().unwrap()), (1, 0), "{kind} {status}: one request, no wait for another");
            assert!(!format!("{error} {error:?}").contains(BODY), "{kind} {status}: {error:?}");
            assert_eq!(matches!(error, ForgeError::NoLog), status == 404 || status == 410, "{kind} {status}: {error:?}");
            assert_eq!(matches!(error, ForgeError::TooLarge), large, "{kind} {status}: {error:?}");
        }
    }
}

#[test]
fn frg_234_an_answer_longer_than_the_end_that_was_asked_for_is_refused() {
    struct Ignores;
    impl Net for Ignores {
        fn http(&self, request: &HttpRequest) -> Result<HttpResponse, RpcError> {
            // a host that did not honour `tail_bytes`: the whole body
            let whole = HttpRequest { tail_bytes: None, ..request.clone() };
            Ok(fake_logs::response(&whole, 200, &vec![b'x'; 70_000]))
        }
        fn notify(&self, _method: &str, _params: Value) {}
        fn wait(&self, _duration: Duration) {}
    }
    let account = AccountConfig::from_record(ACCOUNT, &record("https://github.com", "github")).unwrap();
    let client = Client::new(Arc::new(ManualClock::new(START_MS)));
    let p = ForgeJobLogParams { account: ACCOUNT.into(), repo: "o/n".into(), job: "77".into() };
    let answer = backend_for(account.kind).unwrap().job_log(&Cx { net: &Ignores, client: &client, account: &account }, &p);
    assert_eq!(answer.unwrap_err(), ForgeError::TooLarge);
}

#[test]
fn frg_234_a_job_number_that_is_not_a_number_is_refused_before_any_request() {
    for (kind, url, _) in FORGES {
        for job in ["", "1/../2", "12a", "-1", "123456789012345678901"] {
            let (answer, net) = asked(kind, url, job, Says::Status(200, "x"));
            assert!(answer.is_err(), "{kind} {job:?}");
            assert!(net.requests.lock().unwrap().is_empty(), "{kind} {job:?}");
        }
    }
}

#[test]
fn frg_234_the_engine_keeps_no_log_so_each_click_is_one_request_and_the_hello_asks_for_the_feature() {
    let r = rig();
    let p = ForgeJobLogParams { account: ACCOUNT.into(), repo: crate::fake_server::REPO.into(), job: fake_logs::SHORT.into() };
    let first = r.engine.job_log(&r.net, &p).unwrap();
    assert_eq!(r.engine.job_log(&r.net, &p).unwrap(), first);
    assert_eq!(r.fake.count(), 2, "nothing is answered from a cache");
    assert!(crate::server::hello().features.iter().any(|f| f == shale_source_protocol::feature::HTTP_TAIL));
}
