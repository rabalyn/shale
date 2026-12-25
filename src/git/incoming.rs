//! Files of this device that an incoming change would replace or remove without a word (#1379, SYNC-121, SYNC-126), and the saving
//! of the text a person may have written into files that git is about to reset (SYNC-124).
//!
//! git refuses to overwrite an untracked file that is not ignored, but it replaces an **ignored** one silently, in a fast-forward, a
//! merge, a rebase and a hard reset alike (the addons folder and the address books are ignored by default, SYNC-089). It does the same
//! when an incoming file needs the place of a local ignored **file** that is in its way as a folder (`priv` here, `priv/a.md` incoming), and when an
//! incoming file takes the place of a local ignored **folder** (`priv/` here with files, `priv` incoming). [`keep_clashing`] looks at the incoming
//! path and at every folder above it, copies what would go to a conflict copy next to it (a folder to a folder `Name (conflict …)` with the same
//! files) and stops with an error at any doubt (a link, a file that cannot be read): nothing is replaced then. Copies are made with
//! `fsutil::create_new` (never over anything, never through a link), and a copy that exists with the same text is not made again.

use super::names;
use super::*;
use std::collections::{BTreeMap, BTreeSet};

/// The one place of this module that makes a folder: callers have sent the path through `vault::write_path` (the vault's files) or it lies in the git folder.
fn make_folder(path: &Path) -> Result<(), String> {
    std::fs::create_dir_all(path).map_err(|e| format!("could not make {}: {e}", path.display()))
}

/// A text with git's conflict markers (a line `<<<<<<< ` and a line `>>>>>>> `).
pub fn has_markers(bytes: &[u8]) -> bool {
    let text = String::from_utf8_lossy(bytes);
    text.lines().any(|l| l.starts_with("<<<<<<< ")) && text.lines().any(|l| l.starts_with(">>>>>>> "))
}

/// The entries of the tree `commit` as path → (mode, object).
pub fn tree_entries(git: &Git, vault: &Path, commit: &str) -> Result<BTreeMap<PathBuf, (String, String)>, String> {
    let listed = git.ok(vault, args!["ls-tree", "-r", "-z", commit])?;
    let mut entries = BTreeMap::new();
    for entry in listed.stdout.split(|b| *b == 0).filter(|s| !s.is_empty()) {
        let (meta, path) = names::ls_entry(entry)?;
        let mut it = meta.split(' ');
        let (mode, _kind, oid) = (it.next().unwrap_or(""), it.next(), it.next().unwrap_or(""));
        entries.insert(path, (mode.to_string(), oid.to_string()));
    }
    Ok(entries)
}

/// What a sync or an undo kept for the person.
#[derive(Debug, Default, PartialEq)]
pub struct Saved {
    /// (file, copy) of the texts kept as conflict copies in the vault.
    pub copies: Vec<(PathBuf, PathBuf)>,
    /// Files, in the git folder, that hold git's conflict markers and may hold what the person typed (absolute paths).
    pub shelved: Vec<PathBuf>,
}

impl Saved {
    /// `error`, with where the texts with markers went: what was put away is told also when the rest failed.
    pub(crate) fn told(&self, error: String) -> String {
        match self.shelved.first() {
            Some(first) => format!("{error}; a text with conflict markers was kept in {}", first.display()),
            None => error,
        }
    }
}

fn tracked(git: &Git, vault: &Path, path: &Path) -> Result<bool, String> {
    Ok(!git.ok(vault, args!["ls-files", "-z", "--", names::literal(path)])?.stdout.is_empty())
}

/// The paths the commit `theirs` brings that this device does not track at all (not in `HEAD`). A name of the incoming tip that is not UTF-8 and that this system cannot hold
/// (`holds`, [`names::system_holds_any_name`]) is an error before anything is touched (SYNC-140): the listing is the one the clash look needs anyway, no extra git call.
fn untracked_incoming(git: &Git, vault: &Path, theirs: &str, holds: bool) -> Result<Vec<PathBuf>, String> {
    let head = rev(git, vault, "HEAD")?;
    let base = match &head {
        Some(h) => {
            let o = git.run(vault, args!["merge-base", h, theirs])?;
            o.ok.then(|| o.text())
        }
        None => None,
    };
    let listed = match &base {
        Some(b) => git.ok(vault, args!["diff", "--name-only", "-z", "--no-renames", "--diff-filter=AM", b, theirs])?,
        None => git.ok(vault, args!["ls-tree", "-r", "--name-only", "-z", theirs])?,
    };
    names::refuse_unholdable(&listed.stdout, holds)?;
    let incoming = names::paths(&listed.stdout)?;
    // SYNC-204: before any of them is looked at on the disk
    names::refuse_git_folder(&incoming)?;
    let mut known: BTreeSet<PathBuf> = BTreeSet::new();
    if head.is_some() {
        for chunk in incoming.chunks(100) {
            let mut a: Vec<OsString> = ["ls-files", "-z", "--"].iter().map(OsString::from).collect();
            a.extend(chunk.iter().map(|p| names::literal(p)));
            let a: Vec<&OsStr> = a.iter().map(OsString::as_os_str).collect();
            known.extend(names::paths(&git.ok(vault, &a)?.stdout)?);
        }
    }
    Ok(incoming.into_iter().filter(|p| !known.contains(p)).collect())
}

/// A copy of a local file or folder made before an incoming change replaces it.
#[derive(Clone, Debug, PartialEq)]
pub struct Kept {
    pub file: PathBuf,
    pub copy: PathBuf,
    /// Made by this call; false: a copy with the same text existed already (from an earlier try, any stamp) and is used again.
    pub new: bool,
}

impl Kept {
    pub fn pair(&self) -> (PathBuf, PathBuf) {
        (self.file.clone(), self.copy.clone())
    }
}

/// The (file, copy) pairs of all of `kept`, new or not (what an undo needs to put a replaced file back).
pub fn all_pairs(kept: &[Kept]) -> Vec<(PathBuf, PathBuf)> {
    kept.iter().map(Kept::pair).collect()
}

/// The (file, copy) pairs of the copies this call made (what the report names).
pub fn new_pairs(kept: &[Kept]) -> Vec<(PathBuf, PathBuf)> {
    kept.iter().filter(|k| k.new).map(Kept::pair).collect()
}

/// The names next to `orig` that are conflict copies of it, whatever the stamp: `Name (conflict …).ext`.
/// Compared without regard to case: on a file system that ignores case (Windows, macOS) another computer may have spelled the name otherwise, and a copy with
/// the same text is a copy whatever its spelling.
pub(crate) fn conflict_siblings(vault: &Path, orig: &Path) -> Vec<PathBuf> {
    let probe = conflict_name(orig, "", |_| false);
    let full = probe.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    // (the last one: `orig` may be a conflict copy itself, `Note (conflict …).md`)
    let (Some(open), Some(close)) = (full.rfind("(conflict "), full.rfind(')')) else { return vec![] };
    let (prefix, suffix) = (full[..open + "(conflict ".len()].to_lowercase(), full[close..].to_lowercase());
    let dir = orig.parent().unwrap_or(Path::new(""));
    let Ok(rd) = std::fs::read_dir(vault.join(dir)) else { return vec![] };
    let mut out: Vec<PathBuf> = rd
        .flatten()
        .filter_map(|e| {
            // (the name stays as the bytes it has: a sibling with a name that is not UTF-8 is found under it)
            let name = e.file_name();
            let lower = name.to_string_lossy().to_lowercase();
            // (`orig` itself never matches: the prefix is its whole stem and then " (conflict ", and `conflict_name` shortens nothing, so after its stem `orig` has "." or ends)
            (lower.len() > prefix.len() + suffix.len() && lower.starts_with(&prefix) && lower.ends_with(&suffix)).then(|| dir.join(name))
        })
        .collect();
    out.sort();
    out
}

/// Place `items` (path inside, text) as a copy of `orig` (vault-relative; a file has one item with an empty path): a copy with exactly this
/// text that exists next to it already, whatever its stamp, is used again (a sync that keeps failing makes no new copy each try); else at the first free
/// conflict name. Returns the copy's name and whether it was made now.
fn place_copy(vault: &Path, stamp: &str, orig: &Path, items: &[(PathBuf, Vec<u8>)], also_taken: &dyn Fn(&Path) -> bool) -> Result<(PathBuf, bool), String> {
    place_copy_except(vault, stamp, orig, items, also_taken, &|_| false)
}

/// [`place_copy`] that never answers "there already" with a sibling for which `not_this` is true: a copy that a later `reset --hard` replaces or deletes is no place for a text (#1432).
fn place_copy_except(vault: &Path, stamp: &str, orig: &Path, items: &[(PathBuf, Vec<u8>)], also_taken: &dyn Fn(&Path) -> bool, not_this: &dyn Fn(&Path) -> bool) -> Result<(PathBuf, bool), String> {
    let dest = |root: &Path, rel: &Path| if rel.as_os_str().is_empty() { root.to_path_buf() } else { root.join(rel) };
    let same = |root: &Path| {
        items.iter().all(|(rel, bytes)| {
            let d = vault.join(dest(root, rel));
            std::fs::symlink_metadata(&d).is_ok_and(|m| m.is_file()) && crate::fsutil::read(&d).ok().as_deref() == Some(bytes.as_slice())
        })
    };
    if let Some(existing) = conflict_siblings(vault, orig).into_iter().find(|p| !not_this(p) && same(p)) {
        return Ok((existing, false));
    }
    let root = conflict_name(orig, stamp, |p| std::fs::symlink_metadata(vault.join(p)).is_ok() || also_taken(p));
    for (rel, bytes) in items {
        let abs = crate::vault::write_path(vault, &vault.join(dest(&root, rel))).map_err(|e| e.to_string())?;
        if let Some(parent) = abs.parent() {
            make_folder(parent)?;
        }
        crate::fsutil::create_new(&abs, bytes).map_err(|e| format!("could not keep “{}” as a copy: {e}", names::show(orig)))?;
    }
    Ok((root, true))
}

/// The files of a placed copy.
fn kept_of(orig: &Path, root: &Path, items: &[(PathBuf, Vec<u8>)], new: bool) -> Vec<Kept> {
    items.iter().map(|(rel, _)| if rel.as_os_str().is_empty() { Kept { file: orig.to_path_buf(), copy: root.to_path_buf(), new } } else { Kept { file: orig.join(rel), copy: root.join(rel), new } }).collect()
}

/// A plain file's text; anything else (a link, a folder) or a failure to read is an error: the caller stops before git touches it.
pub(crate) fn read_plain(vault: &Path, rel: &Path) -> Result<Vec<u8>, String> {
    let abs = vault.join(rel);
    let shown = names::show(rel);
    let meta = std::fs::symlink_metadata(&abs).map_err(|e| format!("could not look at “{shown}”: {e}"))?;
    if !meta.is_file() {
        return Err(format!("“{shown}” is a link or something else than a file, and in the way of an incoming change; the sync stops so that nothing is replaced"));
    }
    crate::fsutil::read(&abs).map_err(|e| format!("could not read “{shown}” and so could not keep it before it is replaced: {e}"))
}

/// The files below a folder (vault-relative `folder`), as (path inside, text); a link or an unreadable file is an error.
fn files_below(vault: &Path, folder: &Path, inside: &Path, out: &mut Vec<(PathBuf, Vec<u8>)>, tracked_below: &BTreeSet<PathBuf>) -> Result<(), String> {
    let dir = vault.join(folder).join(inside);
    let shown_folder = names::show(folder);
    for e in std::fs::read_dir(&dir).map_err(|e| format!("could not read the folder “{shown_folder}”: {e}"))? {
        let e = e.map_err(|e| format!("could not read the folder “{shown_folder}”: {e}"))?;
        let rel = inside.join(e.file_name());
        let full = folder.join(&rel);
        let meta = std::fs::symlink_metadata(e.path()).map_err(|e| format!("could not look at “{}”: {e}", names::show(&full)))?;
        if meta.file_type().is_symlink() {
            return Err(format!("“{}” is a link below a folder that an incoming file replaces; the sync stops so that nothing is replaced", names::show(&full)));
        }
        if meta.is_dir() {
            files_below(vault, folder, &rel, out, tracked_below)?;
        } else if !tracked_below.contains(&full) {
            out.push((rel, read_plain(vault, &full)?));
        }
    }
    Ok(())
}

/// Before `theirs` is merged, fast-forwarded to or reset to: every untracked file of this vault that the incoming change would replace with
/// other content, or that is in its way (a file where a folder is needed, a folder where a file comes), is copied to `Name (conflict …).ext`
/// (a folder to `Name (conflict …)`, `stamp` as in SYNC-008). Returns each file kept, the copies that existed already included (`Kept::new`). A link, an unreadable file or any other doubt is an
/// error and nothing was replaced. The caller holds the tree lock. (On a file system that ignores case the incoming name finds the local
/// file whatever its case, so the same lookups apply.)
pub fn keep_clashing(git: &Git, vault: &Path, stamp: &str, theirs: &str) -> Result<Vec<Kept>, String> {
    keep_clashing_as(git, vault, stamp, theirs, names::system_holds_any_name())
}

/// [`keep_clashing`] for a system that does (`holds`) or does not hold a file name that is not UTF-8 (SYNC-140): the one that does not stops with words for the person
/// before anything is made or changed, when the incoming tip has such a name. Only the tip counts: a name that an older commit had and the tip has not does not stop it.
pub fn keep_clashing_as(git: &Git, vault: &Path, stamp: &str, theirs: &str, holds: bool) -> Result<Vec<Kept>, String> {
    let mut made: Vec<Kept> = vec![];
    let mut roots: Vec<PathBuf> = vec![];
    for path in untracked_incoming(git, vault, theirs, holds)? {
        let total = path.components().count();
        let mut at = PathBuf::new();
        for (i, c) in path.components().enumerate() {
            at.push(c);
            let last = i + 1 == total;
            let meta = match std::fs::symlink_metadata(vault.join(&at)) {
                Ok(m) => m,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
                Err(e) => return Err(format!("could not look at “{}”: {e}", names::show(&at))),
            };
            if meta.is_dir() && !meta.file_type().is_symlink() {
                if !last {
                    continue;
                }
                // a local folder where an incoming file comes: every untracked file below it is kept
                let below: BTreeSet<PathBuf> = names::paths(&git.ok(vault, args!["ls-files", "-z", "--", names::literal(&at)])?.stdout)?.into_iter().collect();
                let mut items = vec![];
                files_below(vault, &at, Path::new(""), &mut items, &below)?;
                if !items.is_empty() {
                    let taken = |p: &Path| roots.iter().any(|r| r == p);
                    let (root, new) = place_copy(vault, stamp, &at, &items, &taken)?;
                    made.extend(kept_of(&at, &root, &items, new));
                    roots.push(root);
                }
                break;
            }
            if !last && tracked(git, vault, &at)? {
                break; // git's own conflict of a tracked file and a folder
            }
            // a plain file here: where a folder is needed it is in the way; as the path itself it is replaced
            let mine = read_plain(vault, &at)?;
            if last {
                let blob = git.ok(vault, args!["cat-file", "blob", names::rev_path(theirs, &path)])?.stdout;
                if lfs::expand(git, vault, blob) == mine {
                    break;
                }
            }
            let items = vec![(PathBuf::new(), mine)];
            let taken = |p: &Path| roots.iter().any(|r| r == p);
            let (root, new) = place_copy(vault, stamp, &at, &items, &taken)?;
            made.extend(kept_of(&at, &root, &items, new));
            roots.push(root);
            break;
        }
    }
    Ok(made)
}

/// SYNC-143: the text `mine` of the file `rel` is kept as a conflict copy next to it unless it is exactly one of the `known` texts (what `HEAD` has under the names of its pair). `roots` are the copies
/// of this run (a name is never given twice). None: nothing to keep. The copy is made with the helpers of every other copy (never over anything, a copy with the same text is used again), and the caller removes
/// the file only after this returned.
pub fn keep_unless_known(vault: &Path, stamp: &str, rel: &Path, mine: Vec<u8>, known: &[Vec<u8>], roots: &mut Vec<PathBuf>) -> Result<Option<Kept>, String> {
    if known.contains(&mine) {
        return Ok(None);
    }
    let items = vec![(PathBuf::new(), mine)];
    let taken = |p: &Path| roots.iter().any(|r| r == p);
    let (root, new) = place_copy(vault, stamp, rel, &items, &taken)?;
    roots.push(root.clone());
    Ok(Some(Kept { file: rel.to_path_buf(), copy: root, new }))
}

/// After an undo that took an ignored file of this device out of its place (the merge had replaced it): every file of `kept` that is gone
/// under its own name is put back from its copy. A copy is never removed.
pub fn restore_kept(vault: &Path, kept: &[(PathBuf, PathBuf)]) -> Result<(), String> {
    for (orig, copy) in kept {
        let abs = vault.join(orig);
        if std::fs::symlink_metadata(&abs).is_ok() || !std::fs::symlink_metadata(vault.join(copy)).is_ok_and(|m| m.is_file()) {
            continue;
        }
        let abs = crate::vault::write_path(vault, &abs).map_err(|e| e.to_string())?;
        if let Some(parent) = abs.parent() {
            make_folder(parent)?;
        }
        crate::fsutil::copy_new(&vault.join(copy), &abs).map_err(|e| format!("could not put “{}” back: {e}", orig.display()))?;
    }
    Ok(())
}

/// Before `git reset --hard` (SYNC-126): the tracked files whose text differs from `HEAD` right now, because another program
/// or another computer on a shared folder wrote them after the sync committed everything, are copied to conflict copies. The
/// reset would put the commit's text over them. The caller holds the tree lock; a file that cannot be read is an error.
pub fn keep_edited(git: &Git, vault: &Path, stamp: &str) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    let listed = git.ok(vault, args!["diff", "--name-only", "-z", "--no-renames", "HEAD"])?;
    let mut made: Vec<(PathBuf, PathBuf)> = vec![];
    let mut roots: Vec<PathBuf> = vec![];
    for path in names::paths(&listed.stdout)? {
        if matches!(std::fs::symlink_metadata(vault.join(&path)), Err(e) if e.kind() == std::io::ErrorKind::NotFound) {
            continue;
        }
        let items = vec![(PathBuf::new(), read_plain(vault, &path)?)];
        let taken = |p: &Path| roots.iter().any(|r| r == p);
        let (root, new) = place_copy(vault, stamp, &path, &items, &taken)?;
        if new {
            made.extend(new_pairs(&kept_of(&path, &root, &items, true)));
        }
        roots.push(root);
    }
    Ok(made)
}

/// The text of `spec` (`HEAD:path`, `<commit>:path`, `:0:path`), None when git has none.
pub(crate) fn blob(git: &Git, vault: &Path, spec: &OsStr) -> Result<Option<Vec<u8>>, String> {
    let o = git.run(vault, args!["rev-parse", "--verify", "--quiet", spec])?;
    if !o.ok {
        return Ok(None);
    }
    Ok(Some(git.ok(vault, args!["cat-file", "blob", o.text()])?.stdout))
}

/// A file of the git folder's `shale-recovered/<stamp>/` for text with conflict markers. A link below the git folder is an error and is never
/// written through (SEC-047): the caller then leaves the text where it is.
pub(crate) fn shelve(git: &Git, vault: &Path, stamp: &str, rel: &Path, bytes: &[u8]) -> Result<PathBuf, String> {
    let git_dir = PathBuf::from(git.ok(vault, args!["rev-parse", "--absolute-git-dir"])?.text());
    shelve_in(&git_dir, stamp, rel, bytes)
}

/// [`shelve`] in the git folder `git_dir`.
pub(crate) fn shelve_in(git_dir: &Path, stamp: &str, rel: &Path, bytes: &[u8]) -> Result<PathBuf, String> {
    let dir = git_dir.join("shale-recovered").join(stamp.replace([' ', ':', '/', '\\'], "-"));
    let first = dir.join(rel);
    let kept = |e: std::io::Error| format!("could not keep “{}” with its markers: {e}", names::show(rel));
    if let Some(parent) = first.parent() {
        crate::fsutil::ensure_no_links(git_dir, parent).map_err(kept)?;
        make_folder(parent)?;
    }
    // a name that holds another text is never written over: the next free numbered name, `<path> 2`, `<path> 3`; the same text is reused
    let mut n = 1;
    loop {
        let dest = if n == 1 {
            first.clone()
        } else {
            let mut numbered = first.clone().into_os_string();
            numbered.push(format!(" {n}"));
            PathBuf::from(numbered)
        };
        crate::fsutil::ensure_no_links(git_dir, &dest).map_err(kept)?;
        match crate::fsutil::create_new(&dest, bytes) {
            Ok(()) => return Ok(dest),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                if crate::fsutil::read(&dest).ok().as_deref() == Some(bytes) {
                    return Ok(dest);
                }
                n += 1;
            }
            Err(e) => return Err(kept(e)),
        }
    }
}

/// The tree git's own merge of `ours` and `theirs` gives (what a merge without our person's hand would have written, conflict text with markers
/// included), None when this git cannot say (`merge-tree --write-tree` needs git 2.40).
pub(crate) fn merge_result_tree(git: &Git, vault: &Path, ours: &str, theirs: &str) -> Result<Option<String>, String> {
    let o = git.run(vault, args!["merge-tree", "--write-tree", "--allow-unrelated-histories", "-X", "no-renames", ours, theirs])?;
    // (exit 1 is a merge with conflicts: the tree is still the first line)
    let first = o.text().lines().next().unwrap_or("").trim().to_string();
    let hex = (first.len() == 40 || first.len() == 64) && first.bytes().all(|b| b.is_ascii_hexdigit());
    Ok(hex.then_some(first))
}

/// Before the working tree of an unfinished merge or rebase is reset (SYNC-124): every file that differs from `HEAD` and whose text is
/// none of the known ones (`HEAD`, the commits in `known`, and, for a merge of `merge_of` = (ours, theirs), what git's own merge gives) is
/// something the person may have written, and so is a text the person **staged** that is none of those either (`git add` of their own resolution)
/// and differs from the file. A text without markers is written as a conflict copy **now**, on disk; a text with git's markers (it may hold typed
/// text too) goes to the git folder (`shelve`). Then every file that was looked at, the known ones too, is read again and must still be what it was.
/// Any file that cannot be read, a link, or a file that changed meanwhile is an error, and nothing was undone. Without `merge_of`, or with a git that
/// cannot compute the merge, nothing staged counts as known. A text counts as "already copied" only by a conflict copy that is **not** itself one of the files looked at
/// (a staged new file, a clean merge's file: the reset replaces or deletes those), so the text survives the reset also then (#1432). The caller holds the tree lock and resets afterwards.
pub fn save_edits(git: &Git, vault: &Path, stamp: &str, known: &[&str], merge_of: Option<(&str, &str)>) -> Result<Saved, String> {
    // (the names are the bytes git gives, #1475: a file whose name is not UTF-8 is looked for under exactly that name, so what was typed in it is found and kept; a name that cannot be
    // read is an error here, before anything is undone)
    let mut candidates = names::paths(&git.ok(vault, args!["diff", "--name-only", "-z", "--no-renames", "HEAD"])?.stdout)?;
    candidates.extend(names::paths(&git.ok(vault, args!["diff", "--name-only", "-z", "--diff-filter=U"])?.stdout)?);
    candidates.extend(names::paths(&git.ok(vault, args!["diff", "--cached", "--name-only", "-z", "--no-renames", "HEAD"])?.stdout)?);
    let candidates: BTreeSet<PathBuf> = candidates.into_iter().collect();
    let tree = match merge_of {
        Some((ours, theirs)) => merge_result_tree(git, vault, ours, theirs)?,
        None => None,
    };
    let mut saved = Saved::default();
    let mut roots: Vec<PathBuf> = vec![];
    let mut seen: Vec<(PathBuf, Option<Vec<u8>>)> = vec![];
    // a candidate is a file that the reset replaces or deletes (a staged new file: a conflict copy of the person's own, or one that the merge brought): a text is never "already
    // there" in a sibling that is one (#1432), an extra copy is better than a lost one; compared without regard to case, as `conflict_siblings` does
    let is_candidate = |p: &Path| {
        let lower = names::show(p).to_lowercase();
        candidates.iter().any(|c| names::show(c).to_lowercase() == lower)
    };
    for rel in candidates.iter().cloned() {
        let mut specs: Vec<OsString> = vec![names::rev_path("HEAD", &rel)];
        specs.extend(known.iter().map(|c| names::rev_path(c, &rel)));
        specs.extend(tree.iter().map(|t| names::rev_path(t, &rel)));
        let mut known_texts: Vec<Vec<u8>> = vec![];
        for spec in &specs {
            if let Some(b) = blob(git, vault, spec)? {
                known_texts.push(b);
            }
        }
        let on_disk: Option<Vec<u8>> = if matches!(std::fs::symlink_metadata(vault.join(&rel)), Err(e) if e.kind() == std::io::ErrorKind::NotFound) { None } else { Some(read_plain(vault, &rel)?) };
        let staged = blob(git, vault, &names::rev_path(":0", &rel))?;
        // the texts to keep: the file's, and the staged one when it is neither known nor the file's
        let mut keep: Vec<Vec<u8>> = vec![];
        if let Some(now) = &on_disk {
            if !known_texts.contains(now) {
                keep.push(now.clone());
            }
        }
        if let Some(st) = &staged {
            if !known_texts.contains(st) && on_disk.as_ref() != Some(st) {
                keep.push(st.clone());
            }
        }
        for text in keep {
            if has_markers(&text) {
                saved.shelved.push(shelve(git, vault, stamp, &rel, &text)?);
            } else {
                let items = vec![(PathBuf::new(), text)];
                let taken = |p: &Path| roots.iter().any(|r| r == p);
                let (root, new) = place_copy_except(vault, stamp, &rel, &items, &taken, &is_candidate)?;
                if new {
                    saved.copies.extend(new_pairs(&kept_of(&rel, &root, &items, true)));
                }
                roots.push(root);
            }
        }
        seen.push((rel, on_disk));
    }
    for (rel, text) in &seen {
        let now = match std::fs::symlink_metadata(vault.join(rel)) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            _ => Some(read_plain(vault, rel)?),
        };
        if &now != text {
            return Err(format!("“{}” changed while the files were being looked at; nothing was undone, the next sync tries again", names::show(rel)));
        }
    }
    Ok(saved)
}

/// A crash while git wrote the files of a merge, before it was a merge: a file with git's conflict markers that `HEAD`'s version does not
/// have goes to the git folder (`shelve`, reported) and is restored from `HEAD`; nothing else is touched (SYNC-124). The caller holds the tree lock.
/// The file is replaced only while it still holds the text that was shelved (#1432, [`restore_marked`]).
#[cfg(all(test, unix))]
pub fn restore_marker_files(tree: &crate::git::TreeGuard, git: &Git, vault: &Path, stamp: &str) -> Result<Saved, String> {
    let mut saved = Saved::default();
    restore_marker_files_where(tree, git, vault, stamp, &|_| Ok(true), &mut saved)?;
    Ok(saved)
}

/// [`restore_marker_files`] for the files that `ours` says the call may have marked (SYNC-200), into `saved`.
pub(crate) fn restore_marker_files_where(tree: &crate::git::TreeGuard, git: &Git, vault: &Path, stamp: &str, ours: &dyn Fn(&Path) -> Result<bool, String>, saved: &mut Saved) -> Result<(), String> {
    for rel in names::paths(&git.ok(vault, args!["diff", "--name-only", "-z", "--no-renames", "HEAD"])?.stdout)? {
        if matches!(std::fs::symlink_metadata(vault.join(&rel)), Err(e) if e.kind() == std::io::ErrorKind::NotFound) {
            continue;
        }
        let now = read_plain(vault, &rel)?;
        let Some(head) = blob(git, vault, &names::rev_path("HEAD", &rel))? else { continue };
        if !has_markers(&now) || has_markers(&head) || !ours(&rel)? {
            continue;
        }
        restore_marked(tree, git, vault, stamp, &rel, (now, &head), saved)?;
    }
    Ok(())
}

/// The file `rel`, which holds `now` (a text with markers), gets `head`'s text, **only if it still holds the text that was shelved** (`vault::replace_file_bytes`).
/// Another program or the person may save it in between (#1432): then the file is read again; a text without markers is the person's resolution and is left
/// alone, a file that was deleted stays deleted, a text with markers is shelved too and the replace is tried again, at most `NOTE_TRIES` times in all, then it is an
/// error (the caller does not end the note of the merge, so the next sync tries again). A third version that the replace kept is a conflict copy in `saved`.
pub(crate) fn restore_marked(tree: &crate::git::TreeGuard, git: &Git, vault: &Path, stamp: &str, rel: &Path, (mut now, head): (Vec<u8>, &[u8]), saved: &mut Saved) -> Result<(), String> {
    for _ in 0..crate::vault::NOTE_TRIES {
        saved.shelved.push(shelve(git, vault, stamp, rel, &now)?);
        match crate::vault::replace_file_bytes(tree, vault, rel, &now, head) {
            Ok(crate::vault::BytesWrite::Written) => return Ok(()),
            Ok(crate::vault::BytesWrite::Changed { copy }) => saved.copies.extend(copy.map(|c| (rel.to_path_buf(), c))),
            // deleted meanwhile: it stays deleted
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(format!("could not restore “{}”: {e}", names::show(rel))),
        }
        if matches!(std::fs::symlink_metadata(vault.join(rel)), Err(e) if e.kind() == std::io::ErrorKind::NotFound) {
            return Ok(());
        }
        now = read_plain(vault, rel)?;
        if !has_markers(&now) {
            return Ok(());
        }
    }
    Err(format!("“{}” was changed by another program again and again while its text with markers was put away; it is still there, and the next sync tries again", names::show(rel)))
}
