//! What a download through a link source is made of before any byte moves (EXT-441, EXT-449, EXT-450, EXT-452): which row can be downloaded, the
//! person's choice of size and location, what the file's name already says about it, the words of the list and the name of the saved file.
//! Pure: no network, no vault, no window. Every text of a server is hostile input here too.

use crate::i18n::{tr, tr_args};
use crate::media::remake::{Choice, Format, Location, Refusal, Size};

/// What a row that can be downloaded needs besides its link (EXT-447).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Download {
    /// the account of the add-on that found it
    pub account: String,
    /// the address of the file on the server, as the hit gave it
    pub url: String,
    /// the title of the hit, a plain line: its ending is the only hint of the kind of file before the fetch
    pub title: String,
}

/// One download a person asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    /// the add-on of the list
    pub owner: String,
    pub file: Download,
    pub choice: Choice,
    /// the web link that the pick wrote: what the file's embed replaces
    pub placeholder: String,
}

/// The settings of an add-on as a start: an unknown or missing word is the default (EXT-449).
pub fn start_choice(size: Option<&str>, location: Option<&str>) -> Choice {
    let usual = Choice::default();
    Choice { size: size.and_then(Size::from_word).unwrap_or(usual.size), location: location.and_then(Location::from_word).unwrap_or(usual.location) }
}

pub fn next_size(size: Size) -> Size {
    let at = Size::ALL.iter().position(|s| *s == size).unwrap_or(0);
    Size::ALL[(at + 1) % Size::ALL.len()]
}

pub fn other_location(location: Location) -> Location {
    match location {
        Location::Keep => Location::Remove,
        Location::Remove => Location::Keep,
    }
}

/// The kind of file the ending of a name claims, for the kinds that Shale can't treat like the others. Only a hint: after the fetch the bytes decide.
fn hint(name: &str) -> Option<Format> {
    let ending = name.rsplit_once('.')?.1.to_ascii_lowercase();
    match ending.as_str() {
        "gif" => Some(Format::Gif),
        "heic" | "heif" | "hif" => Some(Format::Heic),
        "avif" => Some(Format::Avif),
        "tif" | "tiff" | "dng" | "cr2" | "cr3" | "nef" | "arw" | "orf" | "rw2" | "raf" | "pef" | "srw" => Some(Format::Tiff),
        _ => None,
    }
}

/// What can be said of a choice before the fetch (EXT-452).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outlook {
    Plain,
    /// the picture the server made of it, never larger than these pixels
    ServerPicture(u32),
    Refused(Refusal),
}

pub fn outlook(name: &str, choice: Choice) -> Outlook {
    let Some(kind) = hint(name) else { return Outlook::Plain };
    match (choice.size.long_side(), choice.location) {
        (None, Location::Keep) => Outlook::Plain,
        (None, Location::Remove) => Outlook::Refused(Refusal::CannotOpen(kind)),
        // a GIF is decoded by Shale, but its location is not read
        (Some(_), Location::Keep) if kind == Format::Gif => Outlook::Refused(Refusal::CannotKeep),
        (Some(_), Location::Keep) => Outlook::Refused(Refusal::CannotOpen(kind)),
        (Some(_), Location::Remove) if kind == Format::Gif => Outlook::Plain,
        (Some(side), Location::Remove) => Outlook::ServerPicture(side),
    }
}

pub fn size_words(size: Size) -> String {
    match size.long_side() {
        None => tr("link-download-original"),
        Some(side) => tr_args("link-download-pixels", &[("side", &side.to_string())]),
    }
}

pub fn location_words(location: Location) -> String {
    match location {
        Location::Keep => tr("link-download-with-location"),
        Location::Remove => tr("link-download-without-location"),
    }
}

/// What the chosen row says will be saved (EXT-450), or why this file can't be saved like this.
pub fn row_words(name: &str, choice: Choice) -> String {
    let size = match outlook(name, choice) {
        Outlook::Refused(why) => return refusal_words(why),
        Outlook::ServerPicture(side) => tr_args("link-download-up-to", &[("side", &side.to_string())]),
        Outlook::Plain => size_words(choice.size),
    };
    format!("{size}, {}", location_words(choice.location))
}

/// The sentence of a [`Refusal`] in the language of the window.
pub fn refusal_words(why: Refusal) -> String {
    match why {
        Refusal::Unknown => tr("link-refusal-unknown"),
        Refusal::CannotOpen(format) => tr_args("link-refusal-cannot-open", &[("format", format.name())]),
        Refusal::Animated => tr("link-refusal-animated"),
        Refusal::TooLarge => tr("link-refusal-too-large"),
        Refusal::Broken => tr("link-refusal-broken"),
        Refusal::CannotKeep => tr("link-refusal-cannot-keep"),
        Refusal::ServerPicture => tr("link-refusal-server-picture"),
        Refusal::NotCertain => tr("link-refusal-not-certain"),
    }
}

/// The ending a file is saved under, told by its content alone; none for content that is no picture Shale saves (so that a web page or a program
/// with a picture's name is never saved). The RAW files that are not TIFF are told by their own first bytes.
pub fn ending_of(bytes: &[u8]) -> Option<&'static str> {
    if let Some(format) = Format::of(bytes) {
        return Some(format.extension());
    }
    match bytes {
        [_, _, _, _, b'f', b't', b'y', b'p', b'c', b'r', b'x', b' ', ..] => Some("cr3"),
        [b'F', b'U', b'J', b'I', b'F', b'I', b'L', b'M', b'C', b'C', b'D', b'-', b'R', b'A', b'W', ..] => Some("raf"),
        [b'I', b'I', b'R', b'O' | b'S', ..] | [b'M', b'M', b'O', b'R', ..] => Some("orf"),
        [b'I', b'I', b'U', 0, ..] => Some("rw2"),
        _ => None,
    }
}

/// Room kept for the ending and the number that [`crate::media::save_bytes`] may add.
const ENDING_ROOM: usize = 12;

/// The name a downloaded file is saved under: the stem of `server_name`, else of `title`, made safe for every system and for a link, and `ending`
/// (never the ending the server claims).
pub fn file_name(server_name: &str, title: &str, ending: &str) -> String {
    let stem = [server_name, title].into_iter().find_map(|name| {
        let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
        let safe = crate::media::outside_file_name(stem);
        let safe: String = safe.chars().map(|c| if matches!(c, '[' | ']' | '#' | '^') { '-' } else { c }).collect();
        let safe = crate::fsutil::portable_name(&safe, crate::fsutil::MADE_NAME_MAX - ENDING_ROOM);
        let safe = safe.trim().trim_start_matches('.').trim_end_matches(['.', ' ']).to_string();
        (!safe.is_empty()).then_some(safe)
    });
    format!("{}.{ending}", stem.unwrap_or_else(|| "picture".to_string()))
}

#[cfg(test)]
#[path = "link_file_tests.rs"]
mod tests;
