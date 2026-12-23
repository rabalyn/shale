//! `sync now` (CLI-034): the sync of SYNC-013 run from the command line under the vault lock. The git
//! sync add-on's action (EXT-071); `actions` only routes the command here. `sync status` reads without
//! a git lock and stays with the core (`actions::sync`).

use crate::actions::{Ctx, Failure, Outcome};
use crate::git;
use serde_json::json;

/// Sync the vault as the window's **Sync now** does, in this process. It takes the vault lock
/// exclusive (CLI-013): while a window has the vault open, or another sync of it runs, it ends with
/// exit 6, or with `--wait` waits for the lock.
pub fn now(ctx: &Ctx) -> Result<Outcome, Failure> {
    let vault = ctx.vault(None)?;
    if !git::uses_repo(&vault) {
        return Err(Failure::failed(format!("{} is not a git repository: there is nothing to sync.", vault.display())));
    }
    let lock = ctx.exclusive_lock(&vault)?;
    let vdata = crate::vault_state::VaultData::load(&vault).0;
    let private_folders = git::ignore::Sources::of(&vdata, &ctx.env.config).folders();
    let settings = vdata.settings.sync.clone();
    let opts = git::Options {
        commit_prefix: settings.commit_prefix,
        commit_suffix: settings.commit_suffix,
        host: git::host_name(),
        stamp: git::stamp_now(),
        holding: git::holding::Holding::of_config(&vdata, &ctx.env.config),
        private_folders,
        failed: Default::default(),
    };
    (ctx.say)(&format!("syncing {}", vault.display()));
    let report = super::sync(&ctx.env.git, &vault, &opts, &lock.tree_lock());
    // SYNC-153: said also when the sync failed afterwards
    for kept in git::staged::take_for(&vault) {
        (ctx.say)(&kept.words());
    }
    let report = report.map_err(|e| Failure::failed(super::names::said(&e)))?;
    drop(lock);
    Ok(outcome_of_report(&vault, &report))
}

/// What a finished sync of `vault` says: the same for the command in this process and for the window's own sync that
/// a command sent to the window waits for (CLI-035).
pub fn outcome_of_report(vault: &std::path::Path, report: &super::Report) -> Outcome {
    let updated = report.changed.len().saturating_sub(report.conflicts.len());
    let data = json!({ "vault": vault, "committed": report.committed, "updated": updated, "conflicts": report.conflicts.len(), "remote": report.remote, "pushed": report.pushed });
    Outcome::new(report.summary(), data)
}

#[cfg(test)]
mod tests {
    use crate::actions::test_support::{cli, env, git, hermetic_git};
    use crate::vault_lock::VaultLock;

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

    // spec: SYNC-153, CLI-034
    #[test]
    fn sync_153_sync_now_says_what_it_kept_of_the_staging_area() {
        let d = test_dir::TestDir::new("cli-sync-now-staged");
        let (v, _remote) = vault_with_remote(&d);
        std::fs::write(v.join("A.md"), "staged\n").unwrap();
        git(&hermetic_git(), &v, &["add", "A.md"]);
        std::fs::write(v.join("A.md"), "later\n").unwrap();
        let (code, _, err) = cli(&["sync", "now", "--vault", v.to_str().unwrap()], world(&d));
        assert_eq!(code, 0, "{err}");
        assert!(err.contains("git show refs/shale/staged/"), "{err}");
    }

    // spec: CLI-004, SYNC-145 (unix: a link to a folder needs no right there; Windows asks for one)
    #[cfg(unix)]
    #[test]
    fn cli_004_sync_now_works_for_a_vault_reached_through_a_link() {
        let d = test_dir::TestDir::new("cli-sync-now-link");
        let (v, _remote) = vault_with_remote(&d);
        let link = d.join("link");
        std::os::unix::fs::symlink(&v, &link).unwrap();
        let (code, out, err) = cli(&["sync", "now", "--vault", link.to_str().unwrap()], world(&d));
        assert_eq!(code, 0, "{out}{err}");
        assert!(git(&hermetic_git(), &v, &["status", "--porcelain"]).is_empty(), "committed: {out}{err}");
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
