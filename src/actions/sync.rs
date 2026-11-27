//! `sync now` (CLI-034) and `sync status` (CLI-024): the sync of SYNC-013 run from the command
//! line under the vault lock, and what a sync would do, read without a git lock (CLI-014).

use super::lock::VaultLock;
use super::{Ctx, Failure, Outcome};
use crate::cli::exit::Exit;
use crate::gitsync::{self, TreeLock};
use serde_json::json;

fn commits(n: usize) -> String {
    format!("{n} commit{}", if n == 1 { "" } else { "s" })
}

/// Sync the vault as the window's **Sync now** does, in this process. It takes the vault lock
/// exclusive (CLI-013): while a window has the vault open, or another sync of it runs, it ends with
/// exit 6, or with `--wait` waits for the lock.
pub fn now(ctx: &Ctx) -> Result<Outcome, Failure> {
    let vault = ctx.vault(None)?;
    if !gitsync::is_repo(&vault) {
        return Err(Failure::failed(format!("{} is not a git repository: there is nothing to sync.", vault.display())));
    }
    let lock_failed = |e: std::io::Error| Failure::failed(format!("the lock of the vault could not be taken: {e}"));
    let mut lock = VaultLock::acquire(&ctx.env.data_dir, &vault, false, None).map_err(lock_failed)?;
    if lock.is_none() {
        if !ctx.global.wait {
            return Err(Failure::new(Exit::Busy, format!("{} is in use: a Shale window has it open or another sync of it runs. Use --wait to wait for it.", vault.display())));
        }
        (ctx.say)("the vault is in use; waiting for it");
        lock = VaultLock::acquire_until_cancelled(&ctx.env.data_dir, &vault, false, &ctx.cancel).map_err(lock_failed)?;
    }
    let Some(lock) = lock else { return Err(Failure::new(Exit::Interrupted, "interrupted while waiting for the vault")) };
    let settings = crate::vault_state::load::<crate::vault_state::VaultSettings>(&crate::vault_state::VaultData::settings_path(&vault)).value.sync;
    let opts = gitsync::Options { commit_prefix: settings.commit_prefix, commit_suffix: settings.commit_suffix, host: gitsync::host_name(), stamp: gitsync::stamp_now() };
    (ctx.say)(&format!("syncing {}", vault.display()));
    let report = gitsync::sync(&ctx.env.git, &vault, &opts, &TreeLock::default()).map_err(Failure::failed)?;
    drop(lock);
    let updated = report.changed.len() - report.conflicts.len();
    let data = json!({ "vault": vault, "committed": report.committed, "updated": updated, "conflicts": report.conflicts.len(), "remote": report.remote, "pushed": report.pushed });
    Ok(Outcome::new(report.summary(), data))
}

pub fn status(ctx: &Ctx) -> Result<Outcome, Failure> {
    let vault = ctx.vault(None)?;
    if !gitsync::is_repo(&vault) {
        return Ok(Outcome::new(format!("{} is not a git repository: a sync would not do anything.", vault.display()), json!({ "vault": vault, "repository": false })));
    }
    let s = gitsync::status::status(&ctx.env.git, &vault)?;
    let mut text = format!("{}: branch {}", vault.display(), s.branch.as_deref().unwrap_or("(none)"));
    match &s.remote {
        Some(url) => text.push_str(&format!(", remote {url}")),
        None => text.push_str(", no remote"),
    }
    text.push_str(&format!("\nA sync would commit {} changed file{}", s.changed, if s.changed == 1 { "" } else { "s" }));
    if s.remote.is_some() {
        match (s.ahead, s.behind) {
            (Some(a), Some(b)) => text.push_str(&format!(", push {} and fetch {} (as of the last fetch)", commits(a), commits(b))),
            _ => text.push_str(" and push the branch, which the remote does not have yet"),
        }
    }
    text.push('.');
    let data = json!({ "vault": vault, "repository": true, "branch": s.branch, "remote": s.remote, "changed": s.changed, "ahead": s.ahead, "behind": s.behind });
    Ok(Outcome::new(text, data))
}

#[cfg(test)]
mod tests {
    use crate::actions::lock::VaultLock;
    use crate::actions::test_support::{cli, env, git, hermetic_git};

    // spec: CLI-024
    #[test]
    fn cli_024_the_command_says_it_in_words_and_in_json() {
        let d = test_dir::TestDir::new("cli-sync-status");
        let (g, v, remote) = (hermetic_git(), d.join("v"), d.join("remote.git"));
        std::fs::create_dir_all(&v).unwrap();
        std::fs::create_dir_all(&remote).unwrap();
        git(&g, &remote, &["init", "--quiet", "--bare"]);
        git(&g, &v, &["init", "--quiet"]);
        std::fs::write(v.join("A.md"), "a\n").unwrap();
        git(&g, &v, &["add", "-A"]);
        git(&g, &v, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "--quiet", "-m", "a"]);
        git(&g, &v, &["remote", "add", "origin", remote.to_str().unwrap()]);
        git(&g, &v, &["push", "--quiet", "-u", "origin", "main"]);
        std::fs::write(v.join("B.md"), "b\n").unwrap();
        let at = v.to_str().unwrap();
        let world = || {
            let mut e = env(&d);
            e.git = hermetic_git();
            e
        };
        let (code, out, err) = cli(&["sync", "status", "--vault", at], world());
        assert_eq!((code, err.as_str()), (0, ""));
        assert!(out.contains("branch main, remote ") && out.contains("A sync would commit 1 changed file, push 0 commits and fetch 0 commits (as of the last fetch)."), "{out}");
        let (_, out, _) = cli(&["sync", "status", "--json", "--vault", at], world());
        let doc: serde_json::Value = serde_json::from_str(&out).unwrap();
        let o = &doc["result"]["outcome"];
        assert_eq!((&o["repository"], &o["branch"], &o["changed"], &o["ahead"], &o["behind"]), (&true.into(), &"main".into(), &1.into(), &0.into(), &0.into()));
        // a folder that is no repository
        let plain = d.join("plain");
        std::fs::create_dir_all(&plain).unwrap();
        let (code, out, _) = cli(&["sync", "status", "--vault", plain.to_str().unwrap()], world());
        assert_eq!(code, 0);
        assert!(out.contains("is not a git repository"), "{out}");
    }

    /// A vault with a bare remote, one commit pushed and one new file.
    fn vault_with_remote(d: &test_dir::TestDir) -> (std::path::PathBuf, std::path::PathBuf) {
        let (g, v, remote) = (hermetic_git(), d.join("v"), d.join("remote.git"));
        std::fs::create_dir_all(&v).unwrap();
        std::fs::create_dir_all(&remote).unwrap();
        git(&g, &remote, &["init", "--quiet", "--bare"]);
        git(&g, &v, &["init", "--quiet"]);
        std::fs::write(v.join("A.md"), "a\n").unwrap();
        git(&g, &v, &["add", "-A"]);
        git(&g, &v, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "--quiet", "-m", "a"]);
        git(&g, &v, &["remote", "add", "origin", remote.to_str().unwrap()]);
        git(&g, &v, &["push", "--quiet", "-u", "origin", "main"]);
        std::fs::write(v.join("B.md"), "b\n").unwrap();
        (v, remote)
    }

    fn world(d: &test_dir::TestDir) -> crate::actions::Env {
        let mut e = env(d);
        e.git = hermetic_git();
        e
    }

    // spec: CLI-034
    #[test]
    fn cli_034_sync_now_commits_pushes_and_says_what_it_did() {
        let d = test_dir::TestDir::new("cli-sync-now");
        let (v, remote) = vault_with_remote(&d);
        let (code, out, err) = cli(&["sync", "now", "--vault", v.to_str().unwrap()], world(&d));
        assert_eq!(code, 0, "{err}");
        assert!(out.contains("1 file(s) committed") && out.contains("up to date with the remote"), "{out}");
        assert!(err.contains("syncing "), "progress goes to stderr: {err}");
        let log = git(&hermetic_git(), &remote, &["log", "--format=%s", "main"]);
        assert!(log.lines().next().unwrap().contains("Sync from"), "the commit reached the remote: {log}");
        // nothing left to do the second time, and the JSON has the numbers
        let (code, out, _) = cli(&["sync", "now", "--json", "-q", "--vault", v.to_str().unwrap()], world(&d));
        assert_eq!(code, 0);
        let doc: serde_json::Value = serde_json::from_str(&out).unwrap();
        let o = &doc["result"]["outcome"];
        assert_eq!((&o["committed"], &o["updated"], &o["conflicts"], &o["remote"], &o["pushed"]), (&0.into(), &0.into(), &0.into(), &true.into(), &true.into()));
        // it takes no dry run
        let (code, _, err) = cli(&["sync", "now", "--dry-run", "--vault", v.to_str().unwrap()], world(&d));
        assert_eq!(code, 2, "{err}");
    }

    // spec: CLI-014, CLI-034
    #[test]
    fn cli_014_a_sync_from_the_command_line_does_not_need_the_instance_lock() {
        let d = test_dir::TestDir::new("cli-sync-now-instance");
        let (v, _remote) = vault_with_remote(&d);
        // a Shale runs: it holds the lock of the user
        let running = crate::instance::acquire(&d.join("data"), std::time::Duration::ZERO).unwrap().expect("the lock is free");
        let (code, _, err) = cli(&["sync", "now", "--vault", v.to_str().unwrap()], world(&d));
        assert_eq!(code, 0, "{err}");
        drop(running);
    }

    // spec: CLI-034
    #[test]
    fn cli_034_a_folder_that_is_no_repository_is_a_failure() {
        let d = test_dir::TestDir::new("cli-sync-now-plain");
        std::fs::create_dir_all(d.join("plain")).unwrap();
        let (code, out, err) = cli(&["sync", "now", "--vault", d.join("plain").to_str().unwrap()], world(&d));
        assert_eq!((code, out.as_str()), (1, ""));
        assert!(err.contains("is not a git repository"), "{err}");
    }

    // spec: CLI-013, CLI-034, CLI-003
    #[test]
    fn cli_013_a_vault_a_window_has_open_is_busy_for_sync_now_and_the_sync_waits_with_wait() {
        let d = test_dir::TestDir::new("cli-sync-now-busy");
        let (v, _remote) = vault_with_remote(&d);
        let at = v.to_str().unwrap();
        // the window: the vault lock, shared
        let window = VaultLock::acquire(&d.join("data"), &v, true, None).unwrap().unwrap();
        let (code, out, err) = cli(&["sync", "now", "--vault", at], world(&d));
        assert_eq!((code, out.as_str()), (6, ""));
        assert!(err.contains("is in use") && err.contains("--wait"), "{err}");
        assert!(std::fs::read_to_string(v.join("B.md")).is_ok(), "nothing was done");
        // with --wait it goes on when the window lets go
        let waiter = {
            let (args, env) = (["sync", "now", "--wait", "--vault", at].map(String::from), world(&d));
            std::thread::spawn(move || {
                let (mut out, mut err) = (Vec::new(), Vec::new());
                let code = crate::cli::run_in(&args, move || env, "0.9.0", &mut out, &mut err).unwrap();
                (code, String::from_utf8(err).unwrap())
            })
        };
        std::thread::sleep(std::time::Duration::from_millis(400));
        drop(window);
        let (code, err) = waiter.join().unwrap();
        assert_eq!(code, 0, "{err}");
        assert!(err.contains("waiting for it"), "{err}");
    }
}
