//! The XWiki export in the window (XWIKI-044 to XWIKI-046): the check of the connection and the push run as tasks of the busy registry, so
//! that the page of Settings → Publishing and the indicator show them, a second one cannot start, and Cancel stops the push between two
//! pages (JOB-003 to JOB-006). The state of the page is [`XwikiState`]; the page itself is `settings/xwiki.rs`. [`check`] and [`push`] are
//! the work of the two tasks, with no window in them, so the tests that need a server call them directly.

use super::client::Client;
use super::login::LoginKind;
use super::{plan, publish};
use crate::app::ShaleApp;
use crate::busy::{self, Cancel, Key};
use crate::publish_rules::lists::Lists;
use crate::publish_rules::rules;
use crate::secret::Secret;
use crate::vault::Vault;
use crate::vault_state::{PublishSettings, XwikiSettings};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The check of the connection as a task (XWIKI-045).
pub(crate) const XWIKI_CHECK: Key = Key::new("xwiki-check");

/// The push as a task (XWIKI-046): it can be stopped between two pages.
pub(crate) const XWIKI_PUSH: Key = Key::new("xwiki-push");

/// What a push did, as the page shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    /// "XWiki 18.4.8 at https://…, space Notes: 2 created, …"
    pub line: String,
    /// pages that were refused or failed, with the reason (XWIKI-003)
    pub problems: Vec<String>,
    /// pages whose note is gone: they stay in the XWiki (XWIKI-004)
    pub orphans: Vec<String>,
    /// what was written plainly or left out
    pub warnings: Vec<String>,
    pub cancelled: bool,
}

/// The password of the user (or the cookies of the session, XWIKI-048): the keyring, else the environment of this run (XWIKI-011); never a file.
pub fn password_of(keyring: Option<Secret>, environment: Option<String>) -> Option<Secret> {
    keyring.filter(|s| !s.is_empty()).or_else(|| environment.filter(|e| !e.is_empty()).map(|e| Secret::new(&e)))
}

/// The cookies of the browser session as `Secret`, cleaned to the one line that is sent (XWIKI-048): from a text that may be a pasted `Cookie:` header
/// line (the environment of a run), or already the line of the keyring.
pub fn clean_cookie(pasted: &Secret) -> Result<Secret, String> {
    let line = zeroize::Zeroizing::new(super::login::cookie_line(pasted.expose())?);
    Ok(Secret::new(&line))
}

/// The server, the wiki and the client of the settings, with the login the settings choose (XWIKI-047): the password of the keyring (or `secret`, or the
/// environment of this run), or the cookies of the keyring (or `secret`, or `SHALE_XWIKI_COOKIE`).
fn client_of(xw: &XwikiSettings, secret: Option<Secret>) -> Result<(Client, String, String), String> {
    let url = xw.url.trim().trim_end_matches('/').to_string();
    if url.is_empty() {
        return Err("no address of the XWiki is set".into());
    }
    let client = match xw.login {
        LoginKind::Basic => {
            let user = xw.user.trim();
            let password = password_of(secret.or_else(|| crate::secrets::xwiki_lookup(&url, user)), std::env::var("SHALE_XWIKI_PASSWORD").ok())
                .ok_or_else(|| "no password for the XWiki is stored: type it above and choose “Save the password”".to_string())?;
            Client::new(&url, &xw.wiki, user, password)?
        }
        LoginKind::Cookie => {
            // the same order as the password: what was given, the keyring, the environment of this run
            let cookie = password_of(secret.or_else(|| crate::secrets::xwiki_cookie_lookup(&url)), std::env::var("SHALE_XWIKI_COOKIE").ok())
                .ok_or_else(|| "no session cookie for the XWiki is stored: paste it above and choose “Save the cookie”".to_string())?;
            Client::with_cookie(&url, &xw.wiki, clean_cookie(&cookie)?)?
        }
    };
    let wiki = if xw.wiki.trim().is_empty() { "xwiki" } else { xw.wiki.trim() }.to_string();
    Ok((client, url, wiki))
}

/// The version of the XWiki at the address of the settings, asked with the stored login (XWIKI-012, XWIKI-045). The check says the user who is signed in, or that
/// the session has expired (XWIKI-050) or the password is wrong (XWIKI-062).
pub fn check(xw: &XwikiSettings, secret: Option<Secret>) -> Result<String, String> {
    let (client, url, _) = client_of(xw, secret)?;
    let version = client.check().map_err(|e| e.message)?;
    Ok(match client.session_user() {
        Some(user) => format!("XWiki {version} answers at {url}, signed in as {}", user.rsplit(':').next().unwrap_or(&user)),
        None => format!("XWiki {version} answers at {url}"),
    })
}

/// Push the vault at `root` as its `.shale/settings.json` says (XWIKI-046), as `shale publish xwiki` does. `password`: the password (or, for a
/// cookie login, the cookies) to use instead of the keyring's.
pub fn push(root: &Path, password: Option<Secret>, cancel: &Cancel, say: &dyn Fn(&str)) -> Result<Summary, String> {
    let settings = rules::read_settings(root)?;
    say("Reading the notes…");
    let vault = Vault::open(root).map_err(|e| format!("could not open {}: {e}", root.display()))?;
    let plan = plan::build(&vault, &settings)?;
    let (client, url, wiki) = client_of(&settings.xwiki, password)?;
    let run = publish::Run { client: &client, root, server: &url, wiki: &wiki, dry_run: false, cancel, say };
    let o = publish::run(&plan, &run).map_err(|e| e.message)?;
    let line = format!("XWiki {} at {url}, space {}: {} created, {} changed, {} unchanged, {} attachment(s) sent.", o.server_version, plan.space, o.created.len(), o.changed.len(), o.unchanged, o.attachments);
    let problems = o.refused.iter().map(|(p, w)| format!("refused {p}: {w}")).chain(o.failed.iter().map(|(p, w)| format!("failed {p}: {w}"))).collect();
    let orphans = o.orphans.iter().map(|(p, note)| if note.is_empty() { p.clone() } else { format!("{p} (was {note})") }).collect();
    Ok(Summary { line, problems, orphans, warnings: plan.warnings, cancelled: o.cancelled })
}

/// What the notes were worked out for: the vault, its generation, the rules and the book folders.
type ChoiceKey = (u64, u64, PublishSettings, Vec<String>);

/// The state of the XWiki part of Settings → Publishing.
#[derive(Default)]
pub struct XwikiState {
    check: Option<busy::Job<Result<String, String>>>,
    push: Option<(PathBuf, busy::Job<Result<Summary, String>>)>,
    /// What the running push does now.
    pub(crate) step: Arc<Mutex<String>>,
    /// The last check of this session: when it ended and what it found.
    pub checked: Option<(String, Result<String, String>)>,
    /// The last push of this session: when it ended and how.
    pub last: Option<(String, Result<Summary, String>)>,
    /// The password as typed; it goes to the keyring and nowhere else (XWIKI-011).
    pub(crate) password: Secret,
    /// The session cookies as pasted; they are cleaned, go to the keyring and nowhere else (XWIKI-048).
    pub(crate) cookie: Secret,
    /// Why the pasted cookies were not kept.
    pub(crate) cookie_problem: Option<String>,
    /// The names of the cookies the keyring holds for this server: the address asked, the answer.
    pub(crate) cookie_stored: Option<(String, Option<Vec<String>>)>,
    /// Whether the keyring holds a password for this server and user: the key asked, the answer.
    pub(crate) stored: Option<((String, String), bool)>,
    /// The address as typed, which may have a password in it that is not kept.
    pub(crate) url_text: Option<String>,
    /// The four lists of the rules as text, for the vault `lists.vault`.
    pub lists: Lists,
    chosen: Option<(ChoiceKey, crate::publish_rules::choice::Choice)>,
    /// The list of the chosen notes is open.
    pub list_open: bool,
}

impl XwikiState {
    /// The vault is being left: a running push or check is asked to stop.
    pub(crate) fn stop(&self) {
        if let Some((_, job)) = &self.push {
            job.cancel();
        }
        if let Some(job) = &self.check {
            job.cancel();
        }
    }

    /// A push or a check runs.
    pub fn running(&self) -> bool {
        self.push.is_some() || self.check.is_some()
    }
}

fn now_hhmm() -> String {
    let (_, sod) = crate::time::utc_to_local(crate::time::now());
    crate::time::hhmm(sod)
}

impl ShaleApp {
    /// The notes and the held-back notes the XWiki rules choose now (XWIKI-044), worked out again only when the vault or the rules change.
    pub(crate) fn xwiki_choice(&mut self) -> &crate::publish_rules::choice::Choice {
        static NONE: std::sync::OnceLock<crate::publish_rules::choice::Choice> = std::sync::OnceLock::new();
        let Some(v) = self.vault.as_ref() else { return NONE.get_or_init(Default::default) };
        let key = (v.uid, v.generation, self.vdata.settings.xwiki.rules.clone(), self.vdata.settings.book_folders());
        if self.xwiki.chosen.as_ref().is_none_or(|(k, _)| *k != key) {
            let choice = crate::publish_rules::choice::choice_by(v, &self.vdata.settings, &self.vdata.settings.xwiki.rules, "xwiki");
            self.xwiki.chosen = Some((key, choice));
        }
        self.xwiki.chosen.as_ref().map_or_else(|| NONE.get_or_init(Default::default), |(_, c)| c)
    }

    /// Check the connection in the background (XWIKI-045).
    pub(crate) fn start_xwiki_check(&mut self) {
        if self.xwiki.running() {
            return;
        }
        let xw = self.vdata.settings.xwiki.clone();
        let ctx = self.ctx.clone();
        self.xwiki.check = self.busy.spawn_cancellable(
            XWIKI_CHECK,
            "Checking the XWiki…",
            move |_| check(&xw, None),
            move || {
                if let Some(c) = ctx {
                    c.request_repaint();
                }
            },
        );
    }

    /// Push the open vault in the background (XWIKI-046).
    pub(crate) fn start_xwiki_push(&mut self) {
        if self.xwiki.running() {
            return;
        }
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { return };
        // the notes as they are now, and the rules as they are now: the push reads both from the vault's files
        self.flush_all();
        if let Err(e) = self.vdata.save() {
            self.toast(e);
            return;
        }
        let (step, ctx, job_root) = (self.xwiki.step.clone(), self.ctx.clone(), root.clone());
        if let Ok(mut s) = step.lock() {
            *s = "Starting…".into();
        }
        let job = self.busy.spawn_cancellable(
            XWIKI_PUSH,
            "Pushing to the XWiki…",
            move |cancel| {
                let say = |what: &str| {
                    if let Ok(mut s) = step.lock() {
                        *s = what.to_string();
                    }
                    if let Some(c) = &ctx {
                        c.request_repaint();
                    }
                };
                push(&job_root, None, cancel, &say)
            },
            {
                let ctx = self.ctx.clone();
                move || {
                    if let Some(c) = ctx {
                        c.request_repaint();
                    }
                }
            },
        );
        self.xwiki.push = job.map(|j| (root, j));
    }

    /// Every frame: take what the tasks have finished.
    pub(crate) fn xwiki_tick(&mut self, ctx: &eframe::egui::Context) {
        if let Some((root, job)) = &self.xwiki.push {
            match job.try_recv() {
                Ok(r) => {
                    let root = root.clone();
                    self.xwiki.push = None;
                    if self.vault.as_ref().map(|v| v.root.as_path()) == Some(root.as_path()) {
                        let r = r.unwrap_or_else(|e| Err(format!("the push stopped with an internal error: {e}")));
                        self.toast(match &r {
                            Ok(s) if s.cancelled => "The push to the XWiki was cancelled".to_string(),
                            Ok(s) if !s.problems.is_empty() => format!("Pushed to the XWiki, {} page(s) not: see Settings → Publishing", s.problems.len()),
                            Ok(_) => "Pushed to the XWiki".to_string(),
                            Err(e) => format!("Pushing to the XWiki failed: {e}"),
                        });
                        self.xwiki.last = Some((now_hhmm(), r));
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(200)),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.xwiki.push = None;
                    self.xwiki.last = Some((now_hhmm(), Err("the push stopped unexpectedly".into())));
                }
            }
        }
        if let Some(job) = &self.xwiki.check {
            match job.try_recv() {
                Ok(r) => {
                    self.xwiki.check = None;
                    self.xwiki.checked = Some((now_hhmm(), r.unwrap_or_else(Err)));
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(200)),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.xwiki.check = None,
            }
        }
    }
}
