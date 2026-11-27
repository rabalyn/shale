//! What a sync of a vault would do, read without changing anything (`shale sync status`, CLI-024):
//! git runs with `--no-optional-locks`, so reading the state never takes the index lock that a
//! running sync of the window needs (CLI-014).

use super::{Git, REMOTE};
use std::ffi::OsStr;
use std::path::Path;

/// The state of a vault's repository.
#[derive(Debug, PartialEq, Eq)]
pub struct Status {
    /// the branch that is checked out (none: a detached head)
    pub branch: Option<String>,
    /// the address of `origin`, without a password (SEC-010)
    pub remote: Option<String>,
    /// the files with a change that a sync would commit
    pub changed: usize,
    /// the commits a sync would push, as of the last fetch (none: no remote branch known yet)
    pub ahead: Option<usize>,
    /// the commits a sync would fetch that the last fetch already saw
    pub behind: Option<usize>,
}

/// Read the state of `vault`, which must be a repository.
pub fn status(git: &Git, vault: &Path) -> Result<Status, String> {
    let run = |args: &[&str]| {
        let args: Vec<&OsStr> = ["--no-optional-locks"].iter().chain(args).map(OsStr::new).collect();
        git.run(vault, &args)
    };
    let branch = run(&["symbolic-ref", "--short", "-q", "HEAD"])?;
    let branch = branch.ok.then(|| branch.text()).filter(|b| !b.is_empty());
    let remote = super::remote_url(git, vault).map(|u| super::hide_passwords(&u));
    let changes = run(&["status", "--porcelain"])?;
    if !changes.ok {
        return Err(format!("git status: {}", changes.stderr));
    }
    let changed = changes.text().lines().count();
    let (mut ahead, mut behind) = (None, None);
    if let (Some(branch), Some(_)) = (&branch, &remote) {
        let range = format!("HEAD...refs/remotes/{REMOTE}/{branch}");
        let counts = run(&["rev-list", "--left-right", "--count", &range])?;
        if counts.ok {
            let mut n = counts.text().split_whitespace().filter_map(|n| n.parse::<usize>().ok()).collect::<Vec<_>>().into_iter();
            (ahead, behind) = (n.next(), n.next());
        }
    }
    Ok(Status { branch, remote, changed, ahead, behind })
}

#[cfg(test)]
mod tests {
    use super::super::tests::{write, Env};
    use super::*;

    // spec: CLI-024
    #[test]
    fn cli_024_the_status_counts_what_a_sync_would_commit_push_and_fetch() {
        let env = Env::new("status");
        let remote = env.bare();
        let v = env.vault("v", &remote);
        write(&v, "A.md", "a\n");
        env.sync(&v);
        let s = status(&env.git, &v).unwrap();
        assert_eq!((s.branch.as_deref(), s.changed, s.ahead, s.behind), (Some("main"), 0, Some(0), Some(0)), "{s:?}");
        assert!(s.remote.is_some());
        write(&v, "B.md", "b\n");
        write(&v, "A.md", "changed\n");
        assert_eq!(status(&env.git, &v).unwrap().changed, 2);
        // a commit that is not pushed yet
        env.git(&v, &["add", "-A"]);
        env.git(&v, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "--quiet", "-m", "x"]);
        let s = status(&env.git, &v).unwrap();
        assert_eq!((s.changed, s.ahead, s.behind), (0, Some(1), Some(0)));
    }

    // spec: CLI-024
    #[test]
    fn cli_024_a_repository_without_a_remote_has_no_counts_and_the_password_of_an_address_is_hidden() {
        let env = Env::new("status-plain");
        let v = env.folder("plain");
        env.git(&v, &["init", "--quiet"]);
        let s = status(&env.git, &v).unwrap();
        assert_eq!((s.remote, s.ahead, s.behind, s.changed), (None, None, None, 0));
        env.git(&v, &["remote", "add", "origin", "https://me:secret@example.org/r.git"]);
        let s = status(&env.git, &v).unwrap();
        let url = s.remote.unwrap();
        assert!(url.contains("example.org") && !url.contains("secret"), "{url}");
        assert_eq!(s.ahead, None, "the remote branch was never fetched");
    }

    // spec: CLI-014
    #[test]
    fn cli_014_the_status_changes_nothing_in_the_repository() {
        let env = Env::new("status-readonly");
        let v = env.folder("ro");
        env.git(&v, &["init", "--quiet"]);
        write(&v, "A.md", "a\n");
        let index = v.join(".git/index");
        assert!(!index.exists());
        status(&env.git, &v).unwrap();
        assert!(!index.exists(), "no index was written to refresh it");
        assert!(!v.join(".git/index.lock").exists());
    }
}
