//! The chat archive's part of the search of the history by block id (CHAT-571, `note_rules::Reach`): who a note is (its type, account, room and day or month), whether it holds a
//! saved message with a block id, the previews of a message in the quotes of replies, and the copies of a message's block that no rule can take out. The core's history purge
//! asks these through the registry and never names this module. All of it is pure: a text in, an answer out.

use super::render::{anchor, DELETED};
use super::{notes, transcript};
use crate::note_rules::{Held, Identity, Reach};

/// The reach of the notes of the chat archive.
pub fn reach() -> Reach {
    Reach { block_id: anchor, identity, held, previews, copies, quotes }
}

/// The day of a note: the first 10 characters of its `date`, or its `month` (7 characters) when it has none; None when the value is no date.
fn when_of(text: &str) -> Option<String> {
    match notes::front_value(text, "date") {
        Some(d) => d.get(..10).filter(|d| crate::time::parse_ymd(d).is_some()).map(String::from),
        None => notes::front_value(text, "month").filter(|m| m.len() == 7 && crate::time::parse_ymd(&format!("{m}-01")).is_some()),
    }
}

/// Who a chat note is: its type, account and room, and its day or month. A field that is missing makes no identity (nothing is then taken for the same note).
fn identity(text: &str) -> Option<Identity> {
    let kind = notes::kind_of(text)?;
    let account = notes::front_value(text, "account")?;
    let room = notes::front_value(text, "room-id")?;
    Some(Identity { who: vec![kind.type_name().to_string(), account, room], when: when_of(text)? })
}

/// Does the note hold the message with the block id `id`, and is its text still there?
fn held(text: &str, id: &str) -> Held {
    match transcript::parse(crate::vault::without_mark(text)).msgs.iter().find(|m| m.anchor == id) {
        None => Held::No,
        Some(m) if m.body == DELETED => Held::Deleted,
        Some(_) => Held::Live,
    }
}

/// The line without its line end, and the line end (`\n`, `\r\n` or none).
fn split_end(line: &str) -> (&str, &str) {
    let body = line.strip_suffix('\n').unwrap_or(line);
    let body = body.strip_suffix('\r').unwrap_or(body);
    (body, &line[body.len()..])
}

/// A quote line `> ↩ **Name**: [[note#^id|preview]]` with the preview of every link whose key is in `keys` (`[[note#^id|`) replaced by `message`; None when it has none to change.
fn forget_in_line(line: &str, keys: &[String]) -> Option<String> {
    if !line.starts_with("> ↩ ") {
        return None;
    }
    let mut now = line.to_string();
    let mut changed = false;
    for key in keys {
        let mut from = 0;
        while let Some(at) = now[from..].find(key.as_str()) {
            let start = from + at + key.len();
            let Some(len) = now[start..].find("]]") else { break };
            if &now[start..start + len] != "message" {
                now.replace_range(start..start + len, "message");
                changed = true;
            }
            from = start + "message".len();
        }
    }
    changed.then_some(now)
}

/// The text with the preview of the message `id` taken out of the quote lines that link to one of the notes `targets` (by the name a link has: the file name without `.md`).
/// Only those lines change, and of them only the preview: every other byte stays, the line ends too.
fn previews(text: &str, id: &str, targets: &[String]) -> Option<String> {
    let keys: Vec<String> = targets.iter().map(|t| format!("[[{t}#^{id}|")).collect();
    let mut out = String::with_capacity(text.len());
    let mut changed = false;
    for line in text.split_inclusive('\n') {
        let (body, end) = split_end(line);
        match forget_in_line(body, &keys) {
            Some(new) => {
                changed = true;
                out.push_str(&new);
            }
            None => out.push_str(body),
        }
        out.push_str(end);
    }
    changed.then_some(out)
}

/// The names of the notes that the quote lines of the text link to for the message `id`, where the preview still shows a text (`[[name#^id|text]]` on a `> ↩ ` line).
fn quotes(text: &str, id: &str) -> Vec<String> {
    let key = format!("#^{id}|");
    let mut out = vec![];
    for line in text.lines().filter(|l| l.starts_with("> ↩ ")) {
        let mut from = 0;
        while let Some(at) = line[from..].find(&key) {
            let at = from + at;
            let start = at + key.len();
            let preview = line[start..].split("]]").next().unwrap_or("");
            if let (Some(open), true) = (line[..at].rfind("[["), preview != "message") {
                let name = line[open + 2..at].to_string();
                if !out.contains(&name) {
                    out.push(name);
                }
            }
            from = start;
        }
    }
    out
}

/// Does the line end with the block id `id` (a space or the start of the line before the `^`)? A link `[[note#^id]]` and a mention `note#^id` do not.
fn ends_with_id(line: &str, id: &str) -> bool {
    let l = line.trim_end();
    l.strip_suffix(id).and_then(|r| r.strip_suffix('^')).is_some_and(|r| r.is_empty() || r.ends_with([' ', '\t']))
}

/// How many lines end with the block id `id` without being the place of the message itself: a quoted, an indented or a hand-made copy of its block.
fn copies(text: &str, id: &str) -> usize {
    let ends = text.lines().filter(|l| ends_with_id(l, id)).count();
    // (a message has one line that carries its id: the end of its block, or its header in the older layouts)
    let own = usize::from(notes::kind_of(text).is_some() && held(text, id) != Held::No);
    ends.saturating_sub(own)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "m-00000000000000aa";

    fn note(date: &str, body: &str) -> String {
        format!("---\ntype: chat-archive\nnetwork: matrix\naccount: \"@ada:x\"\nroom-id: \"!r:x\"\n{date}\n---\n\n# Dev\n\n#### 09:12 · ada:x\n\n*@ada:x*\n\n{body}\n")
    }

    // spec: CHAT-571
    #[test]
    fn chat_571_a_note_is_the_same_note_by_type_account_room_and_day_or_month_and_a_missing_field_gives_none() {
        // the break: in `identity` take the room from `account`, or fall back to a day when `date` is no date; or in `Identity::same` compare only the first fields
        let day = identity(&note("date: 2026-11-27", &format!("hi ^{ID}"))).unwrap();
        let month = identity(&note("month: 2026-11", &format!("hi ^{ID}"))).unwrap();
        assert!(day.same(&month) && month.same(&day), "a month and a day of it");
        let other_day = identity(&note("date: 2026-11-28", "x")).unwrap();
        assert!(!day.same(&other_day), "another day");
        assert!(!identity(&note("date: 2026-12-01", "x")).unwrap().same(&month), "another month");
        assert!(identity(&note("date: 2026-11-27T09:12:00", "x")).is_some_and(|i| i.when == "2026-11-27"), "the first 10 characters");
        assert_eq!(identity(&note("date: nonsense", "x")), None);
        assert_eq!(identity(&note("month: 2026-1", "x")), None);
        assert_eq!(identity(&note("", "x")), None, "no day, no month");
        assert_eq!(identity(&note("date: 2026-11-27", "x").replace("room-id: \"!r:x\"\n", "")), None, "no room");
        assert_eq!(identity(&note("date: 2026-11-27", "x").replace("type: chat-archive", "type: chat-thread")).map(|i| i.who[0].clone()).as_deref(), Some("chat-thread"));
        assert!(!identity(&note("date: 2026-11-27", "x").replace("@ada:x", "@bob:x")).unwrap().same(&day), "another account");
    }

    // spec: CHAT-571
    #[test]
    fn chat_571_a_message_is_held_live_or_deleted_and_a_preview_is_the_only_thing_a_quote_gives_up() {
        // the break: in `forget_in_line` replace more than the text between `|` and `]]`, or in `split_end` drop the `\r` of the line end
        let t = note("date: 2026-11-27", &format!("secret ^{ID}"));
        assert_eq!(held(&t, ID), Held::Live);
        assert_eq!(held(&t.replace("secret", DELETED), ID), Held::Deleted);
        assert_eq!(held(&t, "m-00000000000000bb"), Held::No);
        let quote = format!("---\ntype: chat-archive\n---\n\n> ↩ **Ben**: [[Dev 2026-11-27#^{ID}|the secret]] and [[Other#^{ID}|keep]]\r\nline two\r\n> ↩ **Ben**: [[Dev 2026-11-27#^{ID}|message]]\n");
        let got = previews(&quote, ID, &["Dev 2026-11-27".to_string()]).unwrap();
        assert_eq!(got, quote.replace("|the secret]]", "|message]]"), "only the preview of the link to that note");
        assert_eq!(previews(&got, ID, &["Dev 2026-11-27".to_string()]), None, "a second time changes nothing");
        assert_eq!(previews(&quote, ID, &["Elsewhere".to_string()]), None);
    }

    // spec: CHAT-571
    #[test]
    fn chat_571_a_copy_is_a_line_that_ends_with_the_id_and_is_not_the_place_of_the_message_or_a_link() {
        // the break: in `ends_with_id` drop the check of what stands before the `^` (a mention `note#^id` is then a copy), or in `copies` do not subtract the message's own place
        let t = note("date: 2026-11-27", &format!("secret ^{ID}"));
        assert_eq!(copies(&t, ID), 0, "the message's own place");
        let more = format!("{t}\n> secret ^{ID}\n\n    indented ^{ID}\r\n\nsee [[Dev#^{ID}]] and Dev#^{ID}\n");
        assert_eq!(copies(&more, ID), 2, "a quoted and an indented copy; a link and a mention are none");
        assert_eq!(copies(&format!("my own words ^{ID}\n"), ID), 1, "a note of the person's");
        assert_eq!(copies("nothing\n", ID), 0);
    }

    // spec: CHAT-571
    #[test]
    fn chat_571_the_quotes_of_a_message_name_the_notes_they_link_to_while_a_preview_still_shows_a_text() {
        // the break: in `quotes` leave out the test of the preview `message`, or take the name from the wrong `[[`
        let text = format!("---\ntype: chat-archive\n---\n\n> ↩ **Ben**: [[Old name#^{ID}|the text]]\r\n> ↩ **Ben**: [[Done#^{ID}|message]]\n> not a quote [[Mine#^{ID}|text]]\n");
        assert_eq!(quotes(&text, ID), vec!["Old name".to_string()]);
        assert!(quotes(&text, "m-00000000000000bb").is_empty());
    }
}
