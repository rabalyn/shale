//! Requests whose headers go to their own address alone, with an answer or a body that may be a file (SEC-105): the batch API
//! and the objects of Git LFS. A file is never held in memory.

use super::*;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The most of an answer that is held in memory.
const MAX_ANSWER: u64 = 4 << 20;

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

    pub(super) fn args(&self, curl: &mut Command) -> Result<(), String> {
        for (flag, path) in [("--cacert", &self.ca_info), ("--capath", &self.ca_path), ("--key", &self.key)] {
            if let Some(path) = path {
                curl.arg(flag).arg(path);
            }
        }
        if let Some(path) = &self.cert {
            let text = path.to_str().ok_or("the name of the client certificate is not text")?;
            curl.arg("--cert").arg(cert_argument(text, cfg!(windows)));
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
        // an error answer is a few lines of text even where the file asked for is smaller
        Payload::Get { to, max } => ("GET", "", None, Some(to), max.max(64 << 10)),
        Payload::Put { from } => ("PUT", "", Some(Upload::Stream { path: from }), None, MAX_ANSWER),
    };
    let lines: Vec<&str> = headers.iter().map(String::as_str).collect();
    let signed = lines.iter().any(|l| l.split_once(':').is_some_and(|(name, _)| name.trim().eq_ignore_ascii_case("authorization")));
    let nobody = Account { url: String::new(), username: String::new(), password: crate::secret::Secret::default() };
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
        let mut curl = Command::new("curl");
        all().args(&mut curl).unwrap();
        let args: Vec<String> = curl.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        let at = |n: &str| PathBuf::from("certs").join(n).display().to_string();
        let cert = cert_argument(&at("client.pem"), cfg!(windows));
        assert_eq!(args, ["--cacert".to_string(), at("ca.pem"), "--capath".to_string(), at("dir"), "--key".to_string(), at("client.key"), "--cert".to_string(), cert]);
        assert_eq!(all().reads().count(), 4);
        assert!(Tls::default().reads().next().is_none());
        assert_eq!(cert_argument(r"/a:b\c", false), r"/a\:b\\c");
        assert_eq!(cert_argument(r"C:\a:b", true), r"C:\\a\:b");
    }
}
