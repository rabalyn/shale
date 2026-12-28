//! The join link of an event (CAL-055, #1725): what the card of the calendar shows as "Join" and `{{event:join}}` writes. The
//! event's own property for a meeting comes first; else an address of a known meeting service in its address, its place or its
//! description; else its address, when the event names no place. Shale only shows and writes it: nothing is opened or fetched.

use crate::calendar::ics::{self, Event};
use crate::event_link::web_address;

/// The properties of a meeting that programs write, after `CONFERENCE` of RFC 7986: Google Calendar's and two of Microsoft's.
const MEETING_PROPERTIES: [&str; 3] = ["X-GOOGLE-CONFERENCE", "X-MICROSOFT-SKYPETEAMSMEETINGURL", "X-MICROSOFT-ONLINEMEETINGEXTERNALLINK"];

/// What a meeting's path looks like at a service.
type Path = fn(&str) -> bool;

/// The known meeting services (CAL-055): the host (`*.x` is `x` and every host below it, `*` any host) and what a meeting's path
/// looks like there.
const SERVICES: &[(&str, Path)] = &[
    ("*.zoom.us", |p| ["/j/", "/my/", "/w/", "/wc/"].iter().any(|s| p.starts_with(s))),
    ("*.zoomgov.com", |p| ["/j/", "/my/", "/w/", "/wc/"].iter().any(|s| p.starts_with(s))),
    ("teams.microsoft.com", |p| p.starts_with("/l/meetup-join/") || p.starts_with("/meet/")),
    ("teams.live.com", |p| p.starts_with("/meet/")),
    ("meet.google.com", room),
    ("*.webex.com", |p| p.starts_with("/meet/") || p.starts_with("/join/") || p.starts_with("/wbxmjs/") || p.ends_with("/j.php")),
    ("meet.jit.si", room),
    ("8x8.vc", room),
    ("*.gotomeeting.com", |p| p.starts_with("/join/")),
    ("gotomeet.me", room),
    ("meet.goto.com", room),
    // BigBlueButton and its Greenlight, and Nextcloud Talk, run on hosts of their own
    ("*", greenlight),
    ("*", talk),
];

/// A path that names something.
fn room(path: &str) -> bool {
    path.len() > 1
}

/// `/b/abc-def-ghi`, `/rooms/<id>/join`, `/bigbluebutton/…`
fn greenlight(path: &str) -> bool {
    let code = |c: &str| {
        let groups: Vec<&str> = c.split('-').collect();
        groups.len() >= 3 && groups.iter().all(|g| (3..=4).contains(&g.len()) && g.bytes().all(|b| b.is_ascii_alphanumeric()))
    };
    let parts: Vec<&str> = path.trim_end_matches('/').split('/').skip(1).collect();
    match parts.as_slice() {
        ["b", c] => code(c),
        ["rooms", c, "join"] => code(c),
        ["bigbluebutton", ..] => true,
        _ => false,
    }
}

/// `/call/<token>` of Nextcloud Talk, with or without `index.php`.
fn talk(path: &str) -> bool {
    let rest = path.strip_prefix("/index.php").unwrap_or(path);
    let token = rest.strip_prefix("/call/").map(|t| t.trim_end_matches('/'));
    token.is_some_and(|t| (4..=32).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_alphanumeric()))
}

/// An `https` address.
fn https(address: &str) -> Option<&str> {
    web_address(address).filter(|a| a.get(..8).is_some_and(|s| s.eq_ignore_ascii_case("https://")))
}

/// An `https` address of a known meeting service.
fn known(address: &str) -> Option<&str> {
    let address = https(address)?;
    let rest = &address[8..];
    let cut = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let host = rest[..cut].split(':').next().unwrap_or("").trim_end_matches('.').to_ascii_lowercase();
    let path = rest[cut..].split(['?', '#']).next().unwrap_or("");
    let fits = |pattern: &str| match pattern.strip_prefix("*.") {
        Some(domain) => host == domain || host.strip_suffix(domain).is_some_and(|h| h.ends_with('.')),
        None => pattern == "*" || host == pattern,
    };
    SERVICES.iter().any(|(pattern, meeting)| fits(pattern) && meeting(path)).then_some(address)
}

/// The `https` addresses in a free text, in the order they stand.
fn addresses(text: &str) -> impl Iterator<Item = &str> {
    text.match_indices("https://").map(|(at, _)| {
        let rest = &text[at..];
        let end = rest.find(|c: char| c.is_whitespace() || c.is_control() || matches!(c, '<' | '>' | '"' | '\'' | '`')).unwrap_or(rest.len());
        let mut found = rest[..end].trim_end_matches(['.', ',', ';', ':', '!', '?', '*', '|']);
        for (open, close) in [('(', ')'), ('[', ']'), ('{', '}')] {
            while found.ends_with(close) && found.matches(close).count() > found.matches(open).count() {
                found = found[..found.len() - 1].trim_end_matches(['.', ',', ';']);
            }
        }
        found
    })
}

/// The address a meeting property of the event's lines gives: `CONFERENCE` (a video one before the others), then the others.
fn own_property(src: &[String]) -> Option<&str> {
    let mut lines = Vec::new();
    let mut i = 0;
    while i < src.len() {
        let (name, params, value) = ics::split_line(&src[i]);
        if name == "BEGIN" {
            // a reminder has properties of its own
            i = ics::block_end(src, i);
            continue;
        }
        let video = params.iter().any(|(k, v)| k == "FEATURE" && v.to_ascii_uppercase().split(',').any(|f| f.trim().trim_matches('"') == "VIDEO"));
        // the value is read out of the line, so that it lives as long as the event
        let value = src[i].len().checked_sub(value.len()).map(|at| &src[i][at..]).unwrap_or("");
        let rank = if name == "CONFERENCE" { Some(usize::from(!video)) } else { MEETING_PROPERTIES.iter().position(|p| *p == name).map(|p| p + 2) };
        if let (Some(rank), Some(address)) = (rank, https(value)) {
            lines.push((rank, address));
        }
        i += 1;
    }
    lines.into_iter().min_by_key(|l| l.0).map(|l| l.1)
}

/// The join link of `e` (CAL-055), none when it has no sign of one.
pub fn link(e: &Event) -> Option<&str> {
    own_property(&e.src).or_else(|| known(&e.url)).or_else(|| addresses(&e.location).find_map(known)).or_else(|| addresses(&e.description).find_map(known)).or_else(|| web_address(&e.url).filter(|_| e.location.trim().is_empty()))
}

#[cfg(test)]
#[path = "join_tests.rs"]
mod tests;
