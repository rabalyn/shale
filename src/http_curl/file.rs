//! Requests whose headers go to their own address alone, with an answer or a body that may be a file (SEC-105): the batch API
//! and the objects of Git LFS. A file is never held in memory.

use super::*;
use crate::sandbox::curl::{Discard, REVOCATION};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The most of an answer that is held in memory.
const MAX_ANSWER: u64 = 4 << 20;

/// The most bytes a download may bring for a file of `max` bytes: an error answer is a few lines of text even where the
/// file asked for is smaller.
fn answer_cap(max: u64) -> u64 {
    max.max(64 << 10)
}

/// Whether the header lines sign in themselves.
fn signed(lines: &[&str]) -> bool {
    lines.iter().any(|l| l.split_once(':').is_some_and(|(name, _)| name.trim().eq_ignore_ascii_case("authorization")))
}

/// The account of a request that gets no login.
fn nobody() -> Account {
    Account { url: String::new(), username: String::new(), password: crate::secret::Secret::default() }
}

/// The certificate files of the requests to one server (SEC-105): arguments of curl, never text of its configuration.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Tls {
    pub ca_info: Option<PathBuf>,
    pub ca_path: Option<PathBuf>,
    pub cert: Option<PathBuf>,
    pub key: Option<PathBuf>,
    /// The authority for any other host: what is set for every server, not for this one.
    pub ca_info_elsewhere: Option<PathBuf>,
    pub ca_path_elsewhere: Option<PathBuf>,
}

impl Tls {
    /// What one hop gets. The server's own host and port: all of its files. Another host: the authority that is set for every
    /// server (a proxy that signs TLS anew), never one set for this server alone, and no client certificate or key.
    pub(crate) fn for_hop(&self, own: bool) -> Tls {
        if own {
            self.clone()
        } else {
            Tls { ca_info: self.ca_info_elsewhere.clone(), ca_path: self.ca_path_elsewhere.clone(), ..Tls::default() }
        }
    }

    /// The files curl's sandbox must let it read.
    pub(super) fn reads(&self) -> impl Iterator<Item = &Path> {
        [&self.ca_info, &self.ca_path, &self.cert, &self.key].into_iter().filter_map(|p| p.as_deref())
    }

    pub(super) fn args(&self, curl: &mut Vec<OsString>) -> Result<(), String> {
        for (flag, path) in [("--cacert", &self.ca_info), ("--capath", &self.ca_path), ("--key", &self.key)] {
            if let Some(path) = path {
                curl.extend([flag.into(), path.into()]);
            }
        }
        if let Some(path) = &self.cert {
            let text = path.to_str().ok_or("the name of the client certificate is not text")?;
            curl.extend(["--cert".into(), cert_argument(text, cfg!(windows)).into()]);
        }
        Ok(())
    }
}

/// `--cert` takes `file:password`, so a `:` or `\` of the name is escaped; the colon after a drive letter is curl's own to read.
fn cert_argument(path: &str, windows: bool) -> String {
    let drive = windows && path.len() > 2 && path.as_bytes()[0].is_ascii_alphabetic() && path.as_bytes()[1] == b':';
    let mut out = String::with_capacity(path.len());
    for (at, c) in path.char_indices() {
        if c == '\\' || (c == ':' && !(drive && at == 1)) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// What a request of [`request_scoped`] carries.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Payload<'a> {
    /// `POST` of this JSON text; the answer comes in memory
    Json(&'a str),
    /// `GET` whose answer goes into the new file `to`, at most `max` bytes
    Get { to: &'a Path, max: u64 },
    /// `PUT` of the file `from`, as it is
    Put { from: &'a Path },
}

/// One request through the redirect core with `headers` that are for the address `url` alone: a request that a redirect sends
/// elsewhere carries none of them, and a redirect that would change the method is an error. The login of `acct` goes to the grant's own server only, and not where `headers` already
/// hold an `Authorization`.
pub(crate) fn request_scoped(url: &str, headers: &[String], acct: &Account, payload: Payload, grant: &Grant, tls: &Tls) -> Result<BytesResponse, HttpError> {
    let first = check_url(url)?;
    let (method, body, upload, sink, max_bytes) = match payload {
        Payload::Json(text) => ("POST", text, None, None, MAX_ANSWER),
        Payload::Get { to, max } => ("GET", "", None, Some(to), answer_cap(max)),
        Payload::Put { from } => ("PUT", "", Some(Upload::Stream { path: from }), None, MAX_ANSWER),
    };
    let lines: Vec<&str> = headers.iter().map(String::as_str).collect();
    let signed = signed(&lines);
    let nobody = nobody();
    let mut send = |hop: &http_redirect::Hop| -> Result<http_redirect::Sent, HttpError> {
        // a 303 turns an upload or a confirmation into a GET, whose 200 would pass for "done"
        if hop.method != method {
            return Err(HttpError::Plain("the server turned the request into another one by a redirect, so it was not made".to_string()));
        }
        let same = check_url(hop.url).is_ok_and(|o| o == first);
        let sent: &[&str] = if same { &lines } else { &[] };
        let login = if hop.credentials && !(same && signed) { acct } else { &nobody };
        let own = check_url(hop.url).is_ok_and(|o| grant.is_own(&o.host, o.port));
        Ok(request_hop_to(hop, sent, login, max_bytes, None, sink, &tls.for_hop(own))?)
    };
    let plan = http_redirect::Plan { method, url, body, upload, grant, follow: true };
    http_redirect::follow(&plan, &http_redirect::SYSTEM, &mut send).map(|(r, _)| r)
}

// ---------------------------------------------------------------- many requests by one run

/// What begins each result line of a grouped run.
pub(crate) const RESULT_MARK: &str = "__SHALE__";

/// One request of [`request_group`]: its address, its headers and what it carries.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Member<'a> {
    pub url: &'a str,
    pub headers: &'a [String],
    /// the same kind for every request of the run
    pub payload: Payload<'a>,
    /// the size of the file, or of the body of a [`Payload::Json`]
    pub size: u64,
}

/// What the result lines of a grouped run say: which requests are done, and the bytes moved for the connection log.
pub(crate) struct Tally {
    pub done: Vec<bool>,
    pub sent: u64,
    pub received: u64,
}

#[cfg(test)]
thread_local! {
    /// Tests only: the grouped runs of curl started on this thread.
    pub(crate) static GROUP_RUNS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Make the requests of `members`, which are all of one scheme, host and port and one kind (downloads, uploads or
/// confirmations), by one confined curl with one broker (SYNC-250, SEC-105). The grant and the address rules are applied to
/// that server as to a first hop, before curl starts. No redirect is followed and nothing is asked again: `read` says from
/// curl's output which requests are done, and every other one is for the caller to request on its own. The exit status of the whole run decides nothing.
pub(crate) fn request_group(members: &[Member], acct: &Account, grant: &Grant, tls: &Tls, read: &dyn Fn(&[u8]) -> Tally) -> Result<Vec<bool>, HttpError> {
    let first = members.first().ok_or("there is no file to move")?;
    let origin = check_url(first.url)?;
    let kind = std::mem::discriminant(&first.payload);
    // an upload and a confirmation send a body, which goes only where data may go
    let sends = !matches!(first.payload, Payload::Get { .. });
    if members.iter().any(|m| !check_url(m.url).is_ok_and(|o| o == origin) || std::mem::discriminant(&m.payload) != kind) {
        return Err("the files of one run are not for one server".into());
    }
    let who = grant.key().map_or_else(|| grant.connector(), str::to_string);
    let own = http_redirect::admit(grant, &who, &origin, sends)?;
    let pin = http_redirect::admitted_pin(grant, &who, &origin, own, &http_redirect::SYSTEM)?;
    let discard = Discard::new()?;
    let (mut curl, cfg) = group_command(members, pin.target, own, acct, tls, &discard)?;
    #[cfg(test)]
    GROUP_RUNS.with(|n| n.set(n.get() + 1));
    let started = std::time::Instant::now();
    let run = run_curl(&mut curl, cfg.as_bytes(), MAX_ANSWER, None);
    let tally = match &run {
        Ok((out, _)) => read(&out.stdout),
        Err(_) => Tally { done: vec![false; members.len()], sent: 0, received: 0 },
    };
    http_redirect::log_group(&who, &origin, tally.sent, tally.received, started, tally.done.iter().all(|d| *d));
    run?;
    Ok(tally.done)
}

/// The confined curl of a grouped run and its configuration. It may read the certificates and the files it sends, named one
/// by one, and write only in the folder of the files it receives. A server that is not the account's `own` gets no login and
/// only the certificate files of any host.
fn group_command(members: &[Member], target: crate::sandbox::Target, own: bool, acct: &Account, tls: &Tls, discard: &Discard) -> Result<(std::process::Command, Zeroizing<String>), String> {
    let nobody = nobody();
    let acct = if own { acct } else { &nobody };
    let tls = &tls.for_hop(own);
    let test_ca = test_ca();
    let mut reads: Vec<&Path> = test_ca.iter().map(PathBuf::as_path).chain(tls.reads()).collect();
    let (mut folder, mut largest, mut sum, mut confirms) = (None, 0, 0u64, false);
    for m in members {
        match m.payload {
            Payload::Get { to, max } => (folder, largest) = (to.parent(), answer_cap(max).max(largest)),
            Payload::Put { from } => reads.push(from),
            Payload::Json(_) => confirms = true,
        }
        if !matches!(m.payload, Payload::Get { .. }) {
            (folder, largest) = (discard.folder(), MAX_ANSWER);
        }
        sum = sum.saturating_add(m.size);
    }
    let url = members.first().map_or("", |m| m.url);
    // files have no time limit of their own; confirmations have the one of a single request each, a few at a time
    let turns = members.len().div_ceil(crate::netlimits::MAX_CONNECTIONS) as u64;
    let seconds = if confirms { ANSWER_TIME.parse::<u64>().unwrap_or(30) * (turns + 1) } else { 86400 };
    let fetch = crate::sandbox::curl::Fetch { url, output_dir: folder, timeout: std::time::Duration::from_secs(seconds), max_bytes: folder.map(|_| largest), read_also: &reads };
    let (mut curl, endpoint) = crate::sandbox::curl::confined_curl(&fetch, target, "curl", budget_for(sum))?;
    // these alone are for the whole run; `next` resets every other option
    curl.args(["-q", "-sS", "--parallel", "--parallel-max", &crate::netlimits::MAX_CONNECTIONS.to_string(), "-K", "-"]);
    // the configuration holds the login and the headers: sized ahead so that it is never reallocated, zeroed when dropped (SEC-017)
    let body = |m: &Member| if let Payload::Json(text) = m.payload { text.len() } else { 0 };
    let room = members.iter().map(|m| (16 << 10) + body(m) + m.url.len() + m.headers.iter().map(|h| h.len() + 16).sum::<usize>() + acct.username.len() + acct.password.len()).sum::<usize>();
    let mut cfg = Zeroizing::new(String::with_capacity(2 * room));
    for (n, m) in members.iter().enumerate() {
        if n > 0 {
            cfg.push_str("next\n");
        }
        push_member(&mut cfg, n, m, acct, &endpoint, tls, discard)?;
    }
    Ok((curl, cfg))
}

/// The group of one request in the configuration: every option of a single run, its own headers, login and body, its
/// result line and its address.
fn push_member(cfg: &mut String, n: usize, m: &Member, acct: &Account, endpoint: &Path, tls: &Tls, discard: &Discard) -> Result<(), String> {
    let (method, max_time, cap, body) = match m.payload {
        Payload::Get { max, .. } => ("GET", "86400", answer_cap(max), ""),
        Payload::Put { .. } => ("PUT", "86400", MAX_ANSWER, ""),
        // the body is Shale's own JSON; one that began with `@` would name a file for curl to read
        Payload::Json(text) if text.starts_with('{') && text.len() <= CONFIG_BODY_MAX => ("POST", ANSWER_TIME, MAX_ANSWER, text),
        Payload::Json(_) => return Err("this body cannot go with others".into()),
    };
    let lines: Vec<&str> = m.headers.iter().map(String::as_str).collect();
    let nobody = nobody();
    let login = if signed(&lines) { &nobody } else { acct };
    check_hop(method, body, &lines, login)?;
    let mut args = transfer_args(max_time, cap, method, m.url, endpoint, tls)?;
    match m.payload {
        Payload::Get { to, .. } => args.extend(["-o".into(), to.into()]),
        Payload::Put { from } => args.extend(["-T".into(), from.into()]),
        Payload::Json(_) => {}
    }
    // the answer to an upload or a confirmation is thrown away: never to standard output, where a server could write result lines of its own
    if !matches!(m.payload, Payload::Get { .. }) {
        args.extend(discard.args(n));
    }
    if !matches!(m.payload, Payload::Json(_)) {
        args.extend(stall_args().map(OsString::from));
    }
    push_options(cfg, &args)?;
    push_user(cfg, login);
    push_payload(cfg, body, None, None);
    push_headers(cfg, &lines);
    cfg.push_str("write-out = ");
    // the number is written by Shale and again by curl (`urlnum`): a line counts only where both agree
    quote_into(cfg, &["\n", RESULT_MARK, &n.to_string(), " %{urlnum} %{http_code} %{exitcode} %{size_download} %{size_upload}\n"]);
    cfg.push_str("\nurl = ");
    quote_into(cfg, &[m.url]);
    cfg.push('\n');
    Ok(())
}

/// The arguments of [`transfer_args`] and of the files as lines of curl's configuration, each value quoted. `-g`,
/// `--out-null` and [`REVOCATION`] are the options without a value.
fn push_options(cfg: &mut String, args: &[OsString]) -> Result<(), String> {
    let text = |a: &'_ OsString| a.to_str().map(str::to_string).ok_or_else(|| "the name of a file is not text".to_string());
    let mut args = args.iter();
    while let Some(flag) = args.next() {
        let flag = text(flag)?;
        cfg.push_str(&flag);
        if !matches!(flag.as_str(), "-g" | "--out-null") && !REVOCATION.contains(&flag.as_str()) {
            let value = text(args.next().ok_or("an option of curl has no value")?)?;
            cfg.push(' ');
            quote_into(cfg, &[&value]);
        }
        cfg.push('\n');
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> Tls {
        let named = |n: &str| Some(PathBuf::from("certs").join(n));
        Tls { ca_info: named("ca.pem"), ca_path: named("dir"), cert: named("client.pem"), key: named("client.key"), ca_info_elsewhere: named("proxy.pem"), ca_path_elsewhere: named("proxy-dir") }
    }

    // spec: SEC-105
    #[test]
    fn sec_105_the_client_certificate_and_key_go_to_the_own_server_alone() {
        assert_eq!(all().for_hop(true), all());
        let other = all().for_hop(false);
        assert_eq!(other, Tls { ca_info: all().ca_info_elsewhere, ca_path: all().ca_path_elsewhere, ..Tls::default() });
    }

    // spec: SEC-105
    #[test]
    fn sec_105_curl_gets_the_certificate_files_as_arguments_and_reads_them() {
        let mut curl = Vec::new();
        all().args(&mut curl).unwrap();
        let args: Vec<String> = curl.iter().map(|a| a.to_string_lossy().into_owned()).collect();
        let at = |n: &str| PathBuf::from("certs").join(n).display().to_string();
        let cert = cert_argument(&at("client.pem"), cfg!(windows));
        assert_eq!(args, ["--cacert".to_string(), at("ca.pem"), "--capath".to_string(), at("dir"), "--key".to_string(), at("client.key"), "--cert".to_string(), cert]);
        assert_eq!(all().reads().count(), 4);
        assert!(Tls::default().reads().next().is_none());
        assert_eq!(cert_argument(r"/a:b\c", false), r"/a\:b\\c");
        assert_eq!(cert_argument(r"C:\a:b", true), r"C:\\a\:b");
    }

    /// The options of the single run of `file`, as lines of a configuration; what is not an option of the transfer is left out.
    fn single_lines(url: &str, method: &str, max_time: &str, cap: u64, file: FileIo, tls: &Tls) -> Vec<String> {
        let curl = curl_command(max_time, cap, method, url, crate::sandbox::Target::Loopback, file, tls).unwrap();
        let mut args = curl.get_args().map(OsString::from).skip_while(|a| a != "-q").skip(1);
        let mut kept = Vec::new();
        while let Some(flag) = args.next() {
            match flag.to_str().unwrap() {
                // global, or the answer on standard output
                "-sS" | "-i" => {}
                // the write-out, the configuration and the headers of the answer: a group has its own
                "-w" | "-K" | "-D" => drop(args.next()),
                a if a == url => {}
                a if a == "-g" || REVOCATION.contains(&a) => kept.push(flag),
                _ => kept.extend([flag, args.next().unwrap()]),
            }
        }
        let mut cfg = String::new();
        push_options(&mut cfg, &kept).unwrap();
        cfg.lines().map(str::to_string).collect()
    }

    // spec: SEC-105, SYNC-250
    #[test]
    fn sec_105_every_group_of_a_grouped_run_has_every_option_of_the_single_run() {
        if !crate::test_net::curl_usable() {
            return;
        }
        let dir = test_dir::TestDir::new("curl-groups");
        let (a, b) = (dir.join("a"), dir.join("b"));
        std::fs::write(&a, "x").unwrap();
        std::fs::write(&b, "y").unwrap();
        for name in ["ca.pem", "c.pem", "c.key"] {
            std::fs::write(dir.join(name), "x").unwrap();
        }
        std::fs::create_dir(dir.join("cas")).unwrap();
        let tls = Tls { ca_info: Some(dir.join("ca.pem")), ca_path: Some(dir.join("cas")), cert: Some(dir.join("c.pem")), key: Some(dir.join("c.key")), ..Tls::default() };
        let discard = Discard::new().unwrap();
        let urls = ["http://127.0.0.1:1/a", "http://127.0.0.1:1/b"];
        let (get, put, confirm) = (Payload::Get { to: &a, max: 100_000 }, Payload::Put { from: &a }, Payload::Json(r#"{"oid":"a"}"#));
        for (first, second) in [(get, Payload::Get { to: &b, max: 200_000 }), (put, Payload::Put { from: &b }), (confirm, Payload::Json(r#"{"oid":"b"}"#))] {
            let members = [Member { url: urls[0], headers: &[], payload: first, size: 1 }, Member { url: urls[1], headers: &[], payload: second, size: 1 }];
            let acct = Account { url: String::new(), username: "ada".into(), password: crate::secret::Secret::new("pw") };
            let (_curl, stranger) = group_command(&members, crate::sandbox::Target::Loopback, false, &acct, &tls, &discard).unwrap();
            assert!(!["user = ", "--key ", "--cert ", "c.pem", "c.key"].iter().any(|s| stranger.contains(s)), "{}", stranger.as_str());
            let (_curl, cfg) = group_command(&members, crate::sandbox::Target::Loopback, true, &acct, &tls, &discard).unwrap();
            assert_eq!(cfg.matches("user = \"ada:pw\"").count(), 2);
            // a file that brings its own login is not given the account's
            let ticket = ["Authorization: Token own".to_string()];
            let own = [Member { url: urls[0], headers: &ticket, payload: first, size: 1 }, Member { url: urls[1], headers: &[], payload: second, size: 1 }];
            let (_curl, mixed) = group_command(&own, crate::sandbox::Target::Loopback, true, &acct, &tls, &discard).unwrap();
            let logins: Vec<bool> = mixed.split("next\n").map(|group| group.contains("user = ")).collect();
            assert_eq!(logins, [false, true]);
            let groups: Vec<&str> = cfg.split("next\n").collect();
            assert_eq!(groups.len(), 2, "{}", cfg.as_str());
            for (group, m) in groups.iter().zip(&members) {
                let lines = match m.payload {
                    Payload::Get { to, max } => single_lines(m.url, "GET", "86400", answer_cap(max), FileIo::Sink { to, max: answer_cap(max) }, &tls),
                    Payload::Put { from } => single_lines(m.url, "PUT", "86400", MAX_ANSWER, FileIo::Send(from), &tls),
                    Payload::Json(text) => {
                        let mut body = String::new();
                        push_payload(&mut body, text, None, None);
                        assert!(group.lines().any(|l| l == body.trim_end()) && !group.contains("--speed-"), "{group}");
                        single_lines(m.url, "POST", "30", MAX_ANSWER, FileIo::No, &tls)
                    }
                };
                assert!(lines.len() > 12, "{lines:?}");
                for line in lines {
                    // each run has its own broker
                    let found = group.lines().any(|l| l == line || (line.starts_with("--proxy ") && l.starts_with("--proxy \"socks5h://localhost/")));
                    assert!(found, "a group lacks `{line}`:\n{group}");
                }
            }
            let mut nowhere = String::new();
            push_options(&mut nowhere, &discard.args(0)).unwrap();
            assert_eq!(groups[0].contains(&nowhere), !matches!(first, Payload::Get { .. }), "{}", groups[0]);
        }
        // curl reads the file that a body names after `@`
        let named = format!("@{}", a.display());
        let members = [Member { url: urls[0], headers: &[], payload: Payload::Json(&named), size: 1 }];
        assert!(group_command(&members, crate::sandbox::Target::Loopback, true, &nobody(), &tls, &discard).is_err());
    }
}
