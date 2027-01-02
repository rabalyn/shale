//! `sync status` (CLI-024): what a sync would do, read without a git lock (CLI-014). `sync now` (CLI-034) is the
//! git sync add-on's action (`gitsync::action`).

use super::{Ctx, Failure, Outcome};
use crate::cli::parse::Invocation;
use crate::git;
use serde_json::json;

fn commits(n: usize) -> String {
    format!("{n} commit{}", if n == 1 { "" } else { "s" })
}

pub fn status(ctx: &Ctx) -> Result<Outcome, Failure> {
    let vault = ctx.vault(None)?;
    if !git::uses_repo(&vault) {
        return Ok(Outcome::new(format!("{} is not a git repository: a sync would not do anything.", vault.display()), json!({ "vault": vault, "repository": false })));
    }
    let s = git::status::status(&ctx.env.git, &vault)?;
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

/// `sync drop-folder` (SYNC-264): the drive inside the vault that is away is meant to go.
pub fn drop_folder(inv: &Invocation, ctx: &Ctx) -> Result<Outcome, Failure> {
    let vault = ctx.vault(None)?;
    let folder: std::path::PathBuf = std::path::Path::new(inv.arg(0).unwrap_or_default()).components().collect();
    git::drives::drop_folder(&vault, &folder)?;
    let name = git::names::show(&folder);
    Ok(Outcome::new(
        format!("\"{name}\" is meant to go: it is a folder like any other from now on, and the next sync takes the files that are not in it for deleted. Their versions stay in the history."),
        json!({ "vault": vault, "folder": name }),
    ))
}

#[cfg(test)]
mod tests {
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
}
