//! The move of an existing CalDAV install to the add-on (EXT-196, ADDON-024, #1023): automatic, once, safe to repeat; the pattern of the move of Zammad
//! (`migrate_zammad.rs`, EXT-108).
//!
//! [`run_config`] runs at the start with the loaded settings, once the add-on `caldav` is installed. Each CalDAV source of `calendars` becomes an account
//! `[[addons.caldav.accounts]]` with the **source's id** (so the calendar keeps its identity: its name, colour, order, its place in a saved view and the alarm
//! keys `cal:<source>:<uid>:...` do not change, NOTIF-081) and with the calendar's address in the account's `address`; one **login** of the registry (EXT-194)
//! is made for the sources of one server and user name; the password is read from the keyring (`shale-caldav`, with the EXT-049 fallback, or the settings
//! file's), written under the login's key `shale/login/<id>`, read back, and only then are the old entries cleared. The source itself becomes a calendar of the
//! add-on (`type = "addon"`), in the same place of the list with the same id, name, colour and sync interval; local `.ics` sources are not touched. The marker
//! `addons.caldav.migrated` is set only when no CalDAV source is left, so a start after a half-done move finishes the rest: a source whose password could not
//! be moved (a keyring that refuses) stays as it was and is tried again at the next start. Shale has no CalDAV client of its own any more (EXT-199), so such a
//! calendar does not load meanwhile: its row stays in the list and says that it waits for the add-on (`CalendarStore::unavailable`, EXT-187), and nothing is lost.

use crate::addons::migrate_zammad::Report;
use crate::calendar::store::{CalendarSource, SourceKind};
use crate::config::Config;
use crate::extension::accounts::{model, Account};
use crate::logins::{self, Login};
use serde_json::{json, Map, Value};

/// The add-on's id.
pub const ID: &str = "caldav";
/// The version of the move that ran: the value of `addons.caldav.migrated`.
pub const VERSION: u64 = 1;

/// Whether the move of the settings is done.
pub fn is_done(cfg: &Config) -> bool {
    cfg.addons.get(ID).and_then(|t| t.get("migrated")).and_then(Value::as_u64).is_some_and(|v| v >= VERSION)
}

/// The address of the server of a calendar, as the login of its sources has it: scheme, host and port.
fn server_of(url: &str) -> Option<String> {
    let o = crate::http_curl::Origin::parse(url).ok()?;
    Some(format!("{}://{}:{}", o.scheme, o.host, o.port))
}

/// The login of the registry for `server` and `user`: the one that is there (a second source of the same server and user, or a half-done move), else a new one.
fn login_for(registry: &[Login], server: &str, user: &str, url: &str) -> Login {
    if let Some(found) = registry.iter().find(|l| l.base() == server && l.user == user) {
        return found.clone();
    }
    let host = crate::http_curl::host_of(url);
    let name = if user.is_empty() { host } else { format!("{host} ({user})") };
    Login { id: logins::new_id(&name, registry), name, url: server.to_string(), user: user.to_string() }
}

/// The add-on's account of a source: the id of the source, so the calendar keeps its identity; the calendar's address as the account's address on the
/// login's server (EXT-196). The calendar's own timer loads it, so the account has no schedule of its own.
fn account_of(source: &CalendarSource, login: &Login, address: &str) -> Account {
    let values: Map<String, Value> = Map::from_iter([("login".to_string(), json!(login.id)), ("address".to_string(), json!(address))]);
    Account { id: source.id.clone(), name: source.name.clone(), url: String::new(), folder: String::new(), sync_on_start: false, sync_hours: 0, values }
}

/// Moves one source; `Err` says why it stays as it was.
fn move_source(cfg: &mut Config, index: usize) -> Result<(), String> {
    let source = cfg.calendars[index].clone();
    let SourceKind::Caldav { url, username, password } = &source.kind else { return Ok(()) };
    let server = server_of(url).ok_or_else(|| format!("the address of the calendar \u{201c}{}\u{201d} is not one", source.name))?;
    let user = username.trim().to_string();
    let login = login_for(&cfg.logins, &server, &user, url);
    crate::secrets::move_caldav_password_to_login(url, &user, password.expose(), &login.id).map_err(|why| format!("{why}; Shale tries again at the next start"))?;
    if !user.is_empty() && logins::secret(&login.id).is_none() {
        return Err(format!("no password was found for the calendar \u{201c}{}\u{201d}; it keeps its own login", source.name));
    }
    if !cfg.logins.iter().any(|l| l.id == login.id) {
        cfg.logins.push(login.clone());
    }
    // (an account that is there already, made by a first run that stopped halfway, is left as it is)
    if !model::read(&cfg.addons, ID).iter().any(|a| a.id == source.id) {
        model::upsert(&mut cfg.addons, ID, account_of(&source, &login, url.trim()));
    }
    cfg.calendars[index].kind = SourceKind::Addon { addon: ID.to_string(), account: source.id.clone(), collection: url.trim().to_string() };
    Ok(())
}

/// The move of the settings of this computer (see the module). `available`: the add-on is installed, so the move may be made: without it the calendars keep
/// working as they are.
pub fn run_config(cfg: &mut Config, available: bool) -> Report {
    let mut report = Report::default();
    if !available || is_done(cfg) {
        return report;
    }
    let mut moved = 0usize;
    let mut left = 0usize;
    for i in 0..cfg.calendars.len() {
        if !matches!(cfg.calendars[i].kind, SourceKind::Caldav { .. }) {
            continue;
        }
        match move_source(cfg, i) {
            Ok(()) => moved += 1,
            Err(why) => {
                report.problems.push(why);
                left += 1;
            }
        }
    }
    if moved > 0 && !cfg.enabled_addons.iter().any(|e| e == ID) {
        cfg.enabled_addons.push(ID.to_string());
        cfg.enabled_addons.sort();
    }
    if moved > 0 && left == 0 {
        let table = cfg.addons.entry(ID.to_string()).or_insert_with(|| Value::Object(Map::new()));
        if let Some(t) = table.as_object_mut() {
            t.insert("migrated".into(), json!(VERSION));
        }
    }
    report.changed = moved > 0;
    report
}

impl super::ShaleApp {
    /// At the start, once the add-ons are known: the CalDAV sources of the settings move to the add-on when it is installed (see the module). A part that
    /// could not move is told and tried again at the next start; the settings are saved and the calendar store takes the new list when something moved.
    pub(crate) fn migrate_caldav(&mut self) {
        let installed = self.addons_app.is_installed(ID);
        let report = run_config(&mut self.cfg, installed);
        if report.changed {
            self.calendar.set_sources(self.cfg.calendars.clone());
            self.save_config();
        }
        if !report.problems.is_empty() {
            self.toast(report.problems.join(" "));
        }
    }
}
