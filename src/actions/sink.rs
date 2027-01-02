//! `push <addon-id>/<sink-id> [--dry-run]` (EXT-133): one push of a sink of an add-on from the command line, the same run the button of Settings →
//! Publishing starts. Exit 0 done, 3 partly done, 1 failed, 4 no stored login, a refused login or an ended session (EXT-137). A login is stored
//! with `--password-stdin` or `--cookie-stdin` (one line from the standard input, into the keyring, never a file). For a sink whose manifest has a
//! `cli_alias` the same run is `publish <alias> [--dry-run]`, and `export <alias> <out> [--dry-run]` is the run in the mode `files`: the helper writes
//! what it would send into its output folder, the host copies it to `<out>`, and no network is read (EXT-133, EXT-141, CLI-040, CLI-041).

use super::{Ctx, Failure, Outcome};
use crate::cli::exit::Exit;
use crate::cli::parse::Invocation;
use crate::extension::app::AddonsApp;
use crate::extension::sink::{net, run};
use crate::publish_rules::rules;
use crate::sinks::{choose, links::Finder, plan::HashCache, settings, writeback};
use crate::vault::Vault;
use serde_json::json;
use shale_source_protocol::{LineLevel, SinkMode, SinkOutcome};

/// The version of the drawing of a diagram, which the plan hashes with the source (MERM-025): bump `mermaid::png::RENDERER_VERSION` whenever a diagram
/// would look different.
pub(crate) fn render_version() -> String {
    format!("mermaid-png v{}", crate::mermaid::png::RENDERER_VERSION)
}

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

/// [`render`] for the marks of the file list: whether a block can be drawn is what decides whether the note's tree has a `render` block, so it is asked once for each
/// source (and remembered, the drawing is the slow part) and the picture itself is left out, which the hash of the note's plan entry does not depend on.
pub(crate) fn render_probe(language: &str, source: &str) -> Option<(&'static str, Vec<u8>)> {
    static KNOWN: std::sync::Mutex<Option<std::collections::HashMap<String, Option<&'static str>>>> = std::sync::Mutex::new(None);
    let key = format!("{language}\0{}", crate::digest::sha256_hex(source.as_bytes()));
    let known = KNOWN.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(&key).copied());
    let format = known.unwrap_or_else(|| {
        let format = render(language, source).map(|(format, _)| format);
        KNOWN.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Default::default).insert(key, format);
        format
    });
    format.map(|f| (f, Vec::new()))
}

#[cfg(test)]
#[path = "sink_tests.rs"]
mod tests;

/// `<addon-id>/<sink-id>` as the two ids.
pub(crate) fn split_key(key: &str) -> Result<(&str, &str), Failure> {
    key.split_once('/').filter(|(a, s)| !a.is_empty() && !s.is_empty() && !s.contains('/')).ok_or_else(|| Failure::usage(format!("{key:?} is not <add-on>/<sink>, for example git/sync")))
}

fn stdin_line(what: &str) -> Result<String, Failure> {
    let mut line = String::new();
    std::io::stdin().read_line(&mut line).map_err(|e| Failure::failed(format!("the {what} could not be read ({e})")))?;
    Ok(line.trim_end_matches(['\n', '\r']).to_string())
}

/// `push <add-on>/<sink> [--dry-run] [--only <note>]… [--password-stdin] [--cookie-stdin]`.
pub fn push(inv: &Invocation, ctx: &Ctx) -> Result<Outcome, Failure> {
    let data_root = crate::userdirs::data_dir().ok_or_else(|| Failure::failed("this computer has no data folder"))?;
    push_with(&AddonsApp::real(data_root.clone()), &data_root, inv, ctx)
}

/// [`push`] over the add-ons `addons` and the data folder `data_root` (a test hands its own).
pub(crate) fn push_with(addons: &AddonsApp, data_root: &std::path::Path, inv: &Invocation, ctx: &Ctx) -> Result<Outcome, Failure> {
    let (addon, sink_id) = split_key(inv.arg(0).unwrap_or_default())?;
    run_sink(addons, data_root, (addon, sink_id), inv, ctx, None)
}

/// The sink whose manifest names `alias` as its `cli_alias`, of any installed add-on (one that is switched off is found too, so the message says how to
/// turn it on): its add-on id and its id (EXT-133).
pub(crate) fn alias_target(addons: &AddonsApp, alias: &str) -> Result<(String, String), Failure> {
    let all: Vec<String> = addons.installed().into_iter().map(|s| s.id).collect();
    addons
        .sink_list(&all)
        .into_iter()
        .find(|(_, decl)| decl.cli_alias.as_deref() == Some(alias))
        .map(|(addon, decl)| (addon, decl.id))
        .ok_or_else(|| Failure::usage(format!("{alias:?} is neither a command nor the alias of a sink of an add-on")))
}

/// `publish <alias> [--dry-run] [--password-stdin] [--cookie-stdin]`: the push of the sink that has the alias (EXT-133, CLI-041).
pub fn publish(inv: &Invocation, ctx: &Ctx) -> Result<Outcome, Failure> {
    let data_root = crate::userdirs::data_dir().ok_or_else(|| Failure::failed("this computer has no data folder"))?;
    publish_with(&AddonsApp::real(data_root.clone()), &data_root, inv, ctx)
}

pub(crate) fn publish_with(addons: &AddonsApp, data_root: &std::path::Path, inv: &Invocation, ctx: &Ctx) -> Result<Outcome, Failure> {
    let (addon, sink_id) = alias_target(addons, inv.arg(0).unwrap_or_default())?;
    run_sink(addons, data_root, (&addon, &sink_id), inv, ctx, None)
}

/// `export <alias> <out> [--dry-run]`: the run of the sink that has the alias in the mode `files`, its output copied to `<out>` (EXT-133, CLI-040).
pub fn export(inv: &Invocation, ctx: &Ctx) -> Result<Outcome, Failure> {
    let data_root = crate::userdirs::data_dir().ok_or_else(|| Failure::failed("this computer has no data folder"))?;
    export_with(&AddonsApp::real(data_root.clone()), &data_root, inv, ctx)
}

pub(crate) fn export_with(addons: &AddonsApp, data_root: &std::path::Path, inv: &Invocation, ctx: &Ctx) -> Result<Outcome, Failure> {
    let (addon, sink_id) = alias_target(addons, inv.arg(0).unwrap_or_default())?;
    let out = ctx.path(inv.arg(1).unwrap_or_default());
    run_sink(addons, data_root, (&addon, &sink_id), inv, ctx, Some(out))
}

/// One run of sink `sink_id` of `addon` (see the module): `export_to` is the folder of the mode `files`, none for a push.
fn run_sink(addons: &AddonsApp, data_root: &std::path::Path, (addon, sink_id): (&str, &str), inv: &Invocation, ctx: &Ctx, export_to: Option<std::path::PathBuf>) -> Result<Outcome, Failure> {
    let root = ctx.vault(None)?;
    let vault_settings = rules::read_settings(&root).map_err(Failure::failed)?;
    if !ctx.env.config.enabled_addons.iter().any(|e| e == addon) {
        return Err(Failure::failed(format!("{addon} is switched off: turn it on in Settings → Add-ons")));
    }
    let (decl, helper, caps) = addons.sink_target(addon, sink_id).map_err(Failure::failed)?;
    let mine = settings::read(&vault_settings, addon, sink_id);
    if !mine.enabled {
        return Err(Failure::failed(format!("{addon}/{sink_id} is off for this vault: switch it on in Settings → Add-ons → Publishing")));
    }
    for (flag, field) in [("password-stdin", "password"), ("cookie-stdin", "cookie")] {
        if inv.flag(flag) && !ctx.global.dry_run && export_to.is_none() {
            let line = stdin_line(field)?;
            net::store_secret(addon, &decl, field, &line).map_err(|why| Failure::new(Exit::SignIn, format!("the {field} was not kept: {why}")))?;
        }
    }
    // a login that is not stored is exit 4 before anything is read or started; an export reads no network and needs none
    if export_to.is_none() {
        if let Err(why) = net::net_account(addon, &decl, &mine.values) {
            let exit = if why.contains("no login is stored") || why.contains("no user name") { Exit::SignIn } else { Exit::Failed };
            return Err(Failure::new(exit, why));
        }
    }
    // the notes and the settings are read as one state of the vault (DATA-040); nothing is sent or written before that is proven
    let (built, mine) = ctx.one_state(&root, || {
        let vault_settings = rules::read_settings(&root)?;
        let mine = settings::read(&vault_settings, addon, sink_id);
        let vault = Vault::open_existing(&root).map_err(|e| Failure::failed(format!("could not open {}: {e}", root.display())))?;
        (ctx.say)("Choosing the notes…");
        let mut built = choose::build_with(&vault, &vault_settings, &mine, &decl, &render, choose::Docs { make: Some(&crate::sink_doc::make_json), render_version: &render_version(), overlay: None }, &mut HashCache::default())?;
        // XWIKI-185: the command line cannot ask: the links that would be plain text are warnings, and only what the rules choose is published
        let only_keys: Vec<String> = inv.opts.iter().filter(|(k, _)| *k == "only").filter_map(|(_, v)| v.clone()).collect();
        if export_to.is_none() {
            if let Some(finder) = Finder::new(&vault, &vault_settings, &mine, &decl) {
                let roots = if only_keys.is_empty() { finder.chosen_keys() } else { only_keys };
                built.warnings.extend(finder.plain_text_warnings(&vault, &roots));
            }
        }
        Ok((built, mine))
    })?;
    let (run_id, dirs) = run::RunDirs::new(data_root, addon, sink_id);
    let state = writeback::state_path(&root, addon, sink_id);
    let launcher = addons.sink_launcher(addon, helper, caps, vec![dirs.input(), state], vec![dirs.output()]).map_err(|e| Failure::failed(format!("the add-on cannot be started: {e}")))?;
    let mut job = run::Push::new(addon, decl.clone(), mine.values.clone(), root.clone(), built.plan, (run_id, dirs));
    job.dry_run = ctx.global.dry_run;
    // `--only <note>`, repeatable (EXT-151): the same keys the plan has, vault paths with `/`; a key that is no note of the plan is exit 1
    let only: Vec<String> = inv.opts.iter().filter(|(k, _)| *k == "only").filter_map(|(_, v)| v.clone()).collect();
    job.only = (!only.is_empty()).then_some(only);
    if let Some(out) = export_to {
        job.mode = SinkMode::Files;
        job.export_to = Some(out);
    }
    let report = run::push(launcher, job, &ctx.cancel, &|p| (ctx.say)(format!("{} {}", p.label, p.step.clone().unwrap_or_default()).trim())).map_err(Failure::failed)?;
    finish(&report, (built.chosen, built.held_back, built.warnings), ctx)
}

/// What the command says of a run that ended: the text, the data of `--json`, the lines that failed and the exit code (EXT-137).
fn finish(report: &run::Report, (chosen, held_back, warnings): (usize, usize, Vec<String>), ctx: &Ctx) -> Result<Outcome, Failure> {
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
    let data = json!({ "outcome": result.outcome.as_str(), "summary": result.summary, "counts": result.counts.iter().map(|c| json!({"label": c.label, "n": c.n})).collect::<Vec<_>>(), "chosen": chosen, "heldBack": held_back, "dryRun": ctx.global.dry_run, "cancelled": report.cancelled });
    let failed: Vec<String> = result.lines.iter().filter(|l| l.level == LineLevel::Error).map(|l| format!("{}{}", l.entry.as_ref().map(|e| format!("{e}: ")).unwrap_or_default(), l.text)).collect();
    if exit == Exit::SignIn {
        return Err(Failure::new(Exit::SignIn, result.summary.clone()));
    }
    if exit == Exit::Failed {
        return Err(Failure::failed(if result.summary.is_empty() { "the push failed".to_string() } else { result.summary.clone() }));
    }
    Ok(Outcome { text, data, warnings, failed, exit: Some(exit) })
}
