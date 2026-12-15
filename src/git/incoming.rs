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

use super::*;
use std::collections::BTreeSet;

fn names(bytes: &[u8]) -> Vec<String> {
    bytes.split(|b| *b == 0).map(|s| String::from_utf8_lossy(s).trim_start_matches('\n').to_string()).filter(|s| !s.is_empty()).collect()
}

/// A text with git's conflict markers (a line `<<<<<<< ` and a line `>>>>>>> `).
pub fn has_markers(bytes: &[u8]) -> bool {
    let text = String::from_utf8_lossy(bytes);
    text.lines().any(|l| l.starts_with("<<<<<<< ")) && text.lines().any(|l| l.starts_with(">>>>>>> "))
}

/// What a sync or an undo kept for the person.
#[derive(Debug, Default, PartialEq)]
pub struct Saved {
    /// (file, copy) of the texts kept as conflict copies in the vault.
    pub copies: Vec<(PathBuf, PathBuf)>,
    /// Files, in the git folder, that hold git's conflict markers and may hold what the person typed (absolute paths).
    pub shelved: Vec<PathBuf>,
}

fn tracked(git: &Git, vault: &Path, path: &str) -> Result<bool, String> {
    Ok(!git.ok(vault, args!["ls-files", "-z", "--", format!(":(literal){path}")])?.stdout.is_empty())
}

/// The paths the commit `theirs` brings that this device does not track at all (not in `HEAD`).
fn untracked_incoming(git: &Git, vault: &Path, theirs: &str) -> Result<Vec<String>, String> {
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
    let incoming = names(&listed.stdout);
    let mut known: BTreeSet<String> = BTreeSet::new();
    if head.is_some() {
        for chunk in incoming.chunks(100) {
            let mut a: Vec<OsString> = ["ls-files", "-z", "--"].iter().map(OsString::from).collect();
            a.extend(chunk.iter().map(|p| OsString::from(format!(":(literal){p}"))));
            let a: Vec<&OsStr> = a.iter().map(OsString::as_os_str).collect();
            known.extend(names(&git.ok(vault, &a)?.stdout));
        }
    }
    Ok(incoming.into_iter().filter(|p| !known.contains(p)).collect())
}

/// Place `items` (path inside, text) as a copy of `orig` (vault-relative; a file has one item with an empty path): at the first free
/// conflict name, or not at all when a copy with exactly this text exists already. Returns the copy's name, None for "exists already".
fn place_copy(vault: &Path, stamp: &str, orig: &str, items: &[(PathBuf, Vec<u8>)], also_taken: &dyn Fn(&Path) -> bool) -> Result<Option<PathBuf>, String> {
    let dest = |root: &Path, rel: &Path| if rel.as_os_str().is_empty() { root.to_path_buf() } else { root.join(rel) };
    let same = |root: &Path| {
        items.iter().all(|(rel, bytes)| {
            let d = vault.join(dest(root, rel));
            std::fs::symlink_metadata(&d).is_ok_and(|m| m.is_file()) && crate::fsutil::read(&d).ok().as_deref() == Some(bytes.as_slice())
        })
    };
    let root = conflict_name(Path::new(orig), stamp, |p| (std::fs::symlink_metadata(vault.join(p)).is_ok() && !same(p)) || also_taken(p));
    if same(&root) {
        return Ok(None);
    }
    for (rel, bytes) in items {
        let abs = crate::vault::write_path(vault, &vault.join(dest(&root, rel))).map_err(|e| e.to_string())?;
        if let Some(parent) = abs.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("could not make {}: {e}", parent.display()))?;
        }
        crate::fsutil::create_new(&abs, bytes).map_err(|e| format!("could not keep “{orig}” as a copy: {e}"))?;
    }
    Ok(Some(root))
}

/// The pairs (file, copy) of a placed copy.
fn pairs(orig: &str, root: &Path, items: &[(PathBuf, Vec<u8>)]) -> Vec<(PathBuf, PathBuf)> {
    items.iter().map(|(rel, _)| if rel.as_os_str().is_empty() { (PathBuf::from(orig), root.to_path_buf()) } else { (Path::new(orig).join(rel), root.join(rel)) }).collect()
}

/// A plain file's text; anything else (a link, a folder) or a failure to read is an error: the caller stops before git touches it.
fn read_plain(vault: &Path, rel: &str) -> Result<Vec<u8>, String> {
    let abs = vault.join(rel);
    let meta = std::fs::symlink_metadata(&abs).map_err(|e| format!("could not look at “{rel}”: {e}"))?;
    if !meta.is_file() {
        return Err(format!("“{rel}” is a link or something else than a file, and in the way of an incoming change; the sync stops so that nothing is replaced"));
    }
    crate::fsutil::read(&abs).map_err(|e| format!("could not read “{rel}” and so could not keep it before it is replaced: {e}"))
}

/// The files below a folder (vault-relative `folder`), as (path inside, text); a link or an unreadable file is an error.
fn files_below(vault: &Path, folder: &str, inside: &Path, out: &mut Vec<(PathBuf, Vec<u8>)>, tracked_below: &BTreeSet<String>) -> Result<(), String> {
    let dir = vault.join(folder).join(inside);
    for e in std::fs::read_dir(&dir).map_err(|e| format!("could not read the folder “{folder}”: {e}"))? {
        let e = e.map_err(|e| format!("could not read the folder “{folder}”: {e}"))?;
        let rel = inside.join(e.file_name());
        let full = format!("{folder}/{}", crate::vault::rel_to_string(&rel));
        let meta = std::fs::symlink_metadata(e.path()).map_err(|e| format!("could not look at “{full}”: {e}"))?;
        if meta.file_type().is_symlink() {
            return Err(format!("“{full}” is a link below a folder that an incoming file replaces; the sync stops so that nothing is replaced"));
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
/// (a folder to `Name (conflict …)`, `stamp` as in SYNC-008). Returns (file, copy) of each file made. A link, an unreadable file or any other doubt is an
/// error and nothing was replaced. The caller holds the tree lock. (On a file system that ignores case the incoming name finds the local
/// file whatever its case, so the same lookups apply.)
pub fn keep_clashing(git: &Git, vault: &Path, stamp: &str, theirs: &str) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    let mut made: Vec<(PathBuf, PathBuf)> = vec![];
    let mut roots: Vec<PathBuf> = vec![];
    for path in untracked_incoming(git, vault, theirs)? {
        let total = Path::new(&path).components().count();
        let mut at = PathBuf::new();
        for (i, c) in Path::new(&path).components().enumerate() {
            at.push(c);
            let last = i + 1 == total;
            let at_s = crate::vault::rel_to_string(&at);
            let meta = match std::fs::symlink_metadata(vault.join(&at)) {
                Ok(m) => m,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
                Err(e) => return Err(format!("could not look at “{at_s}”: {e}")),
            };
            if meta.is_dir() && !meta.file_type().is_symlink() {
                if !last {
                    continue;
                }
                // a local folder where an incoming file comes: every untracked file below it is kept
                let below: BTreeSet<String> = names(&git.ok(vault, args!["ls-files", "-z", "--", format!(":(literal){at_s}")])?.stdout).into_iter().collect();
                let mut items = vec![];
                files_below(vault, &at_s, Path::new(""), &mut items, &below)?;
                if !items.is_empty() {
                    let taken = |p: &Path| roots.iter().any(|r| r == p);
                    if let Some(root) = place_copy(vault, stamp, &at_s, &items, &taken)? {
                        made.extend(pairs(&at_s, &root, &items));
                        roots.push(root);
                    }
                }
                break;
            }
            if !last && tracked(git, vault, &at_s)? {
                break; // git's own conflict of a tracked file and a folder
            }
            // a plain file here: where a folder is needed it is in the way; as the path itself it is replaced
            let mine = read_plain(vault, &at_s)?;
            if last {
                let blob = git.ok(vault, args!["cat-file", "blob", format!("{theirs}:{path}")])?.stdout;
                if lfs::expand(git, vault, blob) == mine {
                    break;
                }
            }
            let items = vec![(PathBuf::new(), mine)];
            let taken = |p: &Path| roots.iter().any(|r| r == p);
            if let Some(root) = place_copy(vault, stamp, &at_s, &items, &taken)? {
                made.extend(pairs(&at_s, &root, &items));
                roots.push(root);
            }
            break;
        }
    }
    Ok(made)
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
            std::fs::create_dir_all(parent).map_err(|e| format!("could not make {}: {e}", parent.display()))?;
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
    for path in names(&listed.stdout) {
        if matches!(std::fs::symlink_metadata(vault.join(&path)), Err(e) if e.kind() == std::io::ErrorKind::NotFound) {
            continue;
        }
        let items = vec![(PathBuf::new(), read_plain(vault, &path)?)];
        let taken = |p: &Path| roots.iter().any(|r| r == p);
        if let Some(root) = place_copy(vault, stamp, &path, &items, &taken)? {
            made.extend(pairs(&path, &root, &items));
            roots.push(root);
        }
    }
    Ok(made)
}

/// The text of `spec` (`HEAD:path`, `<commit>:path`, `:0:path`), None when git has none.
fn blob(git: &Git, vault: &Path, spec: &str) -> Result<Option<Vec<u8>>, String> {
    let o = git.run(vault, args!["rev-parse", "--verify", "--quiet", spec])?;
    if !o.ok {
        return Ok(None);
    }
    Ok(Some(git.ok(vault, args!["cat-file", "blob", o.text()])?.stdout))
}

/// A file of the git folder's `shale-recovered/<stamp>/` for text with conflict markers.
fn shelve(git: &Git, vault: &Path, stamp: &str, rel: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    let dir = PathBuf::from(git.ok(vault, args!["rev-parse", "--absolute-git-dir"])?.text()).join("shale-recovered").join(stamp.replace([' ', ':', '/', '\\'], "-"));
    let dest = dir.join(rel);
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("could not make {}: {e}", parent.display()))?;
    }
    crate::fsutil::write_atomic(&dest, bytes).map_err(|e| format!("could not keep “{rel}” with its markers: {e}"))?;
    Ok(dest)
}

/// Before the working tree of an unfinished merge or rebase is reset (SYNC-124): every file that differs from `HEAD` and whose text is
/// none of the known ones (`HEAD`, the commits in `known`, what git staged) is something the person may have written. A text without
/// markers is written as a conflict copy **now**, on disk, a text with git's markers (it may hold typed text too) to the git folder
/// (`shelve`); then every source is read again and must still be what was kept. Any file that cannot be read, a link, or a file that
/// changed meanwhile is an error, and nothing was undone. The caller holds the tree lock and resets afterwards.
pub fn save_edits(git: &Git, vault: &Path, stamp: &str, known: &[&str]) -> Result<Saved, String> {
    let mut candidates = names(&git.ok(vault, args!["diff", "--name-only", "-z", "--no-renames", "HEAD"])?.stdout);
    candidates.extend(names(&git.ok(vault, args!["diff", "--name-only", "-z", "--diff-filter=U"])?.stdout));
    let candidates: BTreeSet<String> = candidates.into_iter().collect();
    let mut saved = Saved::default();
    let mut roots: Vec<PathBuf> = vec![];
    let mut sources: Vec<(String, Vec<u8>)> = vec![];
    for rel in candidates {
        if matches!(std::fs::symlink_metadata(vault.join(&rel)), Err(e) if e.kind() == std::io::ErrorKind::NotFound) {
            continue;
        }
        let now = read_plain(vault, &rel)?;
        let mut specs: Vec<String> = vec![format!("HEAD:{rel}"), format!(":0:{rel}")];
        specs.extend(known.iter().map(|c| format!("{c}:{rel}")));
        let mut is_known = false;
        for spec in &specs {
            if blob(git, vault, spec)?.as_deref() == Some(now.as_slice()) {
                is_known = true;
                break;
            }
        }
        if is_known {
            continue;
        }
        if has_markers(&now) {
            saved.shelved.push(shelve(git, vault, stamp, &rel, &now)?);
        } else {
            let items = vec![(PathBuf::new(), now.clone())];
            let taken = |p: &Path| roots.iter().any(|r| r == p);
            if let Some(root) = place_copy(vault, stamp, &rel, &items, &taken)? {
                saved.copies.extend(pairs(&rel, &root, &items));
                roots.push(root);
            }
        }
        sources.push((rel, now));
    }
    for (rel, kept) in &sources {
        if crate::fsutil::read(vault.join(rel)).ok().as_deref() != Some(kept.as_slice()) {
            return Err(format!("“{rel}” changed while it was being kept; nothing was undone, the next sync tries again"));
        }
    }
    Ok(saved)
}

/// A crash while git wrote the files of a merge, before it was a merge: a file with git's conflict markers that `HEAD`'s version does not
/// have goes to the git folder (`shelve`, reported) and is restored from `HEAD`; nothing else is touched (SYNC-124). The caller holds the tree lock.
pub fn restore_marker_files(git: &Git, vault: &Path, stamp: &str) -> Result<Saved, String> {
    let mut saved = Saved::default();
    for rel in names(&git.ok(vault, args!["diff", "--name-only", "-z", "--no-renames", "HEAD"])?.stdout) {
        if matches!(std::fs::symlink_metadata(vault.join(&rel)), Err(e) if e.kind() == std::io::ErrorKind::NotFound) {
            continue;
        }
        let now = read_plain(vault, &rel)?;
        let Some(head) = blob(git, vault, &format!("HEAD:{rel}"))? else { continue };
        if !has_markers(&now) || has_markers(&head) {
            continue;
        }
        saved.shelved.push(shelve(git, vault, stamp, &rel, &now)?);
        let abs = crate::vault::write_path(vault, &vault.join(&rel)).map_err(|e| e.to_string())?;
        crate::fsutil::write_atomic_in(vault, &abs, &head).map_err(|e| format!("could not restore “{rel}”: {e}"))?;
    }
    Ok(saved)
}
