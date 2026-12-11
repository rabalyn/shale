//! `export xwiki` and `publish xwiki` (CLI-040, CLI-041, XWIKI-041): the notes the vault's XWiki rules choose, as XWiki 2.1 pages in a
//! folder for a look, or pushed to the XWiki. The password is in the keyring (XWIKI-011); `--password-stdin` stores one read from the
//! standard input there, and `SHALE_XWIKI_PASSWORD` is used for a run when the keyring has none (a computer with no keyring). A vault whose
//! login is the browser session (XWIKI-047) takes the pasted cookies the same way: `--cookie-stdin` and `SHALE_XWIKI_COOKIE`.

use super::{Ctx, Failure, Outcome};
use crate::cli::exit::Exit;
use crate::cli::parse::Invocation;
use crate::publish_rules::rules;
use crate::vault::Vault;
use crate::xwiki_export::client::{Client, Kind};
use crate::xwiki_export::job::{clean_cookie, password_of};
use crate::xwiki_export::login::{self, LoginKind};
use crate::xwiki_export::{plan, publish};
use serde_json::json;

fn open(ctx: &Ctx) -> Result<(std::path::PathBuf, Vault, crate::vault_state::VaultSettings), Failure> {
    let root = ctx.vault(None)?;
    let settings = rules::read_settings(&root).map_err(Failure::failed)?;
    let vault = Vault::open(&root).map_err(|e| Failure::failed(format!("could not open {}: {e}", root.display())))?;
    Ok((root, vault, settings))
}

/// The notes the rules choose that are outside the home folder (XWIKI-053), as vault paths.
fn outside_of(plan: &plan::Plan) -> Vec<String> {
    plan.outside.iter().map(|p| crate::vault::rel_to_string(p)).collect()
}

/// A line that says how many chosen notes are outside the home folder and so not pushed: empty when none.
fn outside_line(plan: &plan::Plan) -> String {
    match plan.outside.len() {
        0 => String::new(),
        n => format!("\n{n} chosen note(s) outside the XWiki home folder, not pushed: {}", outside_of(plan).join(", ")),
    }
}

/// A name that is a file name on every system (DEV-049): no character Windows forbids, no trailing dot or space, no reserved device name;
/// never empty.
fn file_name(raw: &str) -> String {
    let mut name: String = raw.chars().map(|c| if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') { '_' } else { c }).collect();
    name = name.trim_matches(|c| c == ' ' || c == '.').to_string();
    if name.is_empty() {
        name = "_".into();
    }
    let stem = name.split('.').next().unwrap_or("").to_ascii_lowercase();
    let reserved = matches!(stem.as_str(), "con" | "prn" | "aux" | "nul") || (stem.len() == 4 && (stem.starts_with("com") || stem.starts_with("lpt")) && stem.as_bytes()[3].is_ascii_digit());
    if reserved {
        name.insert(0, '_');
    }
    // far below every limit of a file name
    name.chars().take(120).collect()
}

/// `export xwiki <out> [--dry-run]`: the pages as files `<out>/<Space>/<Folder>/<Note>/WebHome.xwiki`, with their attachments beside them.
pub fn export(inv: &Invocation, ctx: &Ctx) -> Result<Outcome, Failure> {
    let (_, vault, settings) = open(ctx)?;
    let plan = plan::build(&vault, &settings).map_err(Failure::failed)?;
    let out = ctx.path(inv.arg(0).unwrap_or_default());
    let mut text = String::new();
    let mut attachments = 0;
    for p in &plan.pages {
        let dir = p.page.0.iter().fold(out.clone(), |d, part| d.join(file_name(part)));
        text.push_str(&format!("{}{}\n", if ctx.global.dry_run { "would write " } else { "" }, p.page.reference()));
        attachments += p.attachments.len();
        if ctx.global.dry_run {
            continue;
        }
        std::fs::create_dir_all(&dir).map_err(|e| Failure::failed(format!("{} could not be made ({e})", dir.display())))?;
        let file = dir.join("WebHome.xwiki");
        crate::fsutil::create_new(&file, format!("{}\n\n{}", p.title, p.content).as_bytes()).map_err(|e| Failure::failed(format!("{} could not be written ({e})", file.display())))?;
        for a in &p.attachments {
            // a mermaid picture was made in memory (XWIKI-069, XWIKI-072): its bytes are written, the others are copied
            let dest = dir.join(file_name(&a.name));
            match &a.bytes {
                Some(bytes) => crate::fsutil::create_new(&dest, bytes),
                None => crate::fsutil::copy_new(&a.file, &dest),
            }
            .map_err(|e| Failure::failed(format!("{} could not be written ({e})", a.name)))?;
        }
    }
    let where_to = if ctx.global.dry_run { " would be written".to_string() } else { format!(" written to {}", out.display()) };
    text.push_str(&format!("{} page(s), {attachments} attachment(s){where_to}.", plan.pages.len()));
    text.push_str(&outside_line(&plan));
    let data = json!({ "space": plan.space, "target": plan.target, "home": crate::vault::rel_to_string(&plan.home), "pages": plan.pages.iter().map(|p| p.page.reference()).collect::<Vec<_>>(), "attachments": attachments, "heldBack": plan.held_back, "outside": outside_of(&plan) });
    Ok(Outcome { warnings: plan.warnings, ..Outcome::new(text, data) })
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
    if inv.flag("cookie-stdin") && !ctx.global.dry_run {
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).map_err(|e| Failure::failed(format!("the cookie could not be read ({e})")))?;
        let line = zeroize::Zeroizing::new(login::cookie_line(&line).map_err(Failure::failed)?);
        if !crate::secrets::xwiki_cookie_store(&url, &line) {
            return Err(Failure::new(Exit::SignIn, "the cookie could not be put into the keyring (is one running?); set SHALE_XWIKI_COOKIE for this run instead"));
        }
    }
    let client = match xw.login {
        LoginKind::Basic => {
            let password = password_of(crate::secrets::xwiki_lookup(&url, xw.user.trim()), std::env::var("SHALE_XWIKI_PASSWORD").ok())
                .ok_or_else(|| Failure::new(Exit::SignIn, "no password for the XWiki is stored: run `shale publish xwiki --password-stdin` and type it (it goes into the keyring)"))?;
            Client::new(&url, &xw.wiki, &xw.user, password).map_err(Failure::failed)?
        }
        LoginKind::Cookie => {
            let cookie = password_of(crate::secrets::xwiki_cookie_lookup(&url), std::env::var("SHALE_XWIKI_COOKIE").ok())
                .ok_or_else(|| Failure::new(Exit::SignIn, "no session cookie for the XWiki is stored: sign in to the wiki in the browser, copy the cookies and run `shale publish xwiki --cookie-stdin` (they go into the keyring)"))?;
            Client::with_cookie(&url, &xw.wiki, clean_cookie(&cookie).map_err(Failure::failed)?).map_err(Failure::failed)?
        }
    };
    let wiki = if xw.wiki.trim().is_empty() { "xwiki" } else { xw.wiki.trim() };
    let run = publish::Run { client: &client, root: &root, server: &url, wiki, dry_run: ctx.global.dry_run, cancel: &ctx.cancel, say: ctx.say };
    let o = publish::run(&plan, &run).map_err(|e| Failure::new(if e.kind == Kind::Login || e.kind == Kind::Session { Exit::SignIn } else { Exit::Failed }, e.message))?;
    let would = if ctx.global.dry_run { "would be " } else { "" };
    let mut text = format!("XWiki {} at {url}, space {}: {} {would}created, {} {would}changed, {} unchanged, {} attachment(s) {would}sent.\n", o.server_version, plan.space, o.created.len(), o.changed.len(), o.unchanged, o.attachments);
    for (page, why) in &o.refused {
        text.push_str(&format!("refused {page}: {why}\n"));
    }
    for (page, why) in &o.failed {
        text.push_str(&format!("failed {page}: {why}\n"));
    }
    for (page, name) in &o.deleted {
        text.push_str(&format!("{} the attachment {name} of {page}, no note uses it\n", if ctx.global.dry_run { "would delete" } else { "deleted" }));
    }
    for (page, name, why) in &o.not_deleted {
        text.push_str(&format!("not deleted: the attachment {name} of {page}: {why}\n"));
    }
    for (page, note) in &o.orphans {
        text.push_str(&format!("stays in the XWiki, its note is gone: {page}{}\n", if note.is_empty() { String::new() } else { format!(" (was {note})") }));
    }
    if !plan.outside.is_empty() {
        text.push_str(outside_line(&plan).trim_start());
        text.push('\n');
    }
    if o.cancelled {
        text.push_str("Cancelled before the end.\n");
    }
    let data = json!({
        "serverVersion": o.server_version, "space": plan.space, "target": plan.target, "home": crate::vault::rel_to_string(&plan.home), "created": o.created, "changed": o.changed, "unchanged": o.unchanged, "attachments": o.attachments,
        "refused": o.refused.iter().map(|(p, w)| json!({"page": p, "why": w})).collect::<Vec<_>>(),
        "failed": o.failed.iter().map(|(p, w)| json!({"page": p, "why": w})).collect::<Vec<_>>(),
        "deletedAttachments": o.deleted.iter().map(|(p, n)| json!({"page": p, "attachment": n})).collect::<Vec<_>>(),
        "keptAttachments": o.not_deleted.iter().map(|(p, n, w)| json!({"page": p, "attachment": n, "why": w})).collect::<Vec<_>>(),
        "orphans": o.orphans.iter().map(|(p, _)| p).collect::<Vec<_>>(), "outside": outside_of(&plan), "heldBack": plan.held_back, "dryRun": ctx.global.dry_run,
    });
    let failed: Vec<String> = o.refused.iter().chain(o.failed.iter()).map(|(p, w)| format!("{p}: {w}")).collect();
    let exit = if o.cancelled {
        Some(Exit::Interrupted)
    } else if failed.is_empty() {
        None
    } else {
        Some(Exit::Partly)
    };
    Ok(Outcome { text: text.trim_end().to_string(), data, warnings: plan.warnings, failed, exit })
}

#[cfg(test)]
mod tests {
    use super::password_of;
    use crate::actions::test_support::{cli, env};
    use crate::secret::Secret;

    fn world(tag: &str, on: bool) -> (test_dir::TestDir, std::path::PathBuf) {
        let d = test_dir::TestDir::new(tag);
        let v = d.join("v");
        std::fs::create_dir_all(v.join(".shale")).unwrap();
        let settings = format!("{{\"version\": 1, \"xwiki\": {{\"enabled\": {on}, \"url\": \"http://127.0.0.1:1\", \"user\": \"shale\", \"rules\": {{\"all_notes\": true}}}}}}");
        std::fs::write(v.join(".shale/settings.json"), settings).unwrap();
        std::fs::write(v.join("Guide.md"), "# The guide\n\nSome **text**.\n").unwrap();
        std::fs::create_dir_all(v.join("Sub")).unwrap();
        std::fs::write(v.join("Sub/Page.md"), "Nested.\n").unwrap();
        (d, v)
    }

    // spec: CLI-040, XWIKI-041
    #[test]
    fn cli_040_export_xwiki_writes_the_pages_as_files_and_a_dry_run_only_lists_them() {
        let (d, v) = world("cli-xwiki-export", true);
        let at = v.to_str().unwrap();
        let out = d.join("out");
        let o = out.to_str().unwrap();
        let (code, text, err) = cli(&["export", "xwiki", o, "--dry-run", "--vault", at], env(&d));
        assert_eq!(code, 0, "{err}");
        assert!(text.contains("would write v.Guide.WebHome") && text.contains("2 page(s), 0 attachment(s) would be written."), "{text}");
        assert!(!out.exists());
        let (code, text, err) = cli(&["export", "xwiki", o, "--vault", at], env(&d));
        assert_eq!(code, 0, "{err}");
        assert!(text.contains("2 page(s)") && text.contains("written to"), "{text}");
        assert_eq!(std::fs::read_to_string(out.join("v/Guide/WebHome.xwiki")).unwrap(), "The guide\n\nSome **text**.\n");
        assert!(out.join("v/Sub/Page/WebHome.xwiki").is_file());
        // never into a file that is there
        let (code, _, err) = cli(&["export", "xwiki", o, "--vault", at], env(&d));
        assert_eq!(code, 1, "{err}");
        // the export switched off
        let (d2, v2) = world("cli-xwiki-export-off", false);
        let (code, _, err) = cli(&["export", "xwiki", d2.join("o").to_str().unwrap(), "--vault", v2.to_str().unwrap()], env(&d2));
        assert_eq!(code, 1);
        assert!(err.contains("is off"), "{err}");
    }

    // spec: XWIKI-069, XWIKI-072, XWIKI-041
    #[test]
    fn xwiki_072_export_xwiki_writes_the_picture_of_a_diagram_beside_its_page_and_the_vault_gets_none() {
        let _in_process = crate::mermaid::export::InProcess::on();
        let (d, v) = world("cli-xwiki-export-diagram", true);
        std::fs::write(v.join("Sub/Page.md"), "Flow:\n\n```mermaid\nflowchart LR\n    A --> B\n```\n").unwrap();
        let out = d.join("out");
        let (code, text, err) = cli(&["export", "xwiki", out.to_str().unwrap(), "--vault", v.to_str().unwrap()], env(&d));
        assert_eq!(code, 0, "{err}");
        assert!(text.contains("1 attachment(s)"), "{text}");
        let page = std::fs::read_to_string(out.join("v/Sub/Page/WebHome.xwiki")).unwrap();
        assert!(page.contains("[[image:mermaid-1.png||alt=\"Diagram 1\"]]"), "{page}");
        let png = std::fs::read(out.join("v/Sub/Page/mermaid-1.png")).unwrap();
        assert!(png.starts_with(b"\x89PNG"));
        assert!(!v.join("mermaid-1.png").exists() && !v.join("Sub/mermaid-1.png").exists(), "nothing is written into the vault");
    }

    // spec: CLI-041, XWIKI-010, XWIKI-041
    #[test]
    fn cli_041_publish_xwiki_needs_a_password_and_takes_the_keyring_before_the_environment() {
        assert_eq!(password_of(Some(Secret::new("kr")), Some("env".into())).unwrap().expose(), "kr");
        assert_eq!(password_of(None, Some("env".into())).unwrap().expose(), "env");
        assert_eq!(password_of(Some(Secret::default()), Some("env".into())).unwrap().expose(), "env", "an empty entry is none");
        assert!(password_of(None, Some(String::new())).is_none() && password_of(None, None).is_none());
        // no password stored for this server: exit 4 and the way to set it; nothing is sent
        let (d, v) = world("cli-xwiki-publish", true);
        let (code, text, err) = cli(&["publish", "xwiki", "--vault", v.to_str().unwrap()], env(&d));
        assert_eq!((code, text.as_str()), (4, ""), "{err}");
        assert!(err.contains("--password-stdin"), "{err}");
        assert!(!v.join(".shale/xwiki-state.json").exists());
    }

    // spec: CLI-041, XWIKI-047, XWIKI-050, XWIKI-048
    #[test]
    fn cli_041_a_vault_with_the_cookie_login_needs_a_stored_cookie_and_an_expired_session_is_exit_4_before_any_write() {
        let (base, h) = crate::http_curl::tests::mock_http_with(1, |_, _, _, _| (200, String::new(), "<xwiki xmlns=\"http://www.xwiki.org\"><version>18.4.8</version></xwiki>".into()));
        let (d, v) = world("cli-xwiki-cookie", true);
        let settings = format!("{{\"version\": 1, \"xwiki\": {{\"enabled\": true, \"url\": \"{base}\", \"login\": \"cookie\", \"rules\": {{\"all_notes\": true}}}}}}");
        std::fs::write(v.join(".shale/settings.json"), settings).unwrap();
        let at = v.to_str().unwrap();
        // no cookie stored: exit 4 and the way to store it; nothing is sent
        let (code, text, err) = cli(&["publish", "xwiki", "--vault", at], env(&d));
        assert_eq!((code, text.as_str()), (4, ""), "{err}");
        assert!(err.contains("--cookie-stdin") && !err.contains("--password-stdin"), "{err}");
        // a stored cookie of a session that is over (the server answers as a guest): exit 4, the words of XWIKI-049, no state, one request
        assert!(crate::secrets::xwiki_cookie_store(&base, "JSESSIONID=sess-cli-041"));
        let (code, text, err) = cli(&["publish", "xwiki", "--vault", at], env(&d));
        assert_eq!((code, text.as_str()), (4, ""), "{err}");
        assert!(err.contains(crate::xwiki_export::login::EXPIRED) && !err.contains("sess-cli-041"), "{err}");
        assert_eq!(h.join().unwrap(), ["GET /rest/"]);
        assert!(!v.join(".shale/xwiki-state.json").exists());
    }
}
