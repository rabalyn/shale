//! Building the new history of a rewrite and moving the refs to it (CHAT-446, CHAT-573).
//!
//! [`build`] makes the new blobs, trees and commits from what the search found; nothing points at them yet, and no ref is touched, so it needs no lock. [`move_refs`] moves
//! refs in **one transaction** (`git update-ref --stdin -z`: all or none). The temporary refs `refs/shale/purge/<n>` keep the new objects while no branch holds them: they are
//! outside `refs/heads`, `refs/tags`, `refs/remotes` and `refs/shale/staged` (`purge::REF_PREFIXES`), which is all that the search, the push and the fetch of Shale look at.

use super::control::check_cancel;
use super::{exec_ok, fix_key, os, text_of, Remain, Repo, Scan, Seen};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;

/// The folder of the temporary refs (below `refs/`, outside the branches, the tags, the remotes and the staged refs).
pub(super) const TEMP: &str = "refs/shale/purge";

/// A history that was built for the refs as they stood: nothing reaches it yet.
pub(super) struct Built {
    /// `(ref, commit)` as the search saw them
    pub seen: Vec<(String, String)>,
    /// old commit → new commit, of every commit that is new (those kept from an earlier try too)
    pub map: HashMap<String, String>,
    /// the signature of each new commit (what it was made from), to tell whether a later try may keep it
    pub sigs: HashMap<String, String>,
    /// how many commits were made in this try
    pub made: usize,
    /// what holds a block id and was not cleaned
    pub remains: Vec<Remain>,
    /// the blobs that held something of the deletions and are replaced or removed: (id, the name of its note or file as a person reads it)
    pub old_blobs: Vec<(String, String)>,
}

/// Commits of an earlier try: old commit → (new commit, its signature).
pub(super) type Reuse = HashMap<String, (String, String)>;

impl Built {
    /// What a later try may keep of this one.
    pub(super) fn reuse(&self) -> Reuse {
        self.map.iter().filter_map(|(old, new)| self.sigs.get(old).map(|s| (old.clone(), (new.clone(), s.clone())))).collect()
    }

    /// `(ref, old, new)` of the refs whose commit is new.
    pub(super) fn moves(&self) -> Vec<(String, String, String)> {
        self.seen.iter().filter_map(|(name, old)| self.map.get(old).map(|new| (name.clone(), old.clone(), new.clone()))).collect()
    }

    /// The new commits the refs will point at, each once.
    pub(super) fn new_tips(&self) -> Vec<String> {
        let tips: BTreeSet<String> = self.moves().into_iter().map(|(_, _, new)| new).collect();
        tips.into_iter().collect()
    }

    /// The commits of every ref now, each once.
    pub(super) fn old_tips(&self) -> Vec<String> {
        super::tips(&self.seen)
    }
}

/// The blobs of the replaced versions and of the removed files, each once, with the name of their note or file.
fn old_blobs_of(keys: &HashSet<(Vec<u8>, String)>, files: &BTreeSet<(Vec<u8>, String)>) -> Vec<(String, String)> {
    let all: BTreeSet<(String, String)> = keys.iter().chain(files.iter()).map(|(path, oid)| (oid.clone(), String::from_utf8_lossy(path).into_owned())).collect();
    all.into_iter().collect()
}

/// The new tree of a commit that holds something of the deletions: its notes with the new blobs, its files removed.
fn new_tree(repo: &Repo, c: &Seen, new_blob: &HashMap<(Vec<u8>, String), String>, env: &[(&str, String)]) -> Result<String, String> {
    exec_ok(repo, &["read-tree", &c.sha], env, None)?;
    // names go to git as bytes, NUL separated (`-z`): no quoting, no line break, no `"` that starts a name is read as a quoted one (#1483)
    let mut info: Vec<u8> = vec![];
    for n in &c.notes {
        if let Some(new) = new_blob.get(&fix_key(&n.path, &n.blob)) {
            info.extend(format!("{} {new}\t", n.mode).into_bytes());
            info.extend(&n.path);
            info.push(0);
        }
    }
    if !info.is_empty() {
        exec_ok(repo, &["update-index", "-z", "--index-info"], env, Some(info))?;
    }
    if !c.files.is_empty() {
        let list: Vec<u8> = c.files.iter().flat_map(|f| f.iter().copied().chain(std::iter::once(0))).collect();
        exec_ok(repo, &["update-index", "--force-remove", "-z", "--stdin"], env, Some(list))?;
    }
    Ok(text_of(&exec_ok(repo, &["write-tree"], env, None)?))
}

/// The commit `c` with the tree `tree` and the parents `parents`: author, committer, dates and message as they were.
fn new_commit(repo: &Repo, c: &Seen, tree: &str, parents: &[String]) -> Result<String, String> {
    let m = super::meta_of(repo, &c.sha)?;
    let env = [
        ("GIT_AUTHOR_NAME", m.author[0].clone()),
        ("GIT_AUTHOR_EMAIL", m.author[1].clone()),
        ("GIT_AUTHOR_DATE", m.author[2].clone()),
        ("GIT_COMMITTER_NAME", m.committer[0].clone()),
        ("GIT_COMMITTER_EMAIL", m.committer[1].clone()),
        ("GIT_COMMITTER_DATE", m.committer[2].clone()),
    ];
    let mut args = vec!["commit-tree", tree];
    for p in parents {
        args.extend(["-p", p.as_str()]);
    }
    Ok(text_of(&exec_ok(repo, &args, &env, Some(m.message))?))
}

/// What the build of the commits needs besides the commits: which are bad, the new blobs, the file of the index and the commits of an earlier try.
struct Plan<'a> {
    is_bad: &'a dyn Fn(&Seen) -> bool,
    new_blob: &'a HashMap<(Vec<u8>, String), String>,
    env: &'a [(&'a str, String)],
    reuse: &'a Reuse,
    /// what the deletions are (their digest): the same list makes the same texts
    key: &'a str,
}

/// What a commit is made from: its new parents, the new blobs of its notes, the files it loses and the deletions. Two tries make the same commit only from the same.
fn signature(plan: &Plan, c: &Seen, parents: &[String], bad: bool) -> String {
    let mut sig = format!("{}|{}", plan.key, parents.join(","));
    if bad {
        for n in &c.notes {
            if let Some(new) = plan.new_blob.get(&fix_key(&n.path, &n.blob)) {
                sig.push_str(&format!("|{}={new}", String::from_utf8_lossy(&n.path)));
            }
        }
        for f in &c.files {
            sig.push_str(&format!("|-{}", String::from_utf8_lossy(f)));
        }
    }
    sig
}

/// The commits of `commits` (parents first) that are bad or have a new parent, made new one after the other; the stop request is looked at between two commits.
fn rebuild(repo: &Repo, commits: &[Seen], plan: &Plan, built: &mut Built) -> Result<(), String> {
    for c in commits {
        check_cancel()?;
        let parents: Vec<String> = c.parents.iter().map(|p| built.map.get(p).cloned().unwrap_or_else(|| p.clone())).collect();
        let bad = (plan.is_bad)(c);
        if !bad && parents == c.parents {
            continue;
        }
        let sig = signature(plan, c, &parents, bad);
        if let Some((kept, _)) = plan.reuse.get(&c.sha).filter(|(_, was)| *was == sig) {
            // made in an earlier try from the same parents, texts, files and deletions
            built.map.insert(c.sha.clone(), kept.clone());
            built.sigs.insert(c.sha.clone(), sig);
            continue;
        }
        let tree = if bad { new_tree(repo, c, plan.new_blob, plan.env)? } else { text_of(&exec_ok(repo, &["rev-parse", &format!("{}^{{tree}}", c.sha)], &[], None)?) };
        let new = new_commit(repo, c, &tree, &parents)?;
        built.map.insert(c.sha.clone(), new);
        built.sigs.insert(c.sha.clone(), sig);
        built.made += 1;
    }
    Ok(())
}

/// Build the new history for the refs `refs` from what the search found (`scan`). The commits of `frozen` are never rewritten (a marker's, `adopt`), the commits of `reuse` (old →
/// new, made by an earlier try) are not made again. Nothing is moved; `map` is empty when no commit holds anything of the deletions. The index file of the build has its own name in
/// the git folder and is removed.
pub(super) fn build(repo: &Repo, scan: Scan, refs: &[(String, String)], frozen: Option<&HashSet<String>>, reuse: &Reuse, key: &str) -> Result<Built, String> {
    let Scan { commits, fixed, remains, file_blobs, .. } = scan;
    let keys: HashSet<(Vec<u8>, String)> = fixed.keys().cloned().collect();
    let is_bad = |c: &Seen| (!c.files.is_empty() || c.notes.iter().any(|n| keys.contains(&fix_key(&n.path, &n.blob)))) && !frozen.is_some_and(|f| f.contains(&c.sha));
    let mut built = Built { seen: refs.to_vec(), map: HashMap::new(), sigs: HashMap::new(), made: 0, remains, old_blobs: vec![] };
    if !commits.iter().any(&is_bad) {
        return Ok(built);
    }
    built.old_blobs = old_blobs_of(&keys, &file_blobs);
    // the new texts were written as the search made them: `fixed` holds the ids
    let new_blob = fixed;
    let gitdir = PathBuf::from(text_of(&repo.ok(&os(&["rev-parse", "--absolute-git-dir"]))?));
    let index = gitdir.join("shale-purge-index");
    let env = [("GIT_INDEX_FILE", index.to_string_lossy().into_owned())];
    let result = rebuild(repo, &commits, &Plan { is_bad: &is_bad, new_blob: &new_blob, env: &env, reuse, key }, &mut built);
    let _ = std::fs::remove_file(&index);
    result?;
    Ok(built)
}

/// Move refs in one transaction: `(ref, new, old)`; with an old id the ref must still be there (one that is not moves none of them), without one (`None`) it is set whatever it was.
pub(super) fn move_refs(repo: &Repo, moves: &[(&str, &str, Option<&str>)]) -> Result<(), String> {
    if moves.is_empty() {
        return Ok(());
    }
    // names are bytes, NUL separated (`-z`)
    let mut input: Vec<u8> = b"start\0".to_vec();
    for (name, new, old) in moves {
        input.extend(b"update ");
        input.extend(name.as_bytes());
        input.push(0);
        input.extend(new.as_bytes());
        input.push(0);
        input.extend(old.unwrap_or("").as_bytes());
        input.push(0);
    }
    input.extend(b"prepare\0commit\0");
    exec_ok(repo, &["update-ref", "--stdin", "-z"], &[], Some(input)).map(|_| ())
}

/// Make a temporary ref for each of `tips`, so that no collection takes the new objects.
pub(super) fn set_temp(repo: &Repo, tips: &[String]) -> Result<(), String> {
    for (i, tip) in tips.iter().enumerate() {
        repo.ok(&os(&["update-ref", &format!("{TEMP}/{i}"), tip]))?;
    }
    Ok(())
}

/// The temporary refs that are there, and the one of a media push that was cut off: it may hold commits with the deleted text.
pub(super) fn temp_refs(repo: &Repo) -> Result<Vec<String>, String> {
    let o = repo.ok(&os(&["for-each-ref", "--format=%(refname)", TEMP, crate::git::lfs::PUSHING]))?;
    Ok(String::from_utf8_lossy(&o.stdout).lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect())
}

/// Remove every temporary ref (none is fine).
pub(super) fn clear_temp(repo: &Repo) -> Result<(), String> {
    let names = temp_refs(repo)?;
    if names.is_empty() {
        return Ok(());
    }
    let mut input: Vec<u8> = b"start\0".to_vec();
    for n in &names {
        input.extend(b"delete ");
        input.extend(n.as_bytes());
        input.extend(b"\0\0");
    }
    input.extend(b"prepare\0commit\0");
    exec_ok(repo, &["update-ref", "--stdin", "-z"], &[], Some(input)).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::tests::Env;

    // spec: CHAT-573
    #[test]
    fn chat_573_the_refs_move_in_one_transaction_and_a_stale_one_moves_none() {
        // the break: in `move_refs` run one `update-ref` per ref instead of the one `--stdin` transaction (or leave out the `prepare` line): the first ref moves although the second one is stale
        let env = Env::new("purge-transaction");
        let dir = env.folder("repo");
        env.git(&dir, &["init", "--quiet"]);
        let commit = |msg: &str| {
            env.git(&dir, &["-c", "user.name=a", "-c", "user.email=a@x", "commit", "--quiet", "--allow-empty", "-m", msg]);
            env.git(&dir, &["rev-parse", "HEAD"])
        };
        let (a, b, c) = (commit("a"), commit("b"), commit("c"));
        env.git(&dir, &["branch", "one", &a]);
        env.git(&dir, &["branch", "two", &a]);
        let repo = crate::git::history::Repo { git: env.git.clone(), vault: dir.clone(), git_dir: None };
        // the second ref is not where the caller thinks it is: none moves
        let e = move_refs(&repo, &[("refs/heads/one", b.as_str(), Some(a.as_str())), ("refs/heads/two", b.as_str(), Some(c.as_str()))]);
        assert!(e.is_err());
        assert_eq!((env.git(&dir, &["rev-parse", "one"]), env.git(&dir, &["rev-parse", "two"])), (a.clone(), a.clone()), "a stale ref moves none");
        move_refs(&repo, &[("refs/heads/one", b.as_str(), Some(a.as_str())), ("refs/heads/two", c.as_str(), Some(a.as_str()))]).unwrap();
        assert_eq!((env.git(&dir, &["rev-parse", "one"]), env.git(&dir, &["rev-parse", "two"])), (b.clone(), c.clone()));
        // without an old id the ref is set whatever it was; the temporary refs are made and removed
        move_refs(&repo, &[("refs/heads/one", a.as_str(), None)]).unwrap();
        assert_eq!(env.git(&dir, &["rev-parse", "one"]), a);
        set_temp(&repo, &[b.clone(), c.clone()]).unwrap();
        assert_eq!(temp_refs(&repo).unwrap().len(), 2);
        assert!(env.git(&dir, &["for-each-ref", "refs/heads", "refs/tags", "refs/remotes"]).lines().all(|l| !l.contains("shale")));
        repo.ok(&os(&["update-ref", crate::git::lfs::PUSHING, "HEAD"])).unwrap();
        clear_temp(&repo).unwrap();
        assert!(repo.ok(&os(&["for-each-ref", "refs/shale"])).unwrap().stdout.is_empty());
        assert!(temp_refs(&repo).unwrap().is_empty());
        clear_temp(&repo).unwrap();
    }
}
