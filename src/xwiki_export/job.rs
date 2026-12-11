//! The XWiki export in the window (XWIKI-044 to XWIKI-046): the check of the connection and the push run as tasks of the busy registry, so
//! that the page of Settings → Publishing and the indicator show them, a second one cannot start, and Cancel stops the push between two
//! pages (JOB-003 to JOB-006). The state of the page is [`XwikiState`]; the page itself is `settings/xwiki.rs`. [`check`] and [`push`] are
//! the work of the two tasks, with no window in them, so the tests that need a server call them directly.

use super::client::{Client, Target};
use super::login::LoginKind;
use super::names::PageRef;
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

/// The dry run as a task (XWIKI-059): the push that reads the server and changes nothing; it can be stopped between two pages.
pub(crate) const XWIKI_DRYRUN: Key = Key::new("xwiki-dryrun");

/// What a push did, as the page shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    /// "XWiki 18.4.8 at https://…, space Notes: 2 created, …"
    pub line: String,
    /// a dry run: nothing was sent, the lists say what would be
    pub dry_run: bool,
    /// the pages that are (or would be) made, and changed
    pub created: Vec<String>,
    pub changed: Vec<String>,
    /// notes the rules choose that are outside the home folder, so not pushed (XWIKI-053)
    pub outside: Vec<String>,
    /// pages that were refused or failed, with the reason (XWIKI-003)
    pub problems: Vec<String>,
    /// pages whose note is gone: they stay in the XWiki (XWIKI-004)
    pub orphans: Vec<String>,
    /// attachments that a note no longer uses: deleted from their page (a dry run: would be), and the ones that were kept with the reason (XWIKI-067)
    pub deleted: Vec<String>,
    pub not_deleted: Vec<String>,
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
#[cfg(test)]
pub fn check(xw: &XwikiSettings, secret: Option<Secret>) -> Result<String, String> {
    check_target(xw, &[], secret)
}

/// [`check`], and when `target` has names also whether the target page exists and whether the person may edit it (XWIKI-058). A target page that
/// is not there yet is no error: the pages are made on the way.
pub fn check_target(xw: &XwikiSettings, target: &[String], secret: Option<Secret>) -> Result<String, String> {
    let (client, url, _) = client_of(xw, secret)?;
    let version = client.check().map_err(|e| e.message)?;
    let mut said = match client.session_user() {
        Some(user) => format!("XWiki {version} answers at {url}, signed in as {}", user.rsplit(':').next().unwrap_or(&user)),
        None => format!("XWiki {version} answers at {url}"),
    };
    if !target.is_empty() {
        let shown = super::address::show(target);
        said.push_str(&match client.target(&PageRef(target.to_vec())).map_err(|e| e.message)? {
            Target { exists: false, .. } => format!(". The target {shown} does not exist yet: its pages are made on the way"),
            Target { may_edit: Some(true), .. } => format!(". The target {shown} exists and you may edit it"),
            Target { may_edit: Some(false), .. } => format!(". The target {shown} exists, but you may not edit it: a push there would be refused"),
            Target { may_edit: None, .. } => format!(". The target {shown} exists; the server does not tell whether you may edit it"),
        });
    }
    Ok(said)
}

/// Push the vault at `root` as its `.shale/settings.json` says (XWIKI-046), as `shale publish xwiki` does. `password`: the password (or, for a
/// cookie login, the cookies) to use instead of the keyring's.
#[cfg(test)]
pub fn push(root: &Path, password: Option<Secret>, cancel: &Cancel, say: &dyn Fn(&str)) -> Result<Summary, String> {
    push_run(root, password, false, cancel, say)
}

/// [`push`], or with `dry_run` (XWIKI-059) the run that asks the server and lists what it would create, change, leave and refuse, sending nothing
/// and keeping no state.
pub fn push_run(root: &Path, password: Option<Secret>, dry_run: bool, cancel: &Cancel, say: &dyn Fn(&str)) -> Result<Summary, String> {
    push_only(root, None, password, dry_run, cancel, say)
}

/// [`push_run`] for the one note `only` (XWIKI-104, vault-relative), or for every chosen note when it is none: the same plan, checks and refusals,
/// narrowed to that note's page by [`plan::narrow`].
pub fn push_only(root: &Path, only: Option<&Path>, password: Option<Secret>, dry_run: bool, cancel: &Cancel, say: &dyn Fn(&str)) -> Result<Summary, String> {
    let settings = rules::read_settings(root)?;
    say("Reading the notes…");
    let vault = Vault::open(root).map_err(|e| format!("could not open {}: {e}", root.display()))?;
    let mut plan = plan::build(&vault, &settings)?;
    if let Some(note) = only {
        plan::narrow(&mut plan, note)?;
    }
    let (client, url, wiki) = client_of(&settings.xwiki, password)?;
    let run = publish::Run { client: &client, root, server: &url, wiki: &wiki, dry_run, cancel, say };
    let o = publish::run(&plan, &run).map_err(|e| e.message)?;
    let would = if dry_run { "would be " } else { "" };
    let line = format!("XWiki {} at {url}, space {}: {} {would}created, {} {would}changed, {} unchanged, {} attachment(s) {would}sent.", o.server_version, plan.space, o.created.len(), o.changed.len(), o.unchanged, o.attachments);
    let problems = o.refused.iter().map(|(p, w)| format!("refused {p}: {w}")).chain(o.failed.iter().map(|(p, w)| format!("failed {p}: {w}"))).collect();
    let orphans = o.orphans.iter().filter(|(_, note)| !plan.kept.iter().any(|k| crate::vault::rel_to_string(k) == *note)).map(|(p, note)| if note.is_empty() { p.clone() } else { format!("{p} (was {note})") }).collect();
    let deleted = o.deleted.iter().map(|(p, name)| format!("{name} of {p}")).collect();
    let not_deleted = o.not_deleted.iter().map(|(p, name, why)| format!("{name} of {p}: {why}")).collect();
    let outside = plan.outside.iter().map(|p| crate::vault::rel_to_string(p)).collect();
    Ok(Summary { line, dry_run, created: o.created, changed: o.changed, outside, problems, orphans, deleted, not_deleted, warnings: plan.warnings, cancelled: o.cancelled })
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
    /// The target as typed (`Main / Team X`, or a pasted page address): kept apart until it is good, XWIKI-054.
    pub(crate) space_text: Option<String>,
    /// Why the typed target or the pasted address was not kept (said without repeating it).
    pub(crate) space_problem: Option<String>,
    /// Why the folder that was picked as the home folder was not kept.
    pub(crate) home_problem: Option<String>,
    /// The running push is a dry run (XWIKI-059).
    pub(crate) dry: bool,
    /// The running push is of this one note only (XWIKI-104).
    pub(crate) only: Option<PathBuf>,
    /// The Update cookie dialog, when it is open (XWIKI-107).
    pub(crate) cookie_dialog: Option<super::update_cookie::Dialog>,
    /// The push marks of the file list, worked out from the open vault in small steps (XWIKI-094, XWIKI-098).
    pub(crate) marks: super::file_marks::MarksState,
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
        // a target that is not usable is said by the settings page; the check of the server goes on without it
        let target = self.vault.as_ref().and_then(|v| plan::target_of(v, &xw).ok()).unwrap_or_default();
        let ctx = self.ctx.clone();
        self.xwiki.check = self.busy.spawn_cancellable(
            XWIKI_CHECK,
            "Checking the XWiki…",
            move |_| check_target(&xw, &target, None),
            move || {
                if let Some(c) = ctx {
                    c.request_repaint();
                }
            },
        );
    }

    /// Push the open vault in the background (XWIKI-046).
    pub(crate) fn start_xwiki_push(&mut self) {
        self.start_xwiki_run(false);
    }

    /// The dry run in the background: what a push would create, change, leave and refuse, sent nowhere (XWIKI-059).
    pub(crate) fn start_xwiki_dry_run(&mut self) {
        self.start_xwiki_run(true);
    }

    /// Push the note `rel` alone in the background (XWIKI-104).
    pub(crate) fn start_xwiki_publish_note(&mut self, rel: PathBuf) {
        self.start_xwiki_run_of(false, Some(rel));
    }

    fn start_xwiki_run(&mut self, dry_run: bool) {
        self.start_xwiki_run_of(dry_run, None);
    }

    fn start_xwiki_run_of(&mut self, dry_run: bool, only: Option<PathBuf>) {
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
        self.xwiki.dry = dry_run;
        self.xwiki.only = only.clone();
        let job = self.busy.spawn_cancellable(
            if dry_run { XWIKI_DRYRUN } else { XWIKI_PUSH },
            if dry_run { "Looking at what a push would do…" } else { "Pushing to the XWiki…" },
            move |cancel| {
                let say = |what: &str| {
                    if let Ok(mut s) = step.lock() {
                        *s = what.to_string();
                    }
                    if let Some(c) = &ctx {
                        c.request_repaint();
                    }
                };
                push_only(&job_root, only.as_deref(), None, dry_run, cancel, &say)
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
        self.xwiki_marks_tick(ctx);
        self.xwiki_cookie_dialog(ctx);
        if let Some((root, job)) = &self.xwiki.push {
            match job.try_recv() {
                Ok(r) => {
                    let (root, dry) = (root.clone(), self.xwiki.dry);
                    self.xwiki.push = None;
                    // the push wrote the status of the notes (XWIKI-097): the marks of the file list are worked out again
                    self.xwiki.marks.status_changed();
                    if self.vault.as_ref().map(|v| v.root.as_path()) == Some(root.as_path()) {
                        let r = r.unwrap_or_else(|e| Err(format!("the push stopped with an internal error: {e}")));
                        self.toast(match &r {
                            Ok(s) if s.cancelled => "The push to the XWiki was cancelled".to_string(),
                            Ok(s) if s.dry_run => "Dry run done: see Settings → Publishing".to_string(),
                            Ok(s) if !s.problems.is_empty() => format!("Pushed to the XWiki, {} page(s) not: see Settings → Publishing", s.problems.len()),
                            Ok(_) if self.xwiki.only.is_some() => "Pushed this note to the XWiki".to_string(),
                            Ok(_) => "Pushed to the XWiki".to_string(),
                            Err(e) => format!("{} failed: {e}", if dry { "The dry run of the push to the XWiki" } else { "Pushing to the XWiki" }),
                        });
                        self.xwiki.last = Some((now_hhmm(), r));
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(200)),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.xwiki.push = None;
                    self.xwiki.marks.status_changed();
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
