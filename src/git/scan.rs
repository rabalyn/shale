//! A look into the git directory of a repository (SYNC-076, SEC-029, SEC-084). It only reads files: no git is
//! started, so nothing in the repository can run.
//!
//! The trust question shows what it finds: the address of `origin`, the settings that make git
//! start programs or talk to other servers, and the hooks that are there. The same reading gives the
//! digest of the risky settings that the trust record keeps, so a trusted repository whose settings
//! change is asked about again, and the settings and attributes that make a run refuse.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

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

/// The section of a line the reader does not understand.
const UNPARSED: &str = "unparsed";

/// Read the settings out of the text of a git configuration file the way git reads it: a line that ends in a backslash
/// goes on in the next one (not inside a comment), `"` quotes and the escapes `\n`, `\t`, `\b`, `\\` and `\"` in a
/// value, `#` and `;` start a comment outside quotes, `[section "sub"]` and the old `[section.sub]`. Git itself stops at
/// a line it cannot read; here such a line becomes a setting of the section `unparsed`, which [`is_risky`] counts as
/// risky, so syntax this reader does not know can never hide a setting (SEC-084).
pub fn parse_config(text: &str) -> Vec<Setting> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text).replace("\r\n", "\n");
    let chars: Vec<char> = text.chars().collect();
    let mut out = vec![];
    let (mut section, mut sub) = (String::new(), None::<String>);
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
        } else if c == '#' || c == ';' {
            i = line_end(&chars, i);
        } else if c == '[' {
            match header(&chars, i + 1) {
                Some((name, s, next)) => {
                    section = name;
                    sub = s;
                    i = next;
                }
                None => {
                    out.push(unparsed(&chars, i));
                    i = line_end(&chars, i);
                }
            }
        } else if c.is_ascii_alphabetic() && !section.is_empty() {
            match entry(&chars, i) {
                Some((key, value, next)) => {
                    out.push(Setting { section: section.clone(), sub: sub.clone(), key, value });
                    i = next;
                }
                None => {
                    out.push(unparsed(&chars, i));
                    i = line_end(&chars, i);
                }
            }
        } else {
            out.push(unparsed(&chars, i));
            i = line_end(&chars, i);
        }
    }
    out
}

/// The index after the end of the line that `i` is in.
fn line_end(chars: &[char], i: usize) -> usize {
    chars[i..].iter().position(|c| *c == '\n').map_or(chars.len(), |n| i + n + 1)
}

/// A line the reader does not understand, as a setting.
fn unparsed(chars: &[char], i: usize) -> Setting {
    let end = line_end(chars, i);
    let line: String = chars[i..end].iter().collect::<String>().trim().chars().take(120).collect();
    Setting { section: UNPARSED.into(), sub: None, key: "line".into(), value: line }
}

/// A section header, after its `[`: the section, the subsection and the index after the `]`.
fn header(chars: &[char], mut i: usize) -> Option<(String, Option<String>, usize)> {
    let mut name = String::new();
    loop {
        let c = *chars.get(i)?;
        i += 1;
        if c == ']' {
            // `[section.sub]`: the old way to write a subsection, lower case as a whole
            return Some(match name.split_once('.') {
                Some((n, s)) => (n.to_string(), Some(s.to_string()), i),
                None => (name, None, i),
            });
        } else if c.is_ascii_alphanumeric() || c == '-' || c == '.' {
            name.push(c.to_ascii_lowercase());
        } else if c == ' ' || c == '\t' {
            while matches!(chars.get(i), Some(' ' | '\t')) {
                i += 1;
            }
            if chars.get(i) != Some(&'"') {
                return None;
            }
            i += 1;
            let mut sub = String::new();
            loop {
                let c = *chars.get(i)?;
                i += 1;
                match c {
                    '\n' => return None,
                    '"' => break,
                    '\\' => {
                        let n = *chars.get(i)?;
                        i += 1;
                        if n == '\n' {
                            return None;
                        }
                        sub.push(n);
                    }
                    c => sub.push(c),
                }
            }
            return (chars.get(i) == Some(&']')).then_some((name, Some(sub), i + 1));
        } else {
            return None;
        }
    }
}

/// `key`, or `key = value`, from `i` on: the key (lower case), the value (`true` for a key without `=`) and the index
/// after it. None: a line git does not read.
fn entry(chars: &[char], mut i: usize) -> Option<(String, String, usize)> {
    let mut key = String::new();
    while let Some(c) = chars.get(i).filter(|c| c.is_ascii_alphanumeric() || **c == '-') {
        key.push(c.to_ascii_lowercase());
        i += 1;
    }
    while chars.get(i).is_some_and(|c| *c != '\n' && c.is_whitespace()) {
        i += 1;
    }
    match chars.get(i) {
        None | Some('\n') => Some((key, "true".into(), i)),
        Some('=') => value(chars, i + 1).map(|(v, next)| (key, v, next)),
        Some(_) => None,
    }
}

/// A value, after the `=`: git's own reading. None: a quote that is not closed or an escape git does not know.
fn value(chars: &[char], mut i: usize) -> Option<(String, usize)> {
    let mut out = String::new();
    let (mut quote, mut comment, mut space) = (false, false, 0usize);
    loop {
        let Some(&c) = chars.get(i) else {
            return if quote { None } else { Some((out, i)) };
        };
        i += 1;
        if c == '\n' {
            return if quote { None } else { Some((out, i)) };
        }
        if comment {
            continue;
        }
        if c.is_whitespace() && !quote {
            if !out.is_empty() {
                space += 1;
            }
            continue;
        }
        if !quote && (c == ';' || c == '#') {
            comment = true;
            continue;
        }
        out.extend(std::iter::repeat_n(' ', space));
        space = 0;
        match c {
            '\\' => {
                let n = *chars.get(i)?;
                i += 1;
                match n {
                    '\n' => {}
                    't' => out.push('\t'),
                    'b' => out.push('\u{8}'),
                    'n' => out.push('\n'),
                    '\\' | '"' => out.push(n),
                    _ => return None,
                }
            }
            '"' => quote = !quote,
            c => out.push(c),
        }
    }
}

/// Does this setting make git start a program, or send data somewhere else than `origin`?
pub fn is_risky(s: &Setting) -> bool {
    let key = s.key.as_str();
    match s.section.as_str() {
        UNPARSED => true,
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

/// How deep `include` files go (git's own limit).
const INCLUDE_DEPTH: u8 = 10;

/// Reads configuration files and the files they include.
struct Reader {
    home: Option<PathBuf>,
    seen: Vec<PathBuf>,
    out: Vec<Setting>,
    /// the files that an `include` named
    included: Vec<PathBuf>,
}

impl Reader {
    fn new(home: Option<PathBuf>) -> Reader {
        Reader { home, seen: vec![], out: vec![], included: vec![] }
    }

    /// The settings of `file`, each `include` followed where it stands. `~/` is the home, a relative path is relative to
    /// the file; a missing file is skipped. An include nested deeper than git follows is a setting that is not understood.
    fn file(&mut self, file: &Path, depth: u8) {
        if self.seen.iter().any(|f| f == file) {
            return;
        }
        let Ok(text) = crate::fsutil::read_to_string(file) else { return };
        self.seen.push(file.to_path_buf());
        for s in parse_config(&text) {
            let include = matches!(s.section.as_str(), "include" | "includeif") && s.key == "path";
            let value = s.value.clone();
            self.out.push(s);
            if !include {
                continue;
            }
            if depth >= INCLUDE_DEPTH {
                self.out.push(Setting { section: UNPARSED.into(), sub: None, key: "line".into(), value: format!("include nested too deep: {value}") });
                continue;
            }
            let path = match value.strip_prefix("~/") {
                Some(rest) => self.home.as_ref().map(|h| h.join(rest)),
                None if Path::new(&value).is_absolute() => Some(PathBuf::from(&value)),
                None => file.parent().map(|d| d.join(&value)),
            };
            if let Some(path) = path {
                self.included.push(path.clone());
                self.file(&path, depth + 1);
            }
        }
    }
}

/// The folders of a git directory's configuration: the folder of the shared files (`commondir`, in a linked worktree or
/// a submodule's worktree) first, then the git directory itself.
pub(super) fn config_dirs(git_dir: &Path) -> Vec<PathBuf> {
    let mut dirs = vec![];
    if let Ok(text) = crate::fsutil::read_to_string(git_dir.join("commondir")) {
        let text = text.trim();
        if !text.is_empty() {
            let path = Path::new(text);
            let common = if path.is_absolute() { path.to_path_buf() } else { git_dir.join(path) };
            if common != git_dir {
                dirs.push(common);
            }
        }
    }
    dirs.push(git_dir.to_path_buf());
    dirs
}

/// Every setting of the repository's own configuration: `config` and `config.worktree` of the git directory and of its
/// common directory (`commondir`), and the files they include.
pub fn settings(git_dir: &Path) -> Vec<Setting> {
    repository(git_dir).out
}

/// The files that the repository's own configuration includes, directly or through one of them.
pub(super) fn included_files(git_dir: &Path) -> Vec<PathBuf> {
    repository(git_dir).included
}

fn repository(git_dir: &Path) -> Reader {
    let mut reader = Reader::new(crate::userdirs::home_dir());
    for dir in config_dirs(git_dir) {
        for name in ["config", "config.worktree"] {
            reader.file(&dir.join(name), 0);
        }
    }
    reader
}

/// The settings of the person's own git configuration (system, `$XDG_CONFIG_HOME/git/config`, `~/.gitconfig`; in the
/// order git reads them), with the environment the run gets.
pub fn person_settings(env: &dyn Fn(&str) -> Option<OsString>) -> Vec<Setting> {
    let home = ["HOME", "USERPROFILE"].iter().find_map(|n| env(n)).map(PathBuf::from).filter(|h| h.is_absolute());
    let mut reader = Reader::new(home);
    for file in crate::sandbox::policies::git::person_config_files(env) {
        reader.file(&file, 0);
    }
    reader.out
}

/// The value of the last setting `section.key` (no subsection).
pub fn last_value(settings: &[Setting], section: &str, key: &str) -> Option<String> {
    settings.iter().rev().find(|s| s.section == section && s.sub.is_none() && s.key == key).map(|s| s.value.clone())
}

/// The credential helpers of `settings`, as git builds its list: `credential.helper` and `credential.<url>.helper` in the
/// order read, an empty value clears what came before. `(name of the setting, value)`.
pub fn credential_helpers(settings: &[Setting]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vec![];
    for s in settings.iter().filter(|s| s.section == "credential" && s.key == "helper") {
        if s.value.is_empty() {
            out.clear();
        } else {
            out.push((s.name(), s.value.clone()));
        }
    }
    out
}

/// The digest (SHA-256, in hex) of the risky settings of the repository, with their full values (SEC-084): the
/// trust record keeps it, and a repository whose digest changed is not the one the person trusted. It reads only
/// the small configuration files.
pub fn risk_digest(git_dir: &Path) -> String {
    digest_of(&settings(git_dir))
}

/// [`risk_digest`] of settings that were read already, so a run checks the very settings it then pins.
pub fn digest_of(settings: &[Setting]) -> String {
    let mut lines: Vec<String> = settings.iter().filter(|s| is_risky(s)).map(|s| format!("{} = {}", s.name(), s.value)).collect();
    lines.sort();
    let digest = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, lines.join("\n").as_bytes());
    digest.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

/// Look into the git directory (see [`super::known::git_dir`]). Nothing here starts a program.
pub fn scan(git_dir: &Path) -> Scan {
    let mut found = Scan::default();
    for s in settings(git_dir) {
        if s.section == "remote" && s.sub.as_deref() == Some(super::REMOTE) && s.key == "url" && found.remote.is_none() {
            found.remote = Some(super::hide_passwords(&s.value));
        }
        if is_risky(&s) {
            let shown: String = super::hide_passwords(&s.value).chars().take(120).collect();
            found.risky.push(format!("{} = {shown}", s.name()));
        }
    }
    if let Ok(dir) = std::fs::read_dir(git_dir.join("hooks")) {
        let mut names: Vec<String> = dir.flatten().filter(|e| e.file_type().is_ok_and(|t| !t.is_dir())).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| !n.ends_with(".sample")).collect();
        names.sort();
        found.hooks = names;
    }
    found
}

/// The driver that Git LFS is.
const LFS: &str = "lfs";

/// Why a run must not start, from the repository's own settings: a program git would start that is not Git LFS's own
/// (a remote's `uploadpack`, `receivepack` or `vcs`, a filter, merge or diff driver, a pager) (SEC-085).
pub fn blocked_by_settings(settings: &[Setting]) -> Option<String> {
    settings.iter().find_map(|s| {
        let other = s.sub.as_deref().is_some_and(|d| d != LFS) || s.sub.is_none();
        let program = match s.section.as_str() {
            "remote" => matches!(s.key.as_str(), "uploadpack" | "receivepack" | "vcs"),
            "filter" => other && matches!(s.key.as_str(), "clean" | "smudge" | "process"),
            "diff" => (matches!(s.key.as_str(), "command" | "textconv") && other) || (s.key == "external" && s.sub.is_none()),
            "merge" => s.key == "driver" && other,
            "pager" => true,
            _ => false,
        };
        program.then(|| format!("the repository's settings name a program git would start ({})", s.name()))
    })
}

/// The merge drivers that git has built in, which `.gitattributes` may name.
const BUILT_IN_MERGE: [&str; 4] = [LFS, "union", "text", "binary"];

/// The largest attributes file that is read.
const ATTRIBUTES_LIMIT: usize = 256 * 1024;

/// Why a run must not start, from the attributes of the repository: `.gitattributes` in the root of the work tree and
/// `info/attributes` name a filter other than LFS's, or a merge driver that is not built in (SEC-085). An attribute only names a
/// driver: its program comes from a setting, which [`blocked_by_settings`] covers for the repository's own
/// configuration; this is the second line for a driver defined in the person's configuration that a repository
/// should not pick. The attributes files of sub-folders are not read: that needs a walk of the vault on each run.
pub fn blocked_by_attributes(git_dir: &Path, work_tree: &Path) -> Option<String> {
    let mut files = vec![work_tree.join(".gitattributes")];
    files.extend(config_dirs(git_dir).into_iter().map(|d| d.join("info").join("attributes")));
    for file in files {
        let text = match crate::fsutil::read_small_to_string(&file, ATTRIBUTES_LIMIT) {
            Some(t) => t,
            None if file.exists() => return Some(format!("{} cannot be checked (too large or not text)", file.display())),
            None => continue,
        };
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            for word in line.split_whitespace().skip(1) {
                let bad = match word.split_once('=') {
                    Some(("filter", name)) => name != LFS,
                    Some(("merge", name)) => !BUILT_IN_MERGE.contains(&name),
                    _ => false,
                };
                if bad {
                    return Some(format!("{} names a driver other than Git LFS's ({word})", file.display()));
                }
            }
        }
    }
    None
}

/// The servers a committed `.lfsconfig` names (`lfs.url`, `remote.<name>.lfsurl`, …).
pub fn lfs_endpoints(text: &str) -> Vec<String> {
    parse_config(text).into_iter().filter(|s| matches!(s.section.as_str(), "lfs" | "remote") && matches!(s.key.as_str(), "url" | "pushurl" | "lfsurl" | "lfspushurl")).map(|s| s.value).collect()
}
