//! `vault check` (CLI-022, VAULT-028) and `vault check --fix` (CLI-032): the names that would break
//! on another system, and renaming them through the routine of VAULT-016.

use super::{Ctx, Failure, Outcome};
use crate::cli::exit::Exit;
use crate::cli::parse::Invocation;
use crate::vault_check::Finding;
use serde_json::json;
use std::path::Path;

fn rel(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

/// List the findings of the check; ends 0 with none and 3 (partly done) with findings. With `--fix`
/// the names are renamed under the exclusive vault lock (CLI-013, CLI-032).
pub fn check(inv: &Invocation, ctx: &Ctx) -> Result<Outcome, Failure> {
    let vault = ctx.vault(None)?;
    let fix = inv.flag("fix");
    // a rename takes the lock before it looks, so that no window opens the vault between the two
    let lock = if fix { Some(ctx.exclusive_lock(&vault)?) } else { None };
    // the renames hold the lock on the vault's files too (SYNC-150): in the window the command waits in steps for a running job
    let tree = lock.as_ref().map(|l| l.tree(&ctx.cancel)).transpose()?;
    let findings = crate::vault_check::check(&vault, &ctx.cancel).map_err(|e| match e.kind() {
        std::io::ErrorKind::Interrupted => Failure::new(Exit::Interrupted, "interrupted"),
        _ => Failure::failed(format!("could not read {}: {e}", vault.display())),
    })?;
    if fix {
        let outcome = match tree.as_ref() {
            Some(tree) => rename_all(ctx, &vault, &findings, tree),
            None => Err(Failure::failed("the files of the vault are not held")),
        };
        drop(tree);
        drop(lock);
        return outcome;
    }
    let mut text = String::new();
    for f in &findings {
        let slash = if f.is_dir { "/" } else { "" };
        let to = f.proposed.as_ref().map(|n| format!(" -> {n}")).unwrap_or_default();
        text.push_str(&format!("{}{slash}: {}{to}\n", rel(&f.rel), f.reasons.join("; ")));
    }
    text.push_str(&match findings.len() {
        0 => "Every name in the vault is portable.".to_string(),
        1 => "1 name would break on another system.".to_string(),
        n => format!("{n} names would break on another system."),
    });
    let listed: Vec<_> = findings.iter().map(|f| json!({ "path": rel(&f.rel), "isDir": f.is_dir, "reasons": f.reasons, "proposed": f.proposed })).collect();
    let failed = findings.iter().map(|f| rel(&f.rel)).collect::<Vec<_>>();
    let exit = if findings.is_empty() { Exit::Done } else { Exit::Partly };
    Ok(Outcome { failed, exit: Some(exit), ..Outcome::new(text, json!({ "vault": vault, "findings": listed })) })
}

/// Rename what the check found, the deepest first so that a path above stays where it was, each to
/// its proposed name or the next free one (as the window's "Rename all" does). Ends 3 when a name could
/// not be fixed (no name fits, or the rename failed).
fn rename_all(ctx: &Ctx, vault: &Path, findings: &[Finding], tree: &crate::git::TreeGuard) -> Result<Outcome, Failure> {
    let mut v = crate::vault::Vault::open_existing(vault).map_err(|e| Failure::failed(format!("could not open {}: {e}", vault.display())))?;
    let mut todo: Vec<&Finding> = findings.iter().collect();
    todo.sort_by_key(|f| std::cmp::Reverse(f.rel.components().count()));
    let (mut text, mut renamed, mut failed, mut links) = (String::new(), Vec::new(), Vec::new(), 0);
    for f in todo {
        if ctx.cancel.is_cancelled() {
            return Err(Failure::new(Exit::Interrupted, "interrupted"));
        }
        let shown = rel(&f.rel);
        let Some(proposed) = f.proposed.as_deref() else {
            text.push_str(&format!("{shown}: no name fits; shorten the folders above it\n"));
            failed.push(shown);
            continue;
        };
        let parent = f.rel.parent().unwrap_or(Path::new(""));
        let taken: std::collections::HashSet<String> = std::fs::read_dir(vault.join(parent)).map(|d| d.flatten().map(|e| crate::vault::name_key(&e.file_name().to_string_lossy())).collect()).unwrap_or_default();
        let name = crate::vault_check::free_name(proposed, f.is_dir, |n| taken.contains(&crate::vault::name_key(n)));
        let to = parent.join(&name);
        // with the journal of VAULT-075, as in the window: one that is interrupted has its links finished when the vault is opened next
        let books = crate::vault_state::VaultData::load(vault).0.settings.book_folders();
        match v.rename_journaled(tree, &crate::vault::move_journal::default_base(), &books, &f.rel, &to, ctx.env.config.update_links_on_rename) {
            Ok(done) => {
                // a path that was worked out before is not to be trusted any more (SYNC-145)
                tree.moved();
                // PPL-067: the move made the values that wait for it follow; one that could not is tried again and told
                if let Err(e) = crate::people::waiting::moved(tree, vault, &books, &f.rel, &to) {
                    text.push_str(&format!("{shown}: the values that wait for it could not follow: {e}\n"));
                }
                links += done.changed.len();
                text.push_str(&format!("{shown} -> {}\n", rel(&to)));
                renamed.push(json!({ "from": shown, "to": rel(&to) }));
            }
            Err(e) => {
                text.push_str(&format!("{shown}: not renamed: {e}\n"));
                failed.push(shown);
            }
        }
    }
    let n = renamed.len();
    text.push_str(&format!("Renamed {n} {}", if n == 1 { "file or folder" } else { "files and folders" }));
    if links > 0 {
        text.push_str(&format!(", updated links in {links} file(s)"));
    }
    text.push('.');
    let exit = if failed.is_empty() { Exit::Done } else { Exit::Partly };
    Ok(Outcome { failed, exit: Some(exit), ..Outcome::new(text, json!({ "vault": vault, "renamed": renamed, "linksUpdated": links })) })
}

#[cfg(test)]
mod tests {
    use crate::actions::test_support::{cli, env};
    #[cfg(unix)]
    use crate::vault_lock::VaultLock;

    // spec: CLI-022
    #[test]
    fn cli_022_findings_are_listed_and_end_with_exit_3_and_none_with_0() {
        let d = test_dir::TestDir::new("cli-vault-check");
        std::fs::create_dir_all(d.join("v/.shale")).unwrap();
        std::fs::create_dir_all(d.join("v/Sub")).unwrap();
        std::fs::write(d.join("v/fine.md"), "x").unwrap();
        let vault = d.join("v");
        let at = vault.to_str().unwrap();
        let (code, out, err) = cli(&["vault", "check", "--vault", at], env(&d));
        assert_eq!((code, out.as_str(), err.as_str()), (0, "Every name in the vault is portable.\n", ""));
        let (long, deep) = ("x".repeat(201) + ".md", "y".repeat(201));
        std::fs::write(d.join("v/Sub").join(&long), "x").unwrap();
        std::fs::create_dir_all(d.join("v").join(&deep)).unwrap();
        let (code, out, err) = cli(&["vault", "check", "--vault", at], env(&d));
        assert_eq!((code, err.as_str()), (3, ""));
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 3, "{out}");
        assert!(lines.iter().any(|l| l.starts_with(&format!("Sub/{long}: ")) && l.contains(" -> ")), "{out}");
        assert!(lines.iter().any(|l| l.starts_with(&format!("{deep}/: "))), "a folder has a slash: {out}");
        assert_eq!(lines[2], "2 names would break on another system.");
        // json: the list, and the failed paths
        let (code, out, _) = cli(&["vault", "check", "--json", "--vault", at], env(&d));
        assert_eq!(code, 3);
        let doc: serde_json::Value = serde_json::from_str(&out).unwrap();
        let found = doc["result"]["outcome"]["findings"].as_array().unwrap();
        assert_eq!(found.len(), 2);
        assert!(found.iter().any(|f| f["path"] == format!("Sub/{long}").as_str() && f["isDir"] == false && f["proposed"].is_string()));
        assert_eq!(doc["result"]["failed"].as_array().unwrap().len(), 2);
        // the current folder is in a vault too
        let mut e = env(&d);
        e.cwd = vault.join("Sub");
        assert_eq!(cli(&["vault", "check"], e).0, 3);
    }

    // spec: CLI-032, VAULT-016, CLI-013
    // a note named with a colon cannot exist on Windows (it would be a stream of another file), so there is nothing to rename there
    #[cfg(unix)]
    #[test]
    fn cli_032_fix_renames_through_the_link_routine_under_the_exclusive_vault_lock() {
        let d = test_dir::TestDir::new("cli-vault-fix");
        std::fs::create_dir_all(d.join("v/.shale")).unwrap();
        let vault = d.join("v");
        let at = vault.to_str().unwrap();
        // a note with a name Windows refuses (a colon), and a note that links to it
        std::fs::write(vault.join("Plan: draft.md"), "text\n").unwrap();
        std::fs::write(vault.join("Index.md"), "see [[Plan: draft]]\n").unwrap();
        // a window has the vault open: busy, nothing renamed
        let window = VaultLock::acquire(&d.join("data"), &vault, true, None).unwrap().unwrap();
        let (code, out, err) = cli(&["vault", "check", "--fix", "--vault", at], env(&d));
        assert_eq!((code, out.as_str()), (6, ""));
        assert!(err.contains("is in use") && err.contains("--wait"), "{err}");
        assert!(vault.join("Plan: draft.md").exists());
        drop(window);
        // --dry-run is not offered
        assert_eq!(cli(&["vault", "check", "--fix", "--dry-run", "--vault", at], env(&d)).0, 2);
        let (code, out, err) = cli(&["vault", "check", "--fix", "--json", "--vault", at], env(&d));
        assert_eq!(code, 0, "{err}");
        let doc: serde_json::Value = serde_json::from_str(&out).unwrap();
        let o = &doc["result"]["outcome"];
        assert_eq!(o["renamed"].as_array().unwrap().len(), 1, "{out}");
        assert_eq!(o["renamed"][0]["from"], "Plan: draft.md");
        let to = o["renamed"][0]["to"].as_str().unwrap().to_string();
        assert!(vault.join(&to).is_file() && !vault.join("Plan: draft.md").exists(), "{to}");
        // the link follows the file (VAULT-016)
        let index = std::fs::read_to_string(vault.join("Index.md")).unwrap();
        assert!(!index.contains("Plan: draft") && index.contains(to.trim_end_matches(".md")), "{index}");
        assert_eq!(o["linksUpdated"], 1);
        // nothing is left to fix
        let (code, out, _) = cli(&["vault", "check", "--fix", "--vault", at], env(&d));
        assert_eq!((code, out.as_str()), (0, "Renamed 0 files and folders.\n"));
    }

    // spec: VAULT-075
    #[test]
    fn vault_075_a_fix_whose_journal_cannot_be_written_renames_nothing() {
        let d = test_dir::TestDir::new("cli-vault-fix-journal");
        std::fs::create_dir_all(d.join("v/.shale")).unwrap();
        let long = "x".repeat(210) + ".md";
        std::fs::write(d.join("v").join(&long), "x").unwrap();
        let at = d.join("v");
        let base = crate::vault::move_journal::default_base();
        let blocked = crate::vault::move_journal::block_for_test(&crate::vault::Vault::open(&at).unwrap(), &base);
        let (code, out, _) = cli(&["vault", "check", "--fix", "--vault", at.to_str().unwrap()], env(&d));
        std::fs::remove_file(blocked).unwrap();
        assert_eq!(code, 3, "{out}");
        assert!(at.join(&long).is_file(), "{out}");
    }

    // spec: CLI-032
    #[test]
    fn cli_032_a_path_that_is_too_long_is_fixed_by_a_shorter_name_and_a_failed_rename_is_partly_done() {
        let d = test_dir::TestDir::new("cli-vault-fix-deep");
        std::fs::create_dir_all(d.join("v/.shale")).unwrap();
        let folders = ["a".repeat(100), "b".repeat(100)].join("/");
        std::fs::create_dir_all(d.join("v").join(&folders)).unwrap();
        let long = format!("{}.md", "x".repeat(60));
        std::fs::write(d.join("v").join(&folders).join(&long), "x").unwrap();
        let at = d.join("v");
        let (code, out, err) = cli(&["vault", "check", "--fix", "--json", "--vault", at.to_str().unwrap()], env(&d));
        assert_eq!(code, 0, "{out}{err}");
        let doc: serde_json::Value = serde_json::from_str(&out).unwrap();
        let to = doc["result"]["outcome"]["renamed"][0]["to"].as_str().unwrap();
        assert!(to.len() <= 240 && at.join(to).is_file() && !at.join(&folders).join(&long).exists(), "{to}");
        // a rename that fails (the target is a folder that cannot be made: the file is gone meanwhile) is partly done
        let long2 = format!("{}.md", "y".repeat(210));
        std::fs::write(at.join(&long2), "y").unwrap();
        let findings = crate::vault_check::check(&at, &crate::busy::Cancel::default()).unwrap();
        assert_eq!(findings.len(), 1);
        std::fs::remove_file(at.join(&long2)).unwrap();
        let (world, global, say) = (env(&d), crate::cli::parse::Global::default(), |_: &str| {});
        let ctx = crate::actions::Ctx { env: &world, global: &global, say: &say, cancel: Default::default(), window: None };
        let tree = crate::git::TreeLock::for_vault(&crate::known_vaults::canonical(&at)).hold();
        let done = super::rename_all(&ctx, &at, &findings, &tree).unwrap();
        assert_eq!((done.exit(), done.failed.len()), (crate::cli::exit::Exit::Partly, 1), "{}", done.text);
        assert!(done.text.contains("not renamed"), "{}", done.text);
    }

    // spec: SYNC-150, CLI-013
    #[test]
    fn sync_150_a_command_takes_the_guard_of_the_vault_files_in_steps_and_gives_up_when_it_is_cancelled() {
        let d = test_dir::TestDir::new("cli-vault-tree");
        std::fs::create_dir_all(d.join("v/.shale")).unwrap();
        let vault = d.join("v");
        let (world, global, say) = (env(&d), crate::cli::parse::Global::default(), |_: &str| {});
        let cancel = crate::busy::Cancel::default();
        let ctx = crate::actions::Ctx { env: &world, global: &global, say: &say, cancel: cancel.clone(), window: None };
        let exclusive = ctx.exclusive_lock(&vault).unwrap();
        // the lock of the processes does not hold the files: it is free, the window's job holds them now
        assert!(!exclusive.tree_lock().is_held());
        let job = exclusive.tree_lock().hold();
        cancel.cancel();
        // the break: take the guard with `hold()` in `Exclusive::tree`, which never gives up
        assert!(exclusive.tree(&ctx.cancel).is_err(), "cancelled while the job holds the files");
        drop(job);
        let guard = exclusive.tree(&crate::busy::Cancel::default());
        assert!(guard.is_ok(), "free again");
        drop(guard);
        assert!(!exclusive.tree_lock().is_held(), "the lock is let go");
    }
}
