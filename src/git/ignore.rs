//! The vault's `.gitignore`: Shale's default rules in a block it manages, the person's own lines,
//! the editor model, the preview that agrees with `git check-ignore`, files that are tracked and
//! ignored at once, and what can be told about a remote offline (#836, SYNC-088…SYNC-095, ZAM-011).
//!
//! The file is the person's. Shale writes only its own block (`# shale-ignore-begin` …
//! `# shale-ignore-end`) and the lines the person adds in the editor; it never rewrites or removes
//! any other line. A default rule the person turned off stays in the block as `# off: <pattern>`
//! (git reads it as a comment), so it is not added again.

use super::*;
use crate::vault_state::VaultSettings;
use std::collections::BTreeSet;

/// First line of Shale's block in `.gitignore`.
pub const BEGIN: &str = "# shale-ignore-begin";
/// Last line of Shale's block in `.gitignore`.
pub const END: &str = "# shale-ignore-end";
const OFF: &str = "# off: ";
/// The file, in the vault's root.
pub const FILE: &str = ".gitignore";
/// The folder of the Zammad tickets (ZAM-050) and of their contacts (ZAM-060). The literals are the core's, so the git
/// service names no add-on (EXT-093): the Zammad add-on takes its default folder from here (the default folder an account that names none gets).
pub const ZAMMAD_TICKETS: &str = "Zammad-Tickets";
pub const ZAMMAD_CONTACTS: &str = "Zammad-Kontakte";
/// The record of the Paperless documents that were downloaded into the vault (DMS-042): a file, not a folder (DMS-063).
/// The Paperless add-on's record file is this one (`dms::origin::path`).
pub const PAPERLESS_RECORD: &str = ".shale/paperless.json";

/// Where the folders of the default rules come from: the vault's settings and the global ones.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sources {
    /// The folders of the address books (PPL-001).
    pub address_books: Vec<String>,
    /// The addons folder (ADDON-001): **one rule** keeps everything the sources write below it out of git (ZAM-011, ADR-0058 §6).
    /// Empty: the setting is not a usable folder name.
    pub addons: String,
    /// The source folders of a vault that has not been moved into the addons folder yet (ADDON-019, ADDON-020): the folders
    /// the settings name today, outside it, that exist in the vault. The move drops them (ADR-0058 §6).
    pub old: Vec<OldFolder>,
}

/// A source folder outside the addons folder that a vault not moved yet still has, with what it holds.
#[derive(Clone, Debug, PartialEq)]
pub struct OldFolder {
    pub folder: String,
    pub what: &'static str,
}

/// The folders of the address books of a vault: every book of the named list (PPL-001, ZAM-060).
/// **The one function that says which folders are address books** for the default rules and the
/// push check.
pub fn address_book_folders(settings: &VaultSettings) -> Vec<String> {
    settings.book_folders()
}

impl Sources {
    /// The sources of the open vault `vdata`: the addons folder, and of the old source folders ([`crate::source_folders::source_folders`],
    /// ADDON-019) those outside it that exist in the vault.
    pub fn of(vdata: &crate::vault_state::VaultData, config: &crate::config::Config) -> Sources {
        use crate::source_folders::Source;
        let addons = crate::addons::path::check_addons_name(&vdata.settings.addons_folder).ok().map(|p| crate::vault::rel_to_string(p.as_path())).unwrap_or_default();
        let below = |f: &str| !addons.is_empty() && (f == addons || f.strip_prefix(&addons).is_some_and(|r| r.starts_with('/')));
        let old = crate::source_folders::source_folders(vdata, config)
            .into_iter()
            .filter(|f| !below(&f.folder) && vdata.root.join(&f.folder).is_dir())
            .map(|f| {
                let what = match f.source {
                    Source::Chat => "saved chats and their attachments",
                    Source::ZammadTickets => "Zammad tickets and their attachments",
                    Source::ZammadContacts => "Zammad contacts",
                    Source::Clips => "web clips",
                    Source::SocialImport => "saved posts",
                    Source::MailImport => "imported mails and events",
                };
                OldFolder { folder: f.folder, what }
            })
            .collect();
        Sources { address_books: address_book_folders(&vdata.settings), addons, old }
    }

    /// Shale's default rules, one per folder (a folder twice is one rule), in a fixed order: the addons folder, the address
    /// books, then the old source folders that are still there.
    pub fn rules(&self) -> Vec<DefaultRule> {
        let mut out: Vec<DefaultRule> = vec![];
        let mut add = |folder: &str, what: &'static str| {
            let Some(pattern) = folder_pattern(folder) else { return };
            if !out.iter().any(|r| r.pattern == pattern) {
                out.push(DefaultRule { pattern, what });
            }
        };
        add(&self.addons, "everything the addons keep (Zammad, chats, mail, posts, clips) with their files");
        for f in &self.address_books {
            add(f, "address book");
        }
        for o in &self.old {
            add(&o.folder, o.what);
        }
        if let Some(pattern) = file_pattern(PAPERLESS_RECORD) {
            out.push(DefaultRule { pattern, what: "the record of downloaded Paperless documents" });
        }
        out
    }

    /// The folders of the default rules (vault-relative, no slashes at the ends): what the push check treats as personal.
    pub fn folders(&self) -> Vec<String> {
        let mut v: Vec<String> = [vec![self.addons.clone()], self.address_books.clone(), self.old.iter().map(|o| o.folder.clone()).collect(), vec![PAPERLESS_RECORD.into()]].concat().iter().filter_map(|f| clean_folder(f)).collect();
        v.sort();
        v.dedup();
        v
    }
}

/// One of Shale's default rules.
#[derive(Clone, Debug, PartialEq)]
pub struct DefaultRule {
    /// The `.gitignore` line, `/Folder/`.
    pub pattern: String,
    /// What the folder holds, for the settings.
    pub what: &'static str,
}

/// A folder as a vault-relative path with `/`, no slash at the ends; None for an empty or
/// unsafe name (a `..` part, an absolute path, a line break, a character a shell reads: `$`, a backtick,
/// `;`, `|`, `&`, `<`, `>` or a quote, SEC-047).
pub fn clean_folder(folder: &str) -> Option<String> {
    let f = folder.trim().replace('\\', "/");
    let f = f.trim_matches('/');
    let bad = f.is_empty() || f == ".git" || f.starts_with(".git/") || f.split('/').any(|p| p.is_empty() || p == ".." || p == ".") || f.contains(['\n', '\r', '\0', '$', '`', ';', '|', '&', '<', '>', '"', '\'']) || f.contains(':');
    (!bad).then(|| f.to_string())
}

/// The anchored rule `/path` for one file or folder, with the characters git reads as patterns escaped.
fn anchored(path: &str) -> String {
    let mut out = String::from("/");
    for c in path.chars() {
        if matches!(c, '*' | '?' | '[' | ']' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    // a trailing space is dropped by git unless it is escaped
    if out.ends_with(' ') {
        out.pop();
        out.push_str("\\ ");
    }
    out
}

/// The anchored folder rule `/Folder/`.
pub fn folder_pattern(folder: &str) -> Option<String> {
    clean_folder(folder).map(|f| anchored(&f) + "/")
}

/// The anchored rule `/path/of/File.md` for one file (what "exclude" adds for a note of a private type).
pub fn file_pattern(path: &str) -> Option<String> {
    clean_folder(path).map(|f| anchored(&f))
}

/// One line of Shale's block: a rule that is on, or a default rule the person turned off.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub pattern: String,
    pub on: bool,
}

/// A `.gitignore` split into the person's lines before Shale's block, the block, and the lines after it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Doc {
    head: Vec<String>,
    block: Option<Vec<Entry>>,
    tail: Vec<String>,
}

impl Doc {
    pub fn parse(text: &str) -> Doc {
        let lines: Vec<&str> = text.lines().collect();
        let begin = lines.iter().position(|l| l.trim_end() == BEGIN || l.starts_with(&format!("{BEGIN} ")));
        let end = begin.and_then(|b| lines.iter().skip(b + 1).position(|l| l.trim_end() == END).map(|e| e + b + 1));
        let (Some(b), Some(e)) = (begin, end) else {
            // no block, or a block that was cut: all of it is the person's
            return Doc { head: lines.iter().map(|l| l.to_string()).collect(), block: None, tail: vec![] };
        };
        let entries = lines[b + 1..e]
            .iter()
            .filter_map(|l| {
                if let Some(p) = l.strip_prefix(OFF) {
                    Some(Entry { pattern: p.trim_end().to_string(), on: false })
                } else if l.trim().is_empty() || l.starts_with('#') {
                    None
                } else {
                    Some(Entry { pattern: l.trim_end().to_string(), on: true })
                }
            })
            .collect();
        Doc { head: lines[..b].iter().map(|l| l.to_string()).collect(), block: Some(entries), tail: lines[e + 1..].iter().map(|l| l.to_string()).collect() }
    }

    pub fn render(&self) -> String {
        let mut lines: Vec<String> = self.head.clone();
        if let Some(block) = &self.block {
            lines.push(format!("{BEGIN} (Shale manages the lines up to {END}: change them in Settings → Add-ons → Sync; a rule turned off stays as \"# off:\")"));
            for e in block {
                lines.push(if e.on { e.pattern.clone() } else { format!("{OFF}{}", e.pattern) });
            }
            lines.push(END.to_string());
        }
        lines.extend(self.tail.iter().cloned());
        if lines.is_empty() {
            return String::new();
        }
        let mut s = lines.join("\n");
        s.push('\n');
        s
    }

    /// Shale's block, if the file has one.
    pub fn block(&self) -> Option<&[Entry]> {
        self.block.as_deref()
    }

    /// The person's own rules (every line outside the block that is a pattern, not blank and not a comment).
    pub fn own_patterns(&self) -> Vec<String> {
        self.head.iter().chain(&self.tail).filter(|l| !l.trim().is_empty() && !l.starts_with('#')).cloned().collect()
    }

    /// Add one of the person's own rules at the end of the file; false: it is there already.
    /// Refused (Err): empty, several lines, or a comment (a leading `#` is escaped as `\#`).
    pub fn add_own(&mut self, pattern: &str) -> Result<bool, String> {
        let p = pattern.trim_end_matches([' ', '\t']).trim_start();
        if p.is_empty() {
            return Err("A rule cannot be empty.".into());
        }
        if p.contains(['\n', '\r', '\0']) {
            return Err("A rule is one line.".into());
        }
        if p.starts_with('#') {
            return Err("A line that starts with # is a comment to git. Write \\# to match a name that starts with #.".into());
        }
        if self.own_patterns().iter().any(|o| o == p) {
            return Ok(false);
        }
        self.tail.push(p.to_string());
        Ok(true)
    }

    /// Remove one of the person's own rules (every line that equals it); false: there was none.
    pub fn remove_own(&mut self, pattern: &str) -> bool {
        let before = self.head.len() + self.tail.len();
        self.head.retain(|l| l != pattern);
        self.tail.retain(|l| l != pattern);
        before != self.head.len() + self.tail.len()
    }

    /// Put the rules in the block that it lacks (a new file gets the block at its end); a rule that is there, on or off,
    /// stays as it is. True: the file changed.
    pub fn ensure_block(&mut self, rules: &[DefaultRule]) -> bool {
        let mut changed = false;
        let block = self.block.get_or_insert_with(|| {
            changed = true;
            vec![]
        });
        for r in rules {
            if !block.iter().any(|e| e.pattern == r.pattern) {
                block.push(Entry { pattern: r.pattern.clone(), on: true });
                changed = true;
            }
        }
        changed
    }

    /// Turn a rule of the block on or off; false: it is not in the block.
    pub fn set_on(&mut self, pattern: &str, on: bool) -> bool {
        match self.block.as_mut().and_then(|b| b.iter_mut().find(|e| e.pattern == pattern)) {
            Some(e) => {
                e.on = on;
                true
            }
            None => false,
        }
    }

    /// Take a rule out of the block altogether (a rule of a folder that is no address book any more).
    pub fn remove_entry(&mut self, pattern: &str) -> bool {
        match self.block.as_mut() {
            Some(b) => {
                let n = b.len();
                b.retain(|e| e.pattern != pattern);
                n != b.len()
            }
            None => false,
        }
    }
}

/// The vault's `.gitignore` as it is on disk: its bytes (`None`: there is no file) and its text (empty when there is none). A link is neither read nor
/// written (SEC-047); a file that cannot be read, or is no UTF-8 text, is an error: it is never taken for an empty one.
fn read_state(vault: &Path) -> Result<(Option<Vec<u8>>, String), String> {
    let p = vault.join(FILE);
    // a link is neither read nor written: its target is somebody else's file (SEC-047)
    if std::fs::symlink_metadata(&p).is_ok_and(|m| crate::fsutil::is_link(&m)) {
        return Err(format!("The .gitignore is a link, and Shale does not read or write through links in a vault ({})", p.display()));
    }
    match crate::fsutil::read(&p) {
        Ok(bytes) => {
            let text = String::from_utf8(bytes.clone()).map_err(|_| format!("The .gitignore could not be read: {}: not valid UTF-8 text", p.display()))?;
            Ok((Some(bytes), text))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok((None, String::new())),
        Err(e) => Err(format!("The .gitignore could not be read: {e}")),
    }
}

/// The vault's `.gitignore` as text; empty when there is none.
pub fn read_raw(vault: &Path) -> Result<String, String> {
    read_state(vault).map(|(_, text)| text)
}

/// Replace the `.gitignore` with `new` only if it still holds the bytes `read` (`None`: there was no file, and there is none still), once (#1433).
fn replace_checked(tree: &crate::git::TreeGuard, vault: &Path, read: Option<&[u8]>, new: &str) -> Result<crate::vault::BytesWrite, String> {
    crate::vault::write_file_bytes(tree, vault, Path::new(FILE), read, new.as_bytes()).map_err(|e| match (read, e.kind()) {
        (Some(_), std::io::ErrorKind::NotFound) => "The .gitignore was deleted by another program meanwhile; nothing was saved.".to_string(),
        _ => format!("The .gitignore could not be saved: {e}"),
    })
}

/// Write the `.gitignore` as the expert's raw editor has it: `opened` is the text the editor was opened with, `text` what is in it now. The file is replaced
/// only if it still holds `opened`, and then only if it still holds the bytes that were just read (#1433): a file that another program changed while the
/// editor was open (minutes) is **not** replaced, nothing is written, and the error says what to do; the text stays in the editor. An empty text with no file
/// there leaves no file.
pub fn write_raw(tree: &crate::git::TreeGuard, vault: &Path, opened: &str, text: &str) -> Result<(), String> {
    let (read, now) = read_state(vault)?;
    let changed = "The .gitignore was changed by another program while this editor was open. Nothing was saved. Copy your text, close the editor and open it again.";
    if now != opened {
        return Err(changed.into());
    }
    if text.is_empty() && read.is_none() {
        return Ok(());
    }
    match replace_checked(tree, vault, read.as_deref(), text)? {
        crate::vault::BytesWrite::Written => Ok(()),
        crate::vault::BytesWrite::Changed { copy } => {
            if let Some(copy) = copy {
                tracing::warn!("the .gitignore was changed by two programs at once; a version of one is kept as {}", vault.join(copy).display());
            }
            Err(changed.into())
        }
    }
}

pub fn read(vault: &Path) -> Result<Doc, String> {
    read_raw(vault).map(|t| Doc::parse(&t))
}

/// Change the `.gitignore` (#1433): it is read once, `change` changes the document made from exactly that text and may answer a message, and the file is
/// replaced only if it still holds the bytes that were read, only when the text differs (the file's time stays; no file is made for an empty text). When another
/// program saved it meanwhile its version stays and the whole change is made again on it (so `change` may run more than once), at most `NOTE_TRIES` times in
/// all; then the answer is an error that says nothing was saved. A file deleted meanwhile is an error and is not made again.
pub fn edit(tree: &crate::git::TreeGuard, vault: &Path, mut change: impl FnMut(&mut Doc) -> Result<Option<String>, String>) -> Result<Option<String>, String> {
    for _ in 0..crate::vault::NOTE_TRIES {
        let (read, text) = read_state(vault)?;
        let mut doc = Doc::parse(&text);
        let said = change(&mut doc)?;
        let new = doc.render();
        if new == text {
            return Ok(said);
        }
        match replace_checked(tree, vault, read.as_deref(), &new)? {
            crate::vault::BytesWrite::Written => return Ok(said),
            crate::vault::BytesWrite::Changed { copy } => {
                if let Some(copy) = copy {
                    tracing::warn!("the .gitignore was changed by two programs at once; a version of one is kept as {}", vault.join(copy).display());
                }
            }
        }
    }
    Err("The .gitignore was changed by another program again and again. Nothing was saved; try again.".into())
}

/// Write a document as the file's content (for the tests of what a document renders to).
#[cfg(test)]
pub fn write(tree: &crate::git::TreeGuard, vault: &Path, doc: &Doc) -> Result<(), String> {
    edit(tree, vault, |d| {
        *d = doc.clone();
        Ok(None)
    })
    .map(|_| ())
}

/// Put Shale's block with these rules into the vault's `.gitignore` when the file has none yet (SYNC-089): the
/// vault is turning git sync on. True: the file changed. A block that is there is left as the person has it.
pub fn apply_defaults(tree: &crate::git::TreeGuard, vault: &Path, rules: &[DefaultRule]) -> Result<bool, String> {
    let mut applied = false;
    edit(tree, vault, |doc| {
        applied = doc.block().is_none();
        if applied {
            doc.ensure_block(rules);
        }
        Ok(None)
    })?;
    Ok(applied)
}

/// The default rules a document's block lacks (a changed people folder, a new default).
pub fn missing(doc: &Doc, rules: &[DefaultRule]) -> Vec<DefaultRule> {
    rules.iter().filter(|r| !doc.block().is_some_and(|b| b.iter().any(|e| e.pattern == r.pattern))).cloned().collect()
}

// --- the preview: which files a rule matches, asked of git itself --------------------------------------------------

/// Every file of the vault as a vault-relative path, `.git` left out, at most `limit` of them (and whether there were more). The paths are the files' own, bytes
/// included (#1535): a name that is not UTF-8 is that file, and two such names that differ in one byte are two files.
pub fn list_files(vault: &Path, limit: usize) -> (Vec<PathBuf>, bool) {
    let mut out = vec![];
    let mut stack = vec![PathBuf::new()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(vault.join(&dir)) else { continue };
        let mut entries: Vec<_> = rd.filter_map(Result::ok).collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let name = e.file_name();
            if name == ".git" {
                continue;
            }
            let rel = dir.join(&name);
            match e.file_type() {
                Ok(t) if t.is_dir() => stack.push(rel),
                Ok(t) if t.is_file() => {
                    if out.len() >= limit {
                        return (out, true);
                    }
                    out.push(rel);
                }
                _ => {}
            }
        }
    }
    (out, false)
}

/// The bytes a name goes to `check-ignore --stdin` as: `./` in front (`check-ignore` reads pathspec magic too, and a name like `:(x)b.md` would end the call with
/// "Invalid pathspec magic"; the answer comes back as it was sent, and the prefix is taken off again, [`unprefixed`]).
fn prefixed_input(path: &Path) -> Vec<u8> {
    [b"./".as_slice(), &super::names::bytes_of(path)].concat()
}

/// A name that `check-ignore` printed, without the `./` that [`prefixed_input`] put in front.
fn unprefixed(printed: &[u8]) -> &[u8] {
    printed.strip_prefix(b"./".as_slice()).unwrap_or(printed)
}

/// Run `git check-ignore --no-index --stdin -z` in `dir` for these paths: those that git reads as ignored, as the bytes of [`super::names::bytes_of`] (`/` between the
/// parts), so that two names that differ in one byte stay two.
fn check_ignore(git: &Git, dir: &Path, paths: &[PathBuf]) -> Result<BTreeSet<Vec<u8>>, String> {
    let inputs: Vec<Vec<u8>> = paths.iter().map(|p| prefixed_input(p)).collect();
    Ok(check_ignore_bytes(git, dir, true, &inputs)?.iter().map(|s| unprefixed(s).to_vec()).collect())
}

/// Which of `paths` (vault-relative) the ignore rules of the repository in `vault` ignore, as git reads them (the index counts: a tracked file is not ignored). The names go to git
/// as the bytes they have, and come back as such: a name that is not UTF-8 is found again (#1475, SYNC-140).
pub(crate) fn ignored_among(git: &Git, vault: &Path, paths: &[PathBuf]) -> Result<BTreeSet<PathBuf>, String> {
    let inputs: Vec<Vec<u8>> = paths.iter().map(|p| prefixed_input(p)).collect();
    check_ignore_bytes(git, vault, false, &inputs)?.iter().map(|s| super::names::path_of(unprefixed(s))).collect()
}

/// The common part: the names (bytes, without NUL) go to `git check-ignore --stdin -z` (with `--no-index` when `no_index`), the names it prints come back as bytes.
fn check_ignore_bytes(git: &Git, dir: &Path, no_index: bool, names: &[Vec<u8>]) -> Result<Vec<Vec<u8>>, String> {
    use std::io::Write;
    if names.is_empty() {
        return Ok(vec![]);
    }
    let mut words = vec!["check-ignore"];
    if no_index {
        words.push("--no-index");
    }
    words.extend(["--stdin", "-z"]);
    let words: Vec<&OsStr> = words.into_iter().map(OsStr::new).collect();
    let mut c = git.command(dir, &words);
    c.stdin(Stdio::piped());
    let mut child = c.spawn().map_err(|e| format!("git could not be started ({}): {e}", git.program.display()))?;
    let mut stdin = child.stdin.take().ok_or("git has no input")?;
    let mut input = Vec::new();
    for p in names {
        input.extend_from_slice(p);
        input.push(0);
    }
    // the writer runs beside the reader: a long list must not fill the pipe while git fills its own
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(&input);
    });
    let o = child.wait_with_output().map_err(|e| format!("git check-ignore: {e}"))?;
    let _ = writer.join();
    // exit 1 means "none of them"
    if !o.status.success() && o.status.code() != Some(1) {
        return Err(format!("git check-ignore: {}", hide_passwords(String::from_utf8_lossy(&o.stderr).trim())));
    }
    Ok(o.stdout.split(|b| *b == 0).filter(|s| !s.is_empty()).map(<[u8]>::to_vec).collect())
}

static SCRATCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Which of `files` the text of a `.gitignore` ignores, asked of `git check-ignore` in a scratch repository that has
/// only this text, so that the vault's own file does not mix in (SYNC-091). The files need not exist. The answer is the names as bytes ([`super::names::bytes_of`]).
pub fn ignored_by(git: &Git, rules_text: &str, files: &[PathBuf]) -> Result<BTreeSet<Vec<u8>>, String> {
    let root = crate::fsutil::private_temp_root("shale-ignore-preview").map_err(|e| format!("No place for the preview: {e}"))?;
    let n = SCRATCH.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = root.join(format!("{n}-{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())));
    std::fs::create_dir_all(&dir).map_err(|e| format!("No place for the preview: {e}"))?;
    let r = (|| {
        git.ok(&dir, args!["init", "--quiet"])?;
        crate::fsutil::write_atomic(&dir.join(FILE), rules_text.as_bytes()).map_err(|e| e.to_string())?;
        check_ignore(git, &dir, files)
    })();
    let _ = std::fs::remove_dir_all(&dir);
    r
}

/// What one rule matches in a vault.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Preview {
    pub rule: String,
    /// Files the rule matches (the first ones, sorted).
    pub matched: Vec<String>,
    /// How many files it matches in all.
    pub total: usize,
    /// Of those, how many git tracks already: ignoring does not stop them (SYNC-093).
    pub tracked: usize,
    /// The list of files was cut at the limit: more may match.
    pub cut: bool,
}

/// How many matches a preview lists.
pub const PREVIEW_LIST: usize = 200;
/// How many files of a vault a preview looks at.
pub const PREVIEW_FILES: usize = 100_000;

/// The names of a preview as words: [`super::names::show_exact`], so two files whose names differ in an invalid byte are two lines (#1535, SYNC-091).
fn shown(names: impl Iterator<Item = Vec<u8>>) -> Result<Vec<String>, String> {
    names.map(|n| super::names::path_of(&n).map(|p| super::names::show_exact(&p))).collect()
}

/// Which files of the vault `rule` (one `.gitignore` line) matches, as `git check-ignore` reads it (SYNC-091). The work is done on the names as bytes (a name that is
/// not UTF-8 is one file, and one that differs in a byte is another), the words are made at the end only.
pub fn preview(git: &Git, vault: &Path, rule: &str) -> Result<Preview, String> {
    let (files, cut) = list_files(vault, PREVIEW_FILES);
    let hits = ignored_by(git, &format!("{rule}\n"), &files)?;
    let tracked: BTreeSet<Vec<u8>> = if is_repo(vault) { tracked_files(git, vault)? } else { BTreeSet::new() };
    let (total, tracked_hits) = (hits.len(), hits.iter().filter(|h| tracked.contains(*h)).count());
    Ok(Preview { rule: rule.to_string(), total, tracked: tracked_hits, matched: shown(hits.into_iter().take(PREVIEW_LIST))?, cut })
}

/// Every file git tracks, as the bytes git gives (`-z`).
fn tracked_files(git: &Git, vault: &Path) -> Result<BTreeSet<Vec<u8>>, String> {
    let o = git.ok(vault, args!["ls-files", "-z"])?;
    Ok(o.stdout.split(|b| *b == 0).filter(|s| !s.is_empty()).map(<[u8]>::to_vec).collect())
}

// --- files that are tracked and ignored ------------------------------------------------------------------------

/// The files git tracks that the vault's `.gitignore` now ignores (SYNC-093): ignoring does not remove them from git. Their paths are as git gives them, bytes
/// included (a name that is not UTF-8 is still that file, #1484); [`super::names::show`] is for the words.
pub fn tracked_but_ignored(git: &Git, vault: &Path) -> Result<Vec<PathBuf>, String> {
    if !is_repo(vault) {
        return Ok(vec![]);
    }
    let o = git.ok(vault, args!["ls-files", "-c", "-i", "--exclude-standard", "-z"])?;
    let mut v = super::names::paths(&o.stdout)?;
    v.sort();
    Ok(v)
}

/// `git rm --cached` for these files (SYNC-093): git stops tracking them and the files stay in the vault. The next
/// sync commits the removal. What was pushed before stays in the history of the remote, and another device that
/// syncs removes its copy of the file. Each file is named by its own bytes (`:(literal)`, [`super::names::literal`]), so no other file is touched
/// (#1484, SYNC-144). The answer is what git says afterwards (`ls-files` of the same names): the number of the files that are not tracked any more. When some
/// still are, it is an error that says how many and the first name; the files stay in the vault in any case.
pub fn stop_tracking(git: &Git, vault: &Path, files: &[PathBuf]) -> Result<usize, String> {
    if files.is_empty() {
        return Ok(0);
    }
    let specs: Vec<OsString> = files.iter().map(|f| super::names::literal(f)).collect();
    let mut a: Vec<OsString> = ["rm", "--cached", "--quiet", "-r", "--ignore-unmatch", "--"].iter().map(OsString::from).collect();
    a.extend(specs.iter().cloned());
    let a: Vec<&OsStr> = a.iter().map(OsString::as_os_str).collect();
    git.ok(vault, &a)?;
    let mut b: Vec<OsString> = ["ls-files", "-c", "-z", "--"].iter().map(OsString::from).collect();
    b.extend(specs);
    let b: Vec<&OsStr> = b.iter().map(OsString::as_os_str).collect();
    let left = super::names::paths(&git.ok(vault, &b)?.stdout)?;
    let Some(first) = left.first() else { return Ok(files.len()) };
    let stayed = left.len().min(files.len());
    Err(format!("Git still tracks {stayed} of the {} file(s), the first is “{}”; {} of them are not tracked any more. The files stay in this vault.", files.len(), super::names::show(first), files.len() - stayed))
}

// --- what can be told about a remote without the network ---------------------------------------------------------

/// What the address of a remote says about who can read it (SYNC-094).
#[derive(Clone, Debug, PartialEq)]
pub enum Exposure {
    /// A folder or a `file://` address on this computer or its network: no service in between.
    Folder,
    /// A service that hosts public repositories (the host is named). **The address does not say whether this
    /// repository is public**: Shale cannot tell that without asking the service, so it warns as if it could be.
    PublicService(String),
    /// Any other server: nothing is known about it.
    Server(String),
}

/// Hosts of services where anyone can make a public repository.
const PUBLIC_SERVICES: [&str; 8] = ["github.com", "gitlab.com", "codeberg.org", "bitbucket.org", "git.sr.ht", "sr.ht", "gitea.com", "framagit.org"];

/// The host of an address, in lower case; None for a folder.
pub fn host_name_of(url: &str) -> Option<String> {
    let url = url.trim();
    let rest = match url.split_once("://") {
        Some(("file", _)) => return None,
        Some((_, rest)) => rest.split('/').next()?,
        None => {
            let (a, _) = url.split_once(':')?;
            // a path ("/srv/x:y"), a Windows drive ("C:") or a Windows path is not a host
            if a.contains(['/', '\\']) || a.len() < 2 {
                return None;
            }
            a
        }
    };
    let hostport = rest.rsplit_once('@').map_or(rest, |(_, h)| h);
    let host = if let Some(v6) = hostport.strip_prefix('[') { v6.split(']').next()? } else { hostport.split(':').next()? };
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

pub fn exposure(url: &str) -> Exposure {
    match host_name_of(url) {
        None => Exposure::Folder,
        Some(h) if PUBLIC_SERVICES.iter().any(|s| h == *s || h.ends_with(&format!(".{s}"))) => Exposure::PublicService(h),
        Some(h) => Exposure::Server(h),
    }
}

impl Exposure {
    /// The extra warning for the push list; None where there is nothing to add.
    pub fn warning(&self) -> Option<String> {
        match self {
            Exposure::PublicService(h) => Some(format!(
                "The remote is on {h}, where repositories can be public. Shale cannot tell from the address whether this one is: check its visibility there. In a public repository anyone can read what is pushed, and a file that was pushed stays in the history even after it is removed."
            )),
            _ => None,
        }
    }
}
