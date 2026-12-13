//! Discovery and the state of a calendar (CAL-002, CAL-019, EXT-197): from the address of an account to the list of calendars
//! (`.well-known`, current-user-principal, calendar-home-set, the calendar collections), and the version tag and the write right of
//! one calendar. Every address the server names (the principal, the home, a calendar) is used only on the server that was entered
//! (SEC-051): the host would refuse another one, and the add-on does not even ask.

use crate::host::Host;
use crate::http::{check_url, host_of, read_words, same_server, Dav, Reply};
use shale_source_protocol::dav::{collection_props, home_props, propfind_body, resolve, Kind, Multistatus, Response, STATE_PROPS};

/// What a discovery that was cancelled reports instead of a result.
pub const STOPPED: &str = "stopped";

/// A calendar the server offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub url: String,
    pub name: String,
    pub color: Option<String>,
    /// the server says this account may not change it
    pub read_only: bool,
}

/// What a calendar says about itself: a tag that changes whenever anything in it changes, and whether the account may write.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CalState {
    pub ctag: Option<String>,
    pub sync_token: Option<String>,
    pub read_only: Option<bool>,
}

fn is_2xx(s: u16) -> bool {
    (200..300).contains(&s)
}

/// A safe point of a discovery: between two requests, never inside one.
fn go_on(host: &mut dyn Host) -> Result<(), String> {
    if host.cancelled() {
        Err(STOPPED.into())
    } else {
        Ok(())
    }
}

fn check(r: &Reply) -> Result<(), String> {
    if is_2xx(r.status) {
        Ok(())
    } else {
        Err(read_words(r.status))
    }
}

/// Discovery sends the login only to the server the person entered (SEC-051): an address the answer names on another server is
/// refused, not asked.
fn same_server_only(url: &str, entered: &str) -> Result<(), String> {
    if same_server(url, entered) {
        Ok(())
    } else {
        Err(format!("the server named {} as the place of the calendars; Shale does not send your password to another server — enter that address instead", host_of(url)))
    }
}

/// Calendars in a PROPFIND answer, and how many were left out because their address is not allowed.
fn calendars_in(responses: &[Response], base: &str, entered: &str) -> (Vec<Found>, usize) {
    let mut refused = 0;
    let mut out = Vec::new();
    for r in responses.iter().filter(|r| r.is_calendar() && r.holds_events() && !r.href.is_empty()) {
        let url = resolve(base, &r.href);
        if check_url(&url).is_err() || !same_server(&url, entered) {
            refused += 1;
            continue;
        }
        let name = r.display_name().unwrap_or_else(|| url.trim_end_matches('/').rsplit('/').next().unwrap_or("Calendar").to_string());
        out.push(Found { url, name, color: r.color(), read_only: r.read_only().unwrap_or(false) });
    }
    (out, refused)
}

/// The answer says something about calendars (a calendar, the home or the principal).
fn useful(body: &str) -> bool {
    Multistatus::parse(body).map(|m| m.responses.iter().any(|r| r.is_calendar() || r.home_set(Kind::Calendar).is_some() || r.principal().is_some())).unwrap_or(false)
}

fn ask(dav: &Dav, host: &mut dyn Host, method: &str, url: &str, depth: &str, body: &str) -> Result<Reply, String> {
    dav.xml(host, method, url, depth, body).map_err(|f| f.message)
}

/// Find the calendars of an account. The address may be a calendar, the calendar home, the principal, or just the server (then
/// `/.well-known/caldav` is tried).
pub fn discover(dav: &Dav, host: &mut dyn Host, entered: &str) -> Result<Vec<Found>, String> {
    let entered = entered.trim();
    if entered.is_empty() {
        return Err("enter the server address".into());
    }
    check_url(entered)?;
    let first_props = propfind_body(&format!("{}{}", home_props(Kind::Calendar), collection_props(Kind::Calendar)));
    go_on(host)?;
    let first = ask(dav, host, "PROPFIND", entered, "0", &first_props)?;
    let (r, base) = if matches!(first.status, 404 | 405) || (is_2xx(first.status) && !useful(&first.body)) {
        go_on(host)?;
        let well_known = resolve(entered, "/.well-known/caldav");
        let wk = ask(dav, host, "PROPFIND", &well_known, "0", &first_props)?;
        if is_2xx(wk.status) || !is_2xx(first.status) {
            (wk, well_known)
        } else {
            (first, entered.to_string())
        }
    } else {
        (first, entered.to_string())
    };
    check(&r)?;
    let ms = Multistatus::parse(&r.body)?;
    let (found, mut refused) = calendars_in(&ms.responses, &base, entered);
    if !found.is_empty() {
        return Ok(found);
    }
    // the calendar home: directly, or by way of the principal
    let mut home = ms.responses.iter().find_map(|x| x.home_set(Kind::Calendar)).map(|h| resolve(&base, &h));
    if home.is_none() {
        if let Some(p) = ms.responses.iter().find_map(Response::principal) {
            let principal = resolve(&base, &p);
            same_server_only(&principal, entered)?;
            go_on(host)?;
            let pr = ask(dav, host, "PROPFIND", &principal, "0", &propfind_body("<c:calendar-home-set/>"))?;
            check(&pr)?;
            home = Multistatus::parse(&pr.body)?.responses.iter().find_map(|x| x.home_set(Kind::Calendar)).map(|h| resolve(&principal, &h));
        }
    }
    let home = home.unwrap_or(base);
    same_server_only(&home, entered)?;
    go_on(host)?;
    let hr = ask(dav, host, "PROPFIND", &home, "1", &propfind_body(collection_props(Kind::Calendar)))?;
    check(&hr)?;
    let (found, refused_more) = calendars_in(&Multistatus::parse(&hr.body)?.responses, &home, entered);
    refused += refused_more;
    if !found.is_empty() {
        Ok(found)
    } else if refused > 0 {
        Err("the server only offered calendars at addresses that Shale does not use: unencrypted http:// addresses or another server".into())
    } else {
        Err("no calendars with events found for this account".into())
    }
}

/// The calendar's version tags and write permission (one small PROPFIND).
pub fn calendar_state(dav: &Dav, host: &mut dyn Host, calendar: &str) -> Result<CalState, String> {
    let r = ask(dav, host, "PROPFIND", calendar, "0", &propfind_body(STATE_PROPS))?;
    check(&r)?;
    let ms = Multistatus::parse(&r.body)?;
    let Some(me) = ms.responses.first() else { return Ok(CalState::default()) };
    Ok(CalState { ctag: me.ctag(), sync_token: me.sync_token(), read_only: me.read_only() })
}

#[cfg(test)]
#[path = "discover_tests.rs"]
mod tests;
