//! What git's configuration says about the LFS server that Shale's own transfer honours (SEC-105): the certificate files of
//! the person and the system, `http.extraheader`, and that certificates are always checked.

use super::batch;
use super::*;
use crate::http_curl::Tls;

/// Said when a certificate did not pass and the person or the repository switched the check off.
const UNCHECKED: &str = "Shale does not use a Git LFS server with an unchecked certificate, although the check is switched off (http.sslVerify or GIT_SSL_NO_VERIFY). Name the server's certificate, or its authority, in http.sslCAInfo of your own git configuration";

/// An address that no section of a configuration names, so that only the settings for every server match it.
const UNSCOPED: &str = "https://unscoped.invalid/";

/// The certificate files of the server at `base`: the authority from the variables of git, else from the configuration of
/// the person and then of the system, the client certificate and key from those two alone, and the authority for any other
/// host. The repository's is never read: it could name any file of this computer.
pub(super) fn certificates(git: &Git, vault: &Path, base: &str) -> Result<Tls, String> {
    let variable = |name: &str| git.env_value(name).filter(|v| !v.is_empty()).map(|v| (PathBuf::from(v), name.to_string()));
    let authority = |name: &str, key: &str, address: &str| variable(name).or_else(|| own_path(git, vault, key, address));
    let ca_info = authority("GIT_SSL_CAINFO", "http.sslCAInfo", base);
    let ca_path = authority("GIT_SSL_CAPATH", "http.sslCAPath", base);
    let ca_info_elsewhere = readable(authority("GIT_SSL_CAINFO", "http.sslCAInfo", UNSCOPED), false)?;
    let ca_path_elsewhere = readable(authority("GIT_SSL_CAPATH", "http.sslCAPath", UNSCOPED), true)?;
    let cert = own_path(git, vault, "http.sslCert", base);
    let key = own_path(git, vault, "http.sslKey", base);
    Ok(Tls { ca_info: readable(ca_info, false)?, ca_path: readable(ca_path, true)?, cert: readable(cert, false)?, key: readable(key, false)?, ca_info_elsewhere, ca_path_elsewhere })
}

/// The path that `key` names for `base` in the person's or else the system's configuration, with the setting's name.
fn own_path(git: &Git, vault: &Path, key: &str, base: &str) -> Option<(PathBuf, String)> {
    let skip_system = git.env_value("GIT_CONFIG_NOSYSTEM").is_some_and(|v| !["", "0", "false", "no", "off"].iter().any(|no| v.eq_ignore_ascii_case(no)));
    let scopes = if skip_system { &["--global"][..] } else { &["--global", "--system"][..] };
    scopes.iter().find_map(|scope| {
        let out = git.run(vault, args!["config", scope, "--includes", "--type=path", "--get-urlmatch", key, base]).ok().filter(|o| o.ok)?;
        let value = out.text();
        (!value.is_empty()).then(|| (PathBuf::from(value), key.to_string()))
    })
}

/// The named file (or folder) can be read; a relative one would be read from the vault, so it is refused.
fn readable(named: Option<(PathBuf, String)>, folder: bool) -> Result<Option<PathBuf>, String> {
    let Some((path, setting)) = named else { return Ok(None) };
    let cannot = |why: &str| format!("Shale cannot read “{}”, which {setting} names for the Git LFS server ({why})", path.display());
    if !path.is_absolute() {
        return Err(cannot("it is not an absolute path"));
    }
    let opened = if folder { std::fs::read_dir(&path).map(drop) } else { crate::fsutil::open_read(&path).map(drop) };
    opened.map_err(|e| cannot(&e.to_string()))?;
    Ok(Some(path))
}

/// The headers of `http.extraheader` for `base`, of any configuration (the repository's is behind the question about trust):
/// every value for all servers, and the one that matches `base`. As in git, an empty value drops those before it.
pub(super) fn extra_headers(git: &Git, vault: &Path, base: &str) -> Result<Vec<String>, String> {
    let all = git.run(vault, args!["config", "--null", "--get-all", "http.extraheader"])?;
    let matched = git.run(vault, args!["config", "--get-urlmatch", "http.extraheader", base])?;
    let mut lines: Vec<String> = Vec::new();
    if all.ok {
        for value in String::from_utf8_lossy(&all.stdout).split_terminator('\0') {
            match value.trim() {
                "" => lines.clear(),
                line => lines.push(line.to_string()),
            }
        }
    }
    if matched.ok {
        let line = matched.text();
        if line.is_empty() {
            lines.clear();
        } else if !lines.contains(&line) {
            lines.push(line);
        }
    }
    let mut headers = Vec::new();
    for (at, line) in lines.iter().enumerate() {
        if !lines[..at].contains(line) {
            headers.extend(header_lines(line)?);
        }
    }
    Ok(headers)
}

/// The line of a setting as a header, under the checks of the headers of a server's answer; a connection header is left out.
fn header_lines(line: &str) -> Result<Vec<String>, String> {
    let bad = || "the setting http.extraheader is not a header that Shale sends, so no Git LFS file was moved".to_string();
    let (name, value) = line.split_once(':').ok_or_else(bad)?;
    let mut map = serde_json::Map::new();
    map.insert(name.to_string(), serde_json::Value::String(value.trim().to_string()));
    batch::headers(Some(&serde_json::Value::Object(map))).map_err(|_| bad())
}

/// Add the lines of `extra` whose header is not among `headers` already; two lines of `extra` of one name are both added.
pub(super) fn add_missing(headers: &mut Vec<String>, extra: &[String]) {
    let name = |line: &str| line.split(':').next().unwrap_or("").trim().to_ascii_lowercase();
    let had = headers.len();
    for line in extra {
        if !headers[..had].iter().any(|h| name(h) == name(line)) {
            headers.push(line.clone());
        }
    }
}

/// Whether the check of certificates is switched off for `base`. Shale does not follow it; it changes only what is said.
pub(super) fn check_off(git: &Git, vault: &Path, base: &str) -> bool {
    git.env_value("GIT_SSL_NO_VERIFY").is_some() || git.run(vault, args!["config", "--type=bool", "--get-urlmatch", "http.sslVerify", base]).is_ok_and(|o| o.ok && o.text() == "false")
}

/// `error`, or the words about the check when it was curl's refusal of a certificate (exit 60) and the check is switched off.
pub(super) fn certificate_words(error: String, unchecked: bool) -> String {
    if unchecked && error.contains("(curl error 60)") {
        format!("{UNCHECKED}: {error}")
    } else {
        error
    }
}
