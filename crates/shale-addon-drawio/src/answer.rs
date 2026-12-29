//! How large an answer may be (DIO-093): a message over 1 MiB is never sent (`write_message` refuses it and the SDK has nobody to tell), so the
//! host would wait for an answer that does not come. Every answer is measured before it goes out and one that cannot fit is a plain sentence
//! instead; the index of a file, whose texts have no size of their own, is cut at the end to a share of the room (DIO-092).

use serde_json::Value;
use shale_addon_sdk::error::internal;
use shale_source_protocol::framing::{RpcError, MAX_LINE};
use shale_source_protocol::{IndexedFile, MAX_OPEN_NOTES, MAX_OPEN_TEXT};

/// The most bytes of the JSON of an answer: a message may have [`MAX_LINE`] and the rest is the envelope.
pub const MAX_ANSWER: usize = MAX_LINE - 4096;

/// What an entry of a list costs besides its text, in bytes (quotes, comma, brackets of a page or a file).
const FILE_OVERHEAD: usize = 96;
const PAGE_OVERHEAD: usize = 96;

/// The sentence of a file whose pages did not fit at all.
const TOO_BIG: &str = "The index of this file is too large to be sent: it is not searched.";

/// `json` itself, or an error when it would be more than [`MAX_ANSWER`] bytes.
pub fn within_message(json: Value) -> Result<Value, RpcError> {
    let bytes = serde_json::to_vec(&json).map_err(internal)?;
    if bytes.len() > MAX_ANSWER {
        return Err(internal("The answer of the add-on is too large for one message."));
    }
    Ok(json)
}

/// An upper bound of the JSON of a text: every byte may need an escape, and the quotes.
fn cost(text: &str) -> usize {
    text.len().saturating_mul(2).saturating_add(3)
}

/// The texts of `list` that fit in what is left of `room`, from the front.
fn take_within(list: Vec<String>, used: &mut usize, room: usize) -> Vec<String> {
    let mut kept = Vec::new();
    for text in list {
        let c = cost(&text);
        if used.saturating_add(c) > room {
            break;
        }
        *used += c;
        kept.push(text);
    }
    kept
}

/// One file's index cut to `room` bytes: the pages from the front while their names fit, and of each page the texts and then the links from the
/// front while they fit. A file none of whose pages fit has the sentence [`TOO_BIG`] as its error.
fn fit_file(mut file: IndexedFile, room: usize) -> IndexedFile {
    let mut used = cost(&file.file).saturating_add(file.error.as_deref().map_or(0, cost)).saturating_add(FILE_OVERHEAD);
    let had_pages = !file.pages.is_empty();
    let mut kept = Vec::new();
    for mut page in std::mem::take(&mut file.pages) {
        let fixed = cost(&page.id).saturating_add(cost(&page.name)).saturating_add(PAGE_OVERHEAD);
        if used.saturating_add(fixed) > room {
            break;
        }
        used += fixed;
        page.texts = take_within(page.texts, &mut used, room);
        page.links = take_within(page.links, &mut used, room);
        kept.push(page);
    }
    if kept.is_empty() && had_pages {
        file.error = Some(TOO_BIG.to_string());
    }
    file.pages = kept;
    file
}

/// The files of an index answer, each cut to an equal share of [`MAX_ANSWER`], so that the whole always fits.
pub fn fit_index(files: Vec<IndexedFile>) -> Vec<IndexedFile> {
    let room = MAX_ANSWER / files.len().max(1);
    files.into_iter().map(|f| fit_file(f, room)).collect()
}

/// A sentence for the person, without a control character other than a line break or a tab, at most [`MAX_OPEN_TEXT`] characters.
pub fn sentence(text: &str) -> String {
    text.chars().filter(|c| !c.is_control() || matches!(c, '\n' | '\t')).take(MAX_OPEN_TEXT).collect()
}

/// The notes of `diagram/open`: at most [`MAX_OPEN_NOTES`], the last of them says how many more there were.
pub fn fit_notes(notes: Vec<String>) -> Vec<String> {
    if notes.len() <= MAX_OPEN_NOTES {
        return notes.iter().map(|n| sentence(n)).collect();
    }
    let shown = MAX_OPEN_NOTES - 1;
    let mut out: Vec<String> = notes.iter().take(shown).map(|n| sentence(n)).collect();
    out.push(format!("{} more notes about the file are not shown.", notes.len() - shown));
    out
}
