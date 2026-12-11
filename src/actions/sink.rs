//! `push <addon-id>/<sink-id> [--dry-run]` (EXT-133): one push of a sink of an add-on from the command line, the same run the button of Settings →
//! Publishing starts. Exit 0 done, 3 partly done, 1 failed, 4 no stored login, a refused login or an ended session (EXT-137). A login is stored
//! with `--password-stdin` or `--cookie-stdin` (one line from the standard input, into the keyring, never a file).

use super::{Ctx, Failure, Outcome};
use crate::cli::exit::Exit;
use crate::cli::parse::Invocation;
use crate::extension::app::AddonsApp;
use crate::extension::sink::{net, run};
use crate::publish_rules::rules;
use crate::sinks::{choose, plan::HashCache, settings, writeback};
use crate::vault::Vault;
use serde_json::json;
use shale_source_protocol::{LineLevel, SinkOutcome};

/// What the host draws of a fenced block for a sink: a mermaid diagram as a picture on white (MERM-025), or nothing for another kind or a diagram
/// that cannot be drawn (the helper then writes the source, MERM-003).
pub(crate) fn render(language: &str, source: &str) -> Option<(&'static str, Vec<u8>)> {
    if language != "mermaid" {
        return None;
    }
    let list = crate::mermaid::export::draw(source).ok()?;
    let bytes = crate::mermaid::png::png_on_white(&list).ok()?;
    Some(("png", bytes))
}

#[cfg(test)]
#[path = "sink_tests.rs"]
mod tests;

/// `<addon-id>/<sink-id>` as the two ids.
pub(crate) fn split_key(key: &str) -> Result<(&str, &str), Failure> {
    key.split_once('/').filter(|(a, s)| !a.is_empty() && !s.is_empty() && !s.contains('/')).ok_or_else(|| Failure::usage(format!("{key:?} is not <add-on>/<sink>, for example xwiki/push")))
}

fn stdin_line(what: &str) -> Result<String, Failure> {
    let mut line = String::new();
    std::io::stdin().read_line(&mut line).map_err(|e| Failure::failed(format!("the {what} could not be read ({e})")))?;
    Ok(line.trim_end_matches(['\n', '\r']).to_string())
}

/// `push <add-on>/<sink> [--dry-run] [--password-stdin] [--cookie-stdin]`.
pub fn push(inv: &Invocation, ctx: &Ctx) -> Result<Outcome, Failure> {
    let data_root = crate::userdirs::data_dir().ok_or_else(|| Failure::failed("this computer has no data folder"))?;
    push_with(&AddonsApp::real(data_root.clone()), &data_root, inv, ctx)
}

/// [`push`] over the add-ons `addons` and the data folder `data_root` (a test hands its own).
pub(crate) fn push_with(addons: &AddonsApp, data_root: &std::path::Path, inv: &Invocation, ctx: &Ctx) -> Result<Outcome, Failure> {
    let (addon, sink_id) = split_key(inv.arg(0).unwrap_or_default())?;
    let root = ctx.vault(None)?;
    let vault_settings = rules::read_settings(&root).map_err(Failure::failed)?;
    if !ctx.env.config.enabled_addons.iter().any(|e| e == addon) {
        return Err(Failure::failed(format!("{addon} is switched off: turn it on in Settings → Add-ons")));
    }
    let (decl, helper, caps) = addons.sink_target(addon, sink_id).map_err(Failure::failed)?;
    let mine = settings::read(&vault_settings, addon, sink_id);
    if !mine.enabled {
        return Err(Failure::failed(format!("{addon}/{sink_id} is off for this vault: switch it on in Settings → Publishing")));
    }
    for (flag, field) in [("password-stdin", "password"), ("cookie-stdin", "cookie")] {
        if inv.flag(flag) && !ctx.global.dry_run {
            let line = stdin_line(field)?;
            net::store_secret(addon, &decl, field, &line).map_err(|why| Failure::new(Exit::SignIn, format!("the {field} was not kept: {why}")))?;
        }
    }
    // a login that is not stored is exit 4 before anything is read or started
    if let Err(why) = net::net_account(addon, &decl, &mine.values) {
        let exit = if why.contains("no login is stored") || why.contains("no user name") { Exit::SignIn } else { Exit::Failed };
        return Err(Failure::new(exit, why));
    }
    let vault = Vault::open(&root).map_err(|e| Failure::failed(format!("could not open {}: {e}", root.display())))?;
    (ctx.say)("Choosing the notes…");
    let built = choose::build_with(&vault, &vault_settings, &mine, &decl, &render, Some(&crate::sink_doc::make_json), &mut HashCache::default()).map_err(Failure::failed)?;
    let (run_id, dirs) = run::RunDirs::new(data_root, addon, sink_id);
    let state = writeback::state_path(&root, addon, sink_id);
    let launcher = addons.sink_launcher(addon, helper, caps, vec![dirs.input(), state], vec![dirs.output()]).map_err(|e| Failure::failed(format!("the add-on cannot be started: {e}")))?;
    let mut job = run::Push::new(addon, decl.clone(), mine.values.clone(), root.clone(), built.plan, (run_id, dirs));
    job.dry_run = ctx.global.dry_run;
    let report = run::push(launcher, job, &ctx.cancel, &|p| (ctx.say)(format!("{} {}", p.label, p.step.clone().unwrap_or_default()).trim())).map_err(Failure::failed)?;
    let result = &report.result;
    let mut text = result.summary.clone();
    for count in &result.counts {
        text.push_str(&format!("\n{}: {}", count.label, count.n));
    }
    for line in &result.lines {
        let level = match line.level {
            LineLevel::Error => "error",
            LineLevel::Warn => "warning",
            _ => "note",
        };
        text.push_str(&format!("\n{level}: {}{}", line.entry.as_ref().map(|e| format!("{e}: ")).unwrap_or_default(), line.text));
    }
    let exit = if report.cancelled {
        Exit::Interrupted
    } else {
        match result.outcome {
            SinkOutcome::Done => Exit::Done,
            SinkOutcome::Partly => Exit::Partly,
            SinkOutcome::Auth => Exit::SignIn,
            _ => Exit::Failed,
        }
    };
    let data = json!({ "outcome": result.outcome.as_str(), "summary": result.summary, "counts": result.counts.iter().map(|c| json!({"label": c.label, "n": c.n})).collect::<Vec<_>>(), "chosen": built.chosen, "heldBack": built.held_back, "dryRun": ctx.global.dry_run, "cancelled": report.cancelled });
    let failed: Vec<String> = result.lines.iter().filter(|l| l.level == LineLevel::Error).map(|l| format!("{}{}", l.entry.as_ref().map(|e| format!("{e}: ")).unwrap_or_default(), l.text)).collect();
    if exit == Exit::SignIn {
        return Err(Failure::new(Exit::SignIn, result.summary.clone()));
    }
    if exit == Exit::Failed {
        return Err(Failure::failed(if result.summary.is_empty() { "the push failed".to_string() } else { result.summary.clone() }));
    }
    Ok(Outcome { text, data, warnings: built.warnings, failed, exit: Some(exit) })
}
