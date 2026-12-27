//! A rename or move of which the new half stays on this computer must not send only the removal of the old half (SYNC-237, #1681):
//! the file would vanish on the other devices. Before the held files leave the index, every staged removal is matched against them,
//! and against the ignored files of this device (a file that was moved into a folder that is not synced, or that the person excluded).
//! When in doubt the removal waits: the server then keeps a file that was removed here, which loses nothing.

use super::*;
use std::collections::{BTreeMap, BTreeSet};

/// A removal that waits, with the file that stays here and stands for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeldRemoval {
    pub from: PathBuf,
    pub to: PathBuf,
}

fn name_of(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// A file name as a glob that matches only itself.
fn glob_escaped(name: &str) -> String {
    name.chars().flat_map(|c| matches!(c, '*' | '?' | '[' | ']' | '\\').then_some('\\').into_iter().chain([c])).collect()
}

/// (status, old blob, new blob, path) of the staged changes.
fn staged_raw(git: &Git, vault: &Path) -> Result<Vec<(char, String, String, PathBuf)>, String> {
    let o = git.ok(vault, args!["diff", "--cached", "--raw", "-z", "--no-abbrev", "--no-renames"])?;
    let mut out = vec![];
    let mut it = o.stdout.split(|b| *b == 0).filter(|s| !s.is_empty());
    while let (Some(meta), Some(path)) = (it.next(), it.next()) {
        let meta = String::from_utf8_lossy(meta);
        if let [_, _, old, new, status] = meta.trim().trim_start_matches(':').split_whitespace().collect::<Vec<_>>()[..] {
            out.push((status.chars().next().unwrap_or(' '), old.to_string(), new.to_string(), names::path_of(path)?));
        }
    }
    Ok(out)
}

/// Of the staged removals, those that must wait. Called while the index still holds the files of `held`.
pub fn find(git: &Git, vault: &Path, held: &[guard::Finding], private: &[String]) -> Result<Vec<HeldRemoval>, String> {
    let changes = staged_raw(git, vault)?;
    let removed: Vec<(&PathBuf, &String)> = changes.iter().filter(|c| c.0 == 'D').map(|c| (&c.3, &c.1)).collect();
    if removed.is_empty() {
        return Ok(vec![]);
    }
    let held_paths: BTreeSet<&PathBuf> = held.iter().filter(|f| !f.committed).map(|f| &f.at).collect();
    let mut found: BTreeMap<PathBuf, PathBuf> = BTreeMap::new();

    // 1. the same content, or (a new held file) the same name
    let added: BTreeSet<&PathBuf> = changes.iter().filter(|c| c.0 == 'A').map(|c| &c.3).collect();
    for (from, blob) in &removed {
        let to = held.iter().filter(|f| !f.committed).find(|f| f.blob == **blob || (added.contains(&f.at) && name_of(&f.at) == name_of(from)));
        if let Some(to) = to {
            found.insert((*from).clone(), to.at.clone());
        }
    }
    // 2. a rename that git sees, also with many changes
    if !held_paths.is_empty() {
        let o = git.ok(vault, args!["diff", "--cached", "--name-status", "-z", "-M20%", "-l0"])?;
        let mut it = o.stdout.split(|b| *b == 0).filter(|s| !s.is_empty());
        while let Some(status) = it.next() {
            let Some(first) = it.next() else { break };
            if !status.starts_with(b"R") && !status.starts_with(b"C") {
                continue;
            }
            let Some(second) = it.next() else { break };
            let (from, to) = (names::path_of(first)?, names::path_of(second)?);
            if status.starts_with(b"R") && held_paths.contains(&to) {
                found.entry(from).or_insert(to);
            }
        }
    }
    // 3. the ignored files of this device: all below the private folders (a moved file, by name or content), and any other with a removed name **and** its content
    let mut specs: Vec<OsString> = removed.iter().map(|(p, _)| format!(":(icase,glob)**/{}", glob_escaped(&name_of(p))).into()).collect();
    specs.extend(private.iter().map(|f| OsString::from(format!(":(icase,literal){f}"))));
    let mut ignored: BTreeSet<PathBuf> = BTreeSet::new();
    for chunk in specs.chunks(100) {
        let mut a: Vec<&OsStr> = ["ls-files", "-z", "--others", "--ignored", "--exclude-standard", "--"].iter().map(OsStr::new).collect();
        a.extend(chunk.iter().map(OsString::as_os_str));
        ignored.extend(names::paths(&git.ok(vault, &a)?.stdout)?);
    }
    // a removal of a file that is still in its place is no move: the person told git to stop tracking it (SYNC-093)
    for (from, _) in &removed {
        ignored.remove(*from);
    }
    let kept_private = |p: &Path| {
        let shown = names::show(p).to_lowercase();
        private.iter().any(|f| guard::in_folder(&shown, &f.to_lowercase()))
    };
    for (from, _) in &removed {
        if let Some(to) = ignored.iter().find(|p| kept_private(p) && name_of(p) == name_of(from)) {
            found.entry((*from).clone()).or_insert_with(|| to.clone());
        }
    }
    let left: Vec<(&PathBuf, &String)> = removed.iter().filter(|(p, _)| !found.contains_key(*p)).copied().collect();
    if !left.is_empty() {
        let all: Vec<&PathBuf> = ignored.iter().collect();
        for chunk in all.chunks(100) {
            let mut a: Vec<&OsStr> = vec![OsStr::new("hash-object"), OsStr::new("--")];
            a.extend(chunk.iter().map(|p| p.as_os_str()));
            let hashes = git.ok(vault, &a)?.text();
            for (path, hash) in chunk.iter().zip(hashes.lines()) {
                for (from, blob) in &left {
                    if blob.as_str() == hash.trim() {
                        found.entry((*from).clone()).or_insert_with(|| (*path).clone());
                    }
                }
            }
        }
    }
    Ok(found.into_iter().map(|(from, to)| HeldRemoval { from, to }).collect())
}

/// The staged removals of which a file that is in no commit yet looks like the other half: the same name, or the same content. For a commit of named paths only (a
/// snapshot, SYNC-245): the new place may be outside that commit, so [`find`] does not see it, and the removal alone must not reach the server. Call it when the new
/// files of the commit are in the index. Hidden files (the trash) are no new place. Reads only the files that are as long as a removed one.
/// Nothing waits in a repository without a remote: there is no server or other device that could lose the file, and no sync that would settle the removal later.
pub fn outside_the_commit(git: &Git, vault: &Path) -> Result<Vec<HeldRemoval>, String> {
    let removed: Vec<(PathBuf, String)> = staged_raw(git, vault)?.into_iter().filter(|c| c.0 == 'D').map(|c| (c.3, c.1)).collect();
    if removed.is_empty() || !has_remote(git, vault) {
        return Ok(vec![]);
    }
    let out = git.ok(vault, args!["ls-files", "-z", "--others", "--exclude-standard"])?;
    let mut new = names::paths(&out.stdout)?;
    new.retain(|p| !p.components().any(|c| c.as_os_str().to_string_lossy().starts_with('.')));
    let mut found = vec![];
    for (from, blob) in removed {
        let mut to = new.iter().find(|p| name_of(p) == name_of(&from)).cloned();
        if to.is_none() && !new.is_empty() {
            let size = git.ok(vault, args!["cat-file", "-s", blob.as_str()])?.text();
            for p in new.iter().filter(|p| vault.join(p).symlink_metadata().is_ok_and(|m| m.len().to_string() == size.trim())) {
                let mut a: Vec<&OsStr> = vec![OsStr::new("hash-object"), OsStr::new("--")];
                a.push(p.as_os_str());
                if git.ok(vault, &a)?.text().trim() == blob {
                    to = Some(p.clone());
                    break;
                }
            }
        }
        if let Some(to) = to {
            found.push(HeldRemoval { from, to });
        }
    }
    Ok(found)
}

/// Any remote, of any name; also when git cannot say.
fn has_remote(git: &Git, vault: &Path) -> bool {
    git.run(vault, args!["remote"]).map_or(true, |o| !o.ok || !o.text().is_empty())
}

/// Take the waiting removals out of the next commit (the files stay removed here).
pub fn hold_back(git: &Git, vault: &Path, removals: &[HeldRemoval]) -> Result<(), String> {
    for chunk in removals.chunks(100) {
        let mut a: Vec<OsString> = ["reset", "--quiet", "--"].iter().map(OsString::from).collect();
        a.extend(chunk.iter().map(|r| names::literal(&r.from)));
        let a: Vec<&OsStr> = a.iter().map(OsString::as_os_str).collect();
        git.ok(vault, &a)?;
    }
    Ok(())
}
