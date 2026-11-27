//! `vault check` (CLI-022, VAULT-028): the names that would break on another system.

use super::{Ctx, Failure, Outcome};
use crate::cli::exit::Exit;
use serde_json::json;

/// List the findings of the check; ends 0 with none and 3 (partly done) with findings.
pub fn check(ctx: &Ctx) -> Result<Outcome, Failure> {
    let vault = ctx.vault(None)?;
    let findings = crate::vault_check::check(&vault, &ctx.cancel).map_err(|e| match e.kind() {
        std::io::ErrorKind::Interrupted => Failure::new(Exit::Interrupted, "interrupted"),
        _ => Failure::failed(format!("could not read {}: {e}", vault.display())),
    })?;
    let rel = |p: &std::path::Path| p.to_string_lossy().replace('\\', "/");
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

#[cfg(test)]
mod tests {
    use crate::actions::test_support::{cli, env};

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
}
