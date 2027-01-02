//! What a deleted message leaves in the vault's own `.git` outside of every history, and what a run may never take from there (CHAT-590), against real `git`.

use super::purge_sync_tests::{head, red, secret_note, NOTE, OTHER_ROOM, SECRET};
use crate::git::history;
use crate::git::purge::*;
use crate::git::tests::{write, Env};
use crate::git::TreeLock;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// Git as the person runs it: outside of Shale, with a name for the commits.
fn git(env: &Env, dir: &Path, args: &[&str]) -> String {
    let mut c = crate::program::unconfined("git", crate::program::Why::TestOnly);
    c.arg("-C").arg(dir).args(["-c", "user.name=a", "-c", "user.email=a@x", "-c", "commit.gpgsign=false", "-c", "core.autocrlf=false"]).args(args);
    let o = c.envs(env.git.env.iter().cloned()).output().unwrap();
    assert!(o.status.success(), "{args:?}: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

/// A vault with a repository of its own. Its history has the note with the message taken out already, so the history itself is clean.
fn clean_vault(tag: &str) -> (Env, history::Repo) {
    let env = Env::new(&format!("purge-loose-{tag}"));
    let vault = env.vault("v", &env.bare());
    write(&vault, NOTE, &crate::note_rules::redact(&secret_note(), &red().event_id).unwrap());
    write(&vault, "Work.md", "work\n");
    git(&env, &vault, &["add", "-A"]);
    git(&env, &vault, &["commit", "-q", "-m", "start"]);
    let repo = history::locate(&env.git, &vault, &env.folder("data/history")).unwrap();
    assert!(repo.git_dir.is_none(), "the vault's own repository");
    (env, repo)
}

fn go(env: &Env, repo: &history::Repo) -> Outcome {
    run(repo, &env.opts("laptop"), &TreeLock::default(), &[red()], &Consent::No).unwrap()
}

/// A version of the note with the message and words of the person's own in another message.
fn version(k: usize) -> String {
    format!("{}\n\n#### 09:20 · ada:x\n\n*@ada:x*\n\nown words {k} ^m-{:016x}\n", secret_note().trim_end(), 0xb0 + k)
}

/// Writes `text` into the repository as `git add` does, with nothing that names it; returns its id.
fn write_blob(env: &Env, vault: &Path, text: &str) -> String {
    let file = env.root.join("object.txt");
    std::fs::write(&file, text).unwrap();
    git(env, vault, &["hash-object", "-w", "--no-filters", file.to_str().unwrap()])
}

/// Every object of the repository: id → kind.
fn objects(env: &Env, vault: &Path) -> BTreeMap<String, String> {
    let all = git(env, vault, &["cat-file", "--batch-all-objects", "--batch-check=%(objectname) %(objecttype)"]);
    all.lines().filter_map(|l| l.split_once(' ')).map(|(id, kind)| (id.to_string(), kind.to_string())).collect()
}

fn reasons(out: &Outcome) -> Vec<(Reason, usize)> {
    let Outcome::Left { remains, .. } = out else { panic!("something is left and said: {out:?}") };
    remains.iter().map(|r| (r.reason, r.versions)).collect()
}

// spec: CHAT-590
#[test]
fn chat_590_a_version_without_a_name_goes_and_what_the_person_wrote_beside_the_message_is_kept() {
    let (env, repo) = clean_vault("kept-words");
    let id = write_blob(&env, &repo.vault, &version(1));
    // the break: take the call of `loose::sweep` out of `purge::held_too`: the run says Clean and the text is still in `.git`
    assert_eq!(go(&env, &repo), Outcome::Clean);
    assert!(!objects(&env, &repo.vault).contains_key(&id));
    let all = git(&env, &repo.vault, &["cat-file", "--batch-all-objects", "--batch"]);
    // the break for this one: in `search::judge_loose` give `Run::new` no place to write (`None`)
    assert!(!all.contains(SECRET) && all.contains("own words 1"), "{all}");
}

// spec: CHAT-590
#[test]
fn chat_590_a_part_of_the_repository_that_is_missing_stops_every_removal_and_is_said() {
    let (env, repo) = clean_vault("missing");
    let id = write_blob(&env, &repo.vault, &version(1));
    // (a file of the branch, no note, whose text is not in the repository any more)
    write(&repo.vault, "work.txt", "a list\n");
    git(&env, &repo.vault, &["add", "-A"]);
    git(&env, &repo.vault, &["commit", "-q", "-m", "a list"]);
    let lost = git(&env, &repo.vault, &["rev-parse", "HEAD:work.txt"]);
    std::fs::remove_file(repo.vault.join(".git/objects").join(&lost[..2]).join(&lost[2..])).unwrap();
    // the break: in `loose::unnamed` take the output of a git that ended with an error too
    assert_eq!(reasons(&go(&env, &repo)), [(Reason::KeptByGit, 1)]);
    assert!(objects(&env, &repo.vault).contains_key(&id));
    assert_eq!(write_blob(&env, &repo.vault, "a list\n"), lost, "it is whole again");
    assert_eq!(go(&env, &repo), Outcome::Clean);
    assert!(!objects(&env, &repo.vault).contains_key(&id));
}

// spec: CHAT-590
#[test]
fn chat_590_while_another_git_is_at_work_nothing_is_removed_and_the_deletion_is_not_done() {
    let (env, repo) = clean_vault("at-work");
    git(&env, &repo.vault, &["worktree", "add", "-q", "-b", "other", "../linked"]);
    let id = write_blob(&env, &repo.vault, &version(1));
    let dot = repo.vault.join(".git");
    let linked = std::fs::read_dir(dot.join("worktrees")).unwrap().next().unwrap().unwrap().path();
    // the break: in `loose::not_at_work` leave out the index of the repository, or those of its worktrees
    for lock in [dot.join("index.lock"), linked.join("index.lock")] {
        std::fs::write(&lock, "").unwrap();
        let out = go(&env, &repo);
        assert!(matches!(&out, Outcome::HeldLeft { why, .. } if why.contains("another git program")), "{out:?}");
        std::fs::remove_file(&lock).unwrap();
        // one that starts while git looks; the break: in `loose::remove_unnamed` leave out the second `not_at_work`
        let late = lock.clone();
        let hook = on_point(move |p| {
            if p == Point::Unnamed {
                std::fs::write(&late, "").unwrap();
            }
            Ok(())
        });
        let out = go(&env, &repo);
        drop(hook);
        assert!(matches!(out, Outcome::HeldLeft { .. }), "{out:?}");
        std::fs::remove_file(&lock).unwrap();
        assert!(objects(&env, &repo.vault).contains_key(&id));
    }
    assert_eq!(go(&env, &repo), Outcome::Clean);
    assert!(!objects(&env, &repo.vault).contains_key(&id));
}

// spec: CHAT-590
#[test]
fn chat_590_a_version_that_the_person_adds_while_git_looks_stays_and_is_said() {
    // before git looks the index that was written says it, after it the time of the file does
    for point in [Point::Timed, Point::Unnamed] {
        added_at(point);
    }
}

fn added_at(point: Point) {
    let (env, repo) = clean_vault(&format!("added-{point:?}"));
    let id = write_blob(&env, &repo.vault, &version(1));
    write(&repo.vault, "Mine.md", &version(1));
    let (vault, vars) = (repo.vault.clone(), env.git.env.clone());
    let hook = on_point(move |p| {
        if p == point {
            let add = crate::program::unconfined("git", crate::program::Why::TestOnly).arg("-C").arg(&vault).args(["-c", "core.autocrlf=false", "add", "Mine.md"]).envs(vars.iter().cloned()).status();
            assert!(add.unwrap().success());
        }
        Ok(())
    });
    // the break: in `loose::remove_unnamed` leave out the comparison of the times: the index names a blob that is gone
    let out = go(&env, &repo);
    drop(hook);
    assert_eq!(reasons(&out), [(Reason::KeptByGit, 1)]);
    assert!(objects(&env, &repo.vault).contains_key(&id));
    git(&env, &repo.vault, &["fsck", "--no-dangling"]);
}

// spec: CHAT-590, CHAT-571
#[test]
fn chat_590_a_version_that_is_not_known_to_be_the_same_note_stays_and_is_said() {
    let (env, repo) = clean_vault("other-room");
    let front = head().split("---\n").nth(1).unwrap();
    let other = secret_note().replace(front, &format!("type: chat-archive\nnetwork: matrix\n{OTHER_ROOM}\n"));
    assert!(other.contains("!other:x") && other.contains(SECRET), "{other}");
    let id = write_blob(&env, &repo.vault, &other);
    // the break: in `search::judge_loose` take a version for the message's although it has a reason to stay
    assert_eq!(reasons(&go(&env, &repo)), [(Reason::OtherIdentity, 1)]);
    assert!(objects(&env, &repo.vault).contains_key(&id));
}

/// A small deterministic generator (xorshift): the same seed, the same run.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

/// The ids that a tree of the repository (of a commit that is reached or lost, or of a stash) or one of the two indexes names, asked without `git fsck`.
fn named(env: &Env, vault: &Path, linked: &Path) -> BTreeSet<String> {
    let trees = objects(env, vault).into_iter().filter(|(_, kind)| kind == "tree").map(|(id, _)| git(env, vault, &["ls-tree", &id]));
    // (`<mode> <kind> <id>\t<name>` of a tree, `<mode> <id> <stage>\t<name>` of an index)
    let of_trees: Vec<String> = trees.flat_map(|t| t.lines().filter_map(|l| l.split([' ', '\t']).nth(2).map(String::from)).collect::<Vec<_>>()).collect();
    let indexes = [vault, linked].map(|dir| git(env, dir, &["ls-files", "--stage"])).join("\n");
    of_trees.into_iter().chain(indexes.lines().filter_map(|l| l.split(' ').nth(1)).map(String::from)).collect()
}

// spec: CHAT-590, DATA-003
#[test]
fn chat_590_random_commits_stashes_and_worktrees_lose_nothing_but_the_nameless_versions_of_the_message() {
    // the break: in `loose::remove_unnamed` remove every blob of `found` (what a lost commit, a stash or the index of the other worktree names goes too), or let `loose::unnamed` ask with
    // `rev-list --objects --all --reflog --indexed-objects` instead of `fsck` (what only a lost commit names goes)
    const TEXTS: usize = 14;
    let (mut gone_in_all, mut named_in_all) = (0, 0);
    for seed in [3u64, 17, 91, 204] {
        let (env, repo) = clean_vault(&format!("random-{seed}"));
        let vault = &repo.vault;
        git(&env, vault, &["worktree", "add", "-q", "-b", "other", "../linked"]);
        let linked: PathBuf = vault.with_file_name("linked");
        let mut rng = Rng(seed.wrapping_mul(0x2545_F491_4F6C_DD1D) | 1);
        let mut log = vec![];
        for step in 0..24 {
            // a few texts only, so the same one often is both without a name and named
            let k = rng.below(TEXTS);
            let text = if rng.below(4) == 0 { format!("plain words {k}\n") } else { version(k) };
            let file = format!("S{step}.md");
            let op = rng.below(7);
            log.push((op, k));
            match op {
                0 | 1 => {
                    write_blob(&env, vault, &text);
                }
                2 => {
                    // added and taken out of the index again, as the personal-data check does it
                    write(vault, &file, &text);
                    git(&env, vault, &["add", "--", &file]);
                    git(&env, vault, &["rm", "-q", "--cached", "--", &file]);
                    std::fs::remove_file(vault.join(&file)).unwrap();
                }
                3 => {
                    // a commit that is lost, half of the time without a reflog that still knows it
                    write(vault, &file, &text);
                    git(&env, vault, &["add", "--", &file]);
                    git(&env, vault, &["commit", "-q", "-m", "lost"]);
                    git(&env, vault, &["reset", "-q", "--hard", "HEAD~1"]);
                    if rng.below(2) == 0 {
                        git(&env, vault, &["reflog", "expire", "--expire=now", "--expire-unreachable=now", "HEAD", "refs/heads/main"]);
                    }
                }
                4 => {
                    write(vault, "Work.md", &text);
                    git(&env, vault, &["stash", "push", "-q"]);
                    if rng.below(2) == 0 {
                        git(&env, vault, &["stash", "drop", "-q"]);
                    }
                }
                5 => {
                    write(&linked, &file, &text);
                    git(&env, &linked, &["add", "--", &file]);
                }
                _ => {
                    write(vault, &file, &format!("plain words of step {step}\n"));
                    git(&env, vault, &["add", "--", &file]);
                    git(&env, vault, &["commit", "-q", "-m", "kept"]);
                }
            }
        }
        let secret: BTreeSet<String> = (0..TEXTS).map(|k| write_blob(&env, vault, &version(k))).collect();
        let (before, names) = (objects(&env, vault), named(&env, vault, &linked));
        let stashes = git(&env, vault, &["stash", "list"]);
        let at = format!("seed {seed}, steps {log:?}");
        let out = go(&env, &repo);
        let after = objects(&env, vault);
        let gone: BTreeSet<String> = before.keys().filter(|id| !after.contains_key(*id)).cloned().collect();
        let nameless: BTreeSet<String> = secret.difference(&names).cloned().collect();
        assert_eq!(gone, nameless, "{at}: exactly the versions of the message that nothing names");
        let kept = secret.len() - nameless.len();
        if kept == 0 {
            assert_eq!(out, Outcome::Clean, "{at}");
        } else {
            assert_eq!(reasons(&out), [(Reason::KeptByGit, kept)], "{at}: what is left is said");
        }
        git(&env, vault, &["fsck", "--full", "--no-dangling"]);
        for (commit, _) in before.iter().filter(|(_, kind)| *kind == "commit") {
            git(&env, vault, &["rev-list", "--objects", commit]);
            git(&env, vault, &["archive", "--format=tar", "-o", env.root.join("lost.tar").to_str().unwrap(), commit]);
        }
        assert_eq!(git(&env, vault, &["stash", "list"]), stashes, "{at}");
        gone_in_all += nameless.len();
        named_in_all += kept;
    }
    assert!(gone_in_all >= 8 && named_in_all >= 8, "the runs had both kinds: {gone_in_all} nameless, {named_in_all} named");
}
