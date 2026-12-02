//! `export xwiki` and `publish xwiki` (CLI-040, CLI-041, XWIKI-041): the notes the vault's XWiki rules choose, as XWiki 2.1 pages in a
//! folder for a look, or pushed to the XWiki. The password is in the keyring (XWIKI-011); `--password-stdin` stores one read from the
//! standard input there, and `SHALE_XWIKI_PASSWORD` is used for a run when the keyring has none (a computer with no keyring).

use super::{Ctx, Failure, Outcome};
use crate::cli::exit::Exit;
use crate::cli::parse::Invocation;
use crate::secret::Secret;
use crate::site_export::rules;
use crate::vault::Vault;
use crate::xwiki_export::client::{Client, Kind};
use crate::xwiki_export::{plan, publish};
use serde_json::json;

fn open(ctx: &Ctx) -> Result<(std::path::PathBuf, Vault, crate::vault_state::VaultSettings), Failure> {
    let root = ctx.vault(None)?;
    let settings = rules::read_settings(&root).map_err(Failure::failed)?;
    let vault = Vault::open(&root).map_err(|e| Failure::failed(format!("could not open {}: {e}", root.display())))?;
    Ok((root, vault, settings))
}

/// `export xwiki <out> [--dry-run]`: the pages as files `<out>/<Space>/<Folder>/<Note>/WebHome.xwiki`, with their attachments beside them.
pub fn export(inv: &Invocation, ctx: &Ctx) -> Result<Outcome, Failure> {
    let (_, vault, settings) = open(ctx)?;
    let plan = plan::build(&vault, &settings).map_err(Failure::failed)?;
    let out = ctx.path(inv.arg(0).unwrap_or_default());
    let mut text = String::new();
    let mut attachments = 0;
    for p in &plan.pages {
        let dir = p.page.0.iter().fold(out.clone(), |d, part| d.join(crate::dokuwiki_import::names::file_name(part)));
        text.push_str(&format!("{}{}\n", if ctx.global.dry_run { "would write " } else { "" }, p.page.reference()));
        attachments += p.attachments.len();
        if ctx.global.dry_run {
            continue;
        }
        std::fs::create_dir_all(&dir).map_err(|e| Failure::failed(format!("{} could not be made ({e})", dir.display())))?;
        let file = dir.join("WebHome.xwiki");
        crate::fsutil::create_new(&file, format!("{}\n\n{}", p.title, p.content).as_bytes()).map_err(|e| Failure::failed(format!("{} could not be written ({e})", file.display())))?;
        for a in &p.attachments {
            crate::fsutil::copy_new(&a.file, &dir.join(crate::dokuwiki_import::names::file_name(&a.name))).map_err(|e| Failure::failed(format!("{} could not be copied ({e})", a.name)))?;
        }
    }
    text.push_str(&format!("{} page(s), {attachments} attachment(s){}.", plan.pages.len(), if ctx.global.dry_run { " would be written" } else { &format!(" written to {}", out.display()) }));
    let data = json!({ "space": plan.space, "pages": plan.pages.iter().map(|p| p.page.reference()).collect::<Vec<_>>(), "attachments": attachments, "heldBack": plan.held_back });
    Ok(Outcome { warnings: plan.warnings, ..Outcome::new(text, data) })
}

/// The password of the user: the keyring, else the environment of this run (XWIKI-011); never a file.
pub fn password_of(keyring: Option<Secret>, environment: Option<String>) -> Option<Secret> {
    keyring.filter(|s| !s.is_empty()).or_else(|| environment.filter(|e| !e.is_empty()).map(|e| Secret::new(&e)))
}

/// `publish xwiki [--dry-run] [--password-stdin]`.
pub fn publish(inv: &Invocation, ctx: &Ctx) -> Result<Outcome, Failure> {
    let (root, vault, settings) = open(ctx)?;
    let xw = &settings.xwiki;
    let plan = plan::build(&vault, &settings).map_err(Failure::failed)?;
    let url = xw.url.trim().trim_end_matches('/').to_string();
    if inv.flag("password-stdin") && !ctx.global.dry_run {
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).map_err(|e| Failure::failed(format!("the password could not be read ({e})")))?;
        let secret = line.trim_end_matches(['\n', '\r']);
        if secret.is_empty() || !crate::secrets::xwiki_store(&url, xw.user.trim(), secret) {
            return Err(Failure::new(Exit::SignIn, "the password could not be put into the keyring (is one running?); set SHALE_XWIKI_PASSWORD for this run instead"));
        }
    }
    let password = password_of(crate::secrets::xwiki_lookup(&url, xw.user.trim()), std::env::var("SHALE_XWIKI_PASSWORD").ok())
        .ok_or_else(|| Failure::new(Exit::SignIn, "no password for the XWiki is stored: run `shale publish xwiki --password-stdin` and type it (it goes into the keyring)"))?;
    let client = Client::new(&url, &xw.wiki, &xw.user, password).map_err(Failure::failed)?;
    let wiki = if xw.wiki.trim().is_empty() { "xwiki" } else { xw.wiki.trim() };
    let run = publish::Run { client: &client, root: &root, server: &url, wiki, dry_run: ctx.global.dry_run, cancel: &ctx.cancel, say: ctx.say };
    let o = publish::run(&plan, &run).map_err(|e| Failure::new(if e.kind == Kind::Login { Exit::SignIn } else { Exit::Failed }, e.message))?;
    let would = if ctx.global.dry_run { "would be " } else { "" };
    let mut text = format!("XWiki {} at {url}, space {}: {} {would}created, {} {would}changed, {} unchanged, {} attachment(s) {would}sent.\n", o.server_version, plan.space, o.created.len(), o.changed.len(), o.unchanged, o.attachments);
    for (page, why) in &o.refused {
        text.push_str(&format!("refused {page}: {why}\n"));
    }
    for (page, why) in &o.failed {
        text.push_str(&format!("failed {page}: {why}\n"));
    }
    for (page, note) in &o.orphans {
        text.push_str(&format!("stays in the XWiki, its note is gone: {page}{}\n", if note.is_empty() { String::new() } else { format!(" (was {note})") }));
    }
    if o.cancelled {
        text.push_str("Cancelled before the end.\n");
    }
    let data = json!({
        "serverVersion": o.server_version, "space": plan.space, "created": o.created, "changed": o.changed, "unchanged": o.unchanged, "attachments": o.attachments,
        "refused": o.refused.iter().map(|(p, w)| json!({"page": p, "why": w})).collect::<Vec<_>>(),
        "failed": o.failed.iter().map(|(p, w)| json!({"page": p, "why": w})).collect::<Vec<_>>(),
        "orphans": o.orphans.iter().map(|(p, _)| p).collect::<Vec<_>>(), "heldBack": plan.held_back, "dryRun": ctx.global.dry_run,
    });
    let failed: Vec<String> = o.refused.iter().chain(o.failed.iter()).map(|(p, w)| format!("{p}: {w}")).collect();
    let exit = if o.cancelled { Some(Exit::Interrupted) } else if failed.is_empty() { None } else { Some(Exit::Partly) };
    Ok(Outcome { text: text.trim_end().to_string(), data, warnings: plan.warnings, failed, exit })
}
