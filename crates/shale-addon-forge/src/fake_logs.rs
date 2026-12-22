//! The job logs of the pretend forges (FRG-234, EXT-418, EXT-416): what `GET .../jobs/{id}/logs` (GitHub, Gitea, Forgejo) and `.../jobs/{id}/trace` (GitLab) answer, by job
//! number, and how the pretend host keeps only the end of a body when the request asks for `tail_bytes` and says the length of the whole in `tail_of`, as the real host does.
//!
//! The jobs: [`SHORT`] a few lines with colours, [`BIG`] one made in memory of several megabytes whose last bytes are known, [`HOSTILE`] every kind of text a log must not be
//! trusted with, [`MISSING`] and [`GONE`] a log the forge does not have (404 and 410), [`OFFSITE`] a log GitHub keeps on another server (its redirect), which the person has not
//! allowed: the host's words for that. Any other number is a 404.

use base64::Engine as _;
use shale_source_protocol::framing::{RpcError, INTERNAL_ERROR};
use shale_source_protocol::{Header, HttpRequest, HttpResponse};

pub const SHORT: &str = "101";
pub const BIG: &str = "102";
pub const HOSTILE: &str = "103";
pub const MISSING: &str = "104";
pub const GONE: &str = "105";
pub const OFFSITE: &str = "106";

/// The number of lines of the big log and its last line.
pub const BIG_LINES: usize = 30_000;
pub const BIG_LAST: &str = "the very last line of the big log";

/// The words of the host when a redirect goes to a server that is not on the account's list. The signed address of the redirect is in none of them.
pub const NOT_ALLOWED: &str =
    "GitHub was sent on from api.github.com to storage.example.test, which is not on its list of servers; approve redirects to storage.example.test for GitHub in the question Shale asks (your login is not sent there)";

/// The bytes of the short log.
pub fn short() -> Vec<u8> {
    b"Set up job\n\x1b[32mBuild started\x1b[0m\ncargo test\n\x1b[31mtest failed: one thing went wrong\x1b[0m\nProcess completed with exit code 1.\n".to_vec()
}

/// The bytes of the big log: `BIG_LINES` numbered lines and [`BIG_LAST`].
pub fn big() -> Vec<u8> {
    let mut log = String::new();
    for i in 0..BIG_LINES {
        log.push_str(&format!("step {i}: compiling crate number {i} with some output text to make the line long enough\n"));
    }
    log.push_str(BIG_LAST);
    log.push('\n');
    log.into_bytes()
}

/// The bytes of the hostile log: escape sequences (also unfinished ones), a carriage return that would overwrite a line, bidi and zero-width characters, a C1 control, HTML, a
/// `[[link]]` and a `javascript:` address, which must all come out as plain text or not at all.
pub fn hostile() -> Vec<u8> {
    let mut log: Vec<u8> = Vec::new();
    log.extend_from_slice(b"plain line\r\n");
    log.extend_from_slice(b"\x1b[31mred\x1b[0m text\n");
    log.extend_from_slice(b"\x1b]0;window title\x07after the title\n");
    log.extend_from_slice(b"\x1b]8;;https://evil.example/\x1b\\a link\x1b]8;;\x1b\\\n");
    log.extend_from_slice(b"progress 10%\rprogress 100%\n");
    log.extend_from_slice("bidi \u{202E}reversed\u{200B} zero width\n".as_bytes());
    log.extend_from_slice("c1 \u{9b}31mnot red\n".as_bytes());
    log.extend_from_slice(b"<script>alert(1)</script> [[Private note]] javascript:alert(1) ![x](https://tracker.example.test/p.png)\n");
    log.extend_from_slice(b"unfinished \x1b[31");
    log
}

fn json_words(words: &str) -> Vec<u8> {
    format!("{{\"message\": \"{words}\"}}").into_bytes()
}

/// An answer of a pretend forge with `body`: the whole of it, or its end and `tail_of` when the request asks for `tail_bytes` (EXT-418).
pub fn response(req: &HttpRequest, status: u16, body: &[u8]) -> HttpResponse {
    let kept = match req.tail_bytes {
        Some(tail) => &body[body.len().saturating_sub(tail as usize)..],
        None => body,
    };
    let headers = vec![Header { name: "Content-Type".into(), value: "text/plain; charset=utf-8".into() }];
    HttpResponse { status, headers, body_base64: base64::engine::general_purpose::STANDARD.encode(kept), blob: None, large: None, tail_of: req.tail_bytes.map(|_| body.len() as u64) }
}

/// The answer of a pretend forge to the request for the log of job `job`.
pub fn reply(req: &HttpRequest, job: &str) -> Result<HttpResponse, RpcError> {
    Ok(match job {
        SHORT => response(req, 200, &short()),
        BIG => response(req, 200, &big()),
        HOSTILE => response(req, 200, &hostile()),
        GONE => response(req, 410, &json_words("Gone")),
        OFFSITE => return Err(RpcError::new(INTERNAL_ERROR, NOT_ALLOWED)),
        _ => response(req, 404, &json_words("Not Found")),
    })
}

/// The job number of the address of a log: `.../jobs/{id}/logs` or `.../jobs/{id}/trace`.
pub fn job_of(path: &str) -> Option<&str> {
    let (before, last) = path.rsplit_once('/')?;
    if last != "logs" && last != "trace" {
        return None;
    }
    let (head, id) = before.rsplit_once('/')?;
    head.ends_with("/jobs").then_some(id)
}
