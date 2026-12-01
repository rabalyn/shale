//! A look into the git directory of a repository Shale has not been told to trust (SYNC-076,
//! SEC-029). It only reads files: no git is started, so nothing in the repository can run.
//!
//! The trust question shows what it finds: the address of `origin`, the settings that make git
//! start programs or talk to other servers, and the hooks that are there.

use std::path::Path;

/// One setting of a git configuration file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Setting {
    /// Lower case.
    pub section: String,
    /// The subsection (`origin` in `[remote "origin"]`), as written.
    pub sub: Option<String>,
    /// Lower case.
    pub key: String,
    pub value: String,
}

impl Setting {
    /// `remote.origin.url`: the name git itself shows.
    pub fn name(&self) -> String {
        match &self.sub {
            Some(s) => format!("{}.{s}.{}", self.section, self.key),
            None => format!("{}.{}", self.section, self.key),
        }
    }
}

/// Read the settings out of the text of a git configuration file. A line it does not understand
/// is skipped; this is a reader for a question, not a validator.
pub fn parse_config(text: &str) -> Vec<Setting> {
    let mut out = vec![];
    let (mut section, mut sub) = (String::new(), None);
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some(head) = line.strip_prefix('[') {
            let (name, rest) = head.split_once(']').unwrap_or((head, ""));
            match name.split_once(char::is_whitespace) {
                Some((n, s)) => {
                    section = n.to_ascii_lowercase();
                    sub = Some(s.trim().trim_matches('"').to_string());
                }
                // `[section.sub]` is the old way to write a subsection
                None => match name.split_once('.') {
                    Some((n, s)) => {
                        section = n.to_ascii_lowercase();
                        sub = Some(s.to_string());
                    }
                    None => {
                        section = name.to_ascii_lowercase();
                        sub = None;
                    }
                },
            }
            // `[core] fsmonitor = x` on one line
            let rest = rest.trim();
            if !rest.is_empty() && !rest.starts_with('#') && !rest.starts_with(';') {
                push(&mut out, &section, &sub, rest);
            }
            continue;
        }
        push(&mut out, &section, &sub, line);
    }
    out
}

fn push(out: &mut Vec<Setting>, section: &str, sub: &Option<String>, line: &str) {
    let (key, value) = match line.split_once('=') {
        Some((k, v)) => (k.trim(), unquote(v.trim())),
        None => (line, String::from("true")),
    };
    if !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        out.push(Setting { section: section.to_string(), sub: sub.clone(), key: key.to_ascii_lowercase(), value });
    }
}

fn unquote(v: &str) -> String {
    match v.strip_prefix('"') {
        Some(rest) => rest.split('"').next().unwrap_or("").to_string(),
        None => v.split(['#', ';']).next().unwrap_or("").trim().to_string(),
    }
}

/// Does this setting make git start a program, or send data somewhere else than `origin`?
pub fn is_risky(s: &Setting) -> bool {
    let key = s.key.as_str();
    match s.section.as_str() {
        "core" => matches!(key, "fsmonitor" | "hookspath" | "sshcommand" | "gitproxy" | "pager" | "editor" | "askpass" | "worktree" | "attributesfile"),
        "credential" => key == "helper",
        "gpg" => key == "program",
        "filter" => matches!(key, "clean" | "smudge" | "process"),
        "diff" => matches!(key, "textconv" | "external" | "command"),
        "merge" => key == "driver",
        "http" => matches!(key, "proxy" | "sslverify" | "extraheader" | "sslcainfo" | "proxyauthmethod"),
        "url" => matches!(key, "insteadof" | "pushinsteadof"),
        "remote" => matches!(key, "uploadpack" | "receivepack" | "proxy" | "vcs" | "pushurl"),
        "include" | "includeif" => key == "path",
        "alias" => s.value.starts_with('!'),
        "sequence" => key == "editor",
        "protocol" => key == "allow",
        "lfs" => matches!(key, "url" | "pushurl" | "customtransfer"),
        "pager" | "difftool" | "mergetool" => true,
        _ => false,
    }
}

/// What a look into a repository found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Scan {
    /// The address of `origin`, with a password hidden.
    pub remote: Option<String>,
    /// `name = value` of every setting that starts a program or talks to another server.
    pub risky: Vec<String>,
    /// The hooks that are there (no `.sample` files).
    pub hooks: Vec<String>,
}

/// Look into the git directory (see [`super::known::git_dir`]). Nothing here starts a program.
pub fn scan(git_dir: &Path) -> Scan {
    let mut found = Scan::default();
    for name in ["config", "config.worktree"] {
        let Ok(text) = crate::fsutil::read_to_string(git_dir.join(name)) else { continue };
        for s in parse_config(&text) {
            if s.section == "remote" && s.sub.as_deref() == Some(super::REMOTE) && s.key == "url" && found.remote.is_none() {
                found.remote = Some(super::hide_passwords(&s.value));
            }
            if is_risky(&s) {
                let shown: String = super::hide_passwords(&s.value).chars().take(120).collect();
                found.risky.push(format!("{} = {shown}", s.name()));
            }
        }
    }
    if let Ok(dir) = std::fs::read_dir(git_dir.join("hooks")) {
        let mut names: Vec<String> = dir.flatten().filter(|e| e.file_type().is_ok_and(|t| !t.is_dir())).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| !n.ends_with(".sample")).collect();
        names.sort();
        found.hooks = names;
    }
    found
}

/// The servers a committed `.lfsconfig` names (`lfs.url`, `remote.<name>.lfsurl`, …).
pub fn lfs_endpoints(text: &str) -> Vec<String> {
    parse_config(text).into_iter().filter(|s| matches!(s.section.as_str(), "lfs" | "remote") && matches!(s.key.as_str(), "url" | "pushurl" | "lfsurl" | "lfspushurl")).map(|s| s.value).collect()
}
