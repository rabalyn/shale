//! The settings of a transfer (SYNC-253): a local git in the vault says what counts there, and only what the way to the server needs
//! goes on, in the environment of the run. So an `includeIf "gitdir:"` holds as in the vault, and nothing is counted twice.

use super::super::{Git, REMOTE};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// Every `(key, value)` of the vault's git configuration that counts, in git's order. A key without a value is a yes.
fn effective(git: &Git, vault: &Path) -> Result<Vec<(String, String)>, String> {
    let out = git.ok(vault, args!["config", "--list", "-z"])?;
    let entries = out.stdout.split(|b| *b == 0).filter(|e| !e.is_empty());
    Ok(entries.filter_map(|e| std::str::from_utf8(e).ok()).map(|e| e.split_once('\n').map_or_else(|| (e.to_string(), "true".to_string()), |(k, v)| (k.to_string(), v.to_string()))).collect())
}

/// Whether the setting `key` (its section and its last part in lower case, as git lists them) goes with a transfer.
fn goes_along(key: &str) -> bool {
    let (section, name) = (key.split('.').next().unwrap_or(""), key.rsplit('.').next().unwrap_or(""));
    match section {
        // the connection broker is the only way out, and it has the system's proxy: a proxy of git's own would lead past it (SEC-071)
        "http" => !name.starts_with("proxy") && name != "curloptresolve",
        "credential" => matches!(name, "username" | "usehttppath"),
        "ssh" => name == "variant",
        "protocol" => key == "protocol.version",
        // the last two make a partial clone, which leaves out what the server keeps for it
        "remote" => key.strip_prefix("remote.").and_then(|k| k.strip_prefix(REMOTE)).is_some_and(|k| matches!(k, ".fetch" | ".promisor" | ".partialclonefilter")),
        _ => false,
    }
}

/// The settings of the vault that go with a transfer.
pub(super) fn of(git: &Git, vault: &Path) -> Result<Vec<(String, String)>, String> {
    Ok(effective(git, vault)?.into_iter().filter(|(k, _)| goes_along(k)).collect())
}

/// A git configuration with the `safe.directory` values of the person and of the system, `None` without one. The other half of git that a run
/// starts for a remote in a folder reads them from a file only, never from the environment. A value of the vault's own configuration does not
/// count, as for git: the vault's files are not the person's word.
pub(super) fn trusted_folders(git: &Git, vault: &Path) -> Result<Option<String>, String> {
    // git ends with an error when there is no value
    let out = git.run(vault, args!["config", "--show-scope", "-z", "--get-all", "safe.directory"])?;
    let words: Vec<&str> = out.stdout.split(|b| *b == 0).map(|w| std::str::from_utf8(w).unwrap_or_default()).collect();
    let (pairs, _) = words.as_chunks::<2>();
    let quoted = |v: &str| v.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n");
    let lines: String = pairs.iter().filter(|[scope, _]| matches!(*scope, "system" | "global")).map(|[_, v]| format!("\tdirectory = \"{}\"\n", quoted(v))).collect();
    Ok((!lines.is_empty()).then(|| format!("[safe]\n{lines}")))
}

/// Whether the vault is a partial clone of its remote.
pub(super) fn is_partial(settings: &[(String, String)]) -> bool {
    settings.iter().rev().find(|(k, _)| *k == format!("remote.{REMOTE}.promisor")).is_some_and(|(_, v)| matches!(v.to_ascii_lowercase().as_str(), "true" | "yes" | "on" | "1"))
}

/// The certificate files and folders that `settings` name; `~/` is the home, as for git.
pub(super) fn tls_files(git: &Git, settings: &[(String, String)]) -> Vec<PathBuf> {
    let home = ["HOME", "USERPROFILE"].iter().find_map(|n| git.env_value(n)).map(PathBuf::from);
    let named = settings.iter().filter(|(k, _)| k.starts_with("http.") && matches!(k.rsplit('.').next(), Some("sslcainfo" | "sslcapath" | "sslcert" | "sslkey")));
    let path = |value: &str| match value.strip_prefix("~/") {
        Some(rest) => home.as_ref().map(|h| h.join(rest)),
        None => Some(PathBuf::from(value)),
    };
    named.filter_map(|(_, v)| path(v)).filter(|p| p.is_absolute()).collect()
}

/// `git` for the run in the transfer repository: no configuration of the system's or the person's is read, and what counts is in the
/// environment, or in the file `own` that Shale wrote. The address is the one git worked out, so no `insteadOf` is needed, or taken along.
pub(super) fn hand_over(git: &Git, mut settings: Vec<(String, String)>, address: &str, temp: &Path, own: Option<&Path>) -> Git {
    let fixed = [
        (format!("remote.{REMOTE}.url"), address),
        (format!("remote.{REMOTE}.followRemoteHEAD"), "never"),
        // what arrives stays one pack, which the vault's git reads as a whole
        ("transfer.unpackLimit".to_string(), "1"),
        ("gc.auto".to_string(), "0"),
        ("maintenance.auto".to_string(), "false"),
    ];
    settings.extend(fixed.into_iter().map(|(k, v)| (k, v.to_string())));
    let mut out = git.clone();
    out.env.retain(|(k, _)| !k.to_string_lossy().starts_with("GIT_CONFIG"));
    let null = if cfg!(windows) { "NUL" } else { "/dev/null" };
    let mut set = |k: String, v: &OsStr| out.env.push((k.into(), OsString::from(v)));
    set("GIT_CONFIG_GLOBAL".into(), own.map_or(OsStr::new(null), Path::as_os_str));
    set("GIT_CONFIG_SYSTEM".into(), OsStr::new(null));
    set("GIT_CONFIG_NOSYSTEM".into(), OsStr::new("1"));
    set("GIT_CONFIG_COUNT".into(), OsStr::new(&settings.len().to_string()));
    for (n, (key, value)) in settings.iter().enumerate() {
        set(format!("GIT_CONFIG_KEY_{n}"), OsStr::new(key));
        set(format!("GIT_CONFIG_VALUE_{n}"), OsStr::new(value));
    }
    set("TMPDIR".into(), temp.as_os_str());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: SYNC-253
    #[test]
    fn sync_253_only_what_the_way_to_the_server_needs_goes_along() {
        for yes in ["http.sslcainfo", "http.https://a.example/x.y.extraheader", "http.extraheader", "credential.https://a.example.username", "credential.usehttppath", "ssh.variant", "protocol.version", "remote.origin.fetch"] {
            assert!(goes_along(yes), "{yes}");
        }
        for no in [
            "http.proxy",
            "http.https://a.example.proxy",
            "http.proxyauthmethod",
            "http.curloptresolve",
            "credential.helper",
            "credential.https://a.example.helper",
            "core.sshcommand",
            "core.gitproxy",
            "core.hookspath",
            "url.x.insteadof",
            "remote.origin.url",
            "remote.origin.uploadpack",
            "remote.other.fetch",
            "alias.fetch",
            "filter.lfs.process",
            "protocol.ext.allow",
            "include.path",
        ] {
            assert!(!goes_along(no), "{no}");
        }
    }
}
