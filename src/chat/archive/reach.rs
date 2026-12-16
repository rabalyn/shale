//! The chat archive's part of the search of the history by block id (CHAT-571, `note_rules::Reach`): who a note is (its type, account, room and day or month), whether it holds a
//! saved message with a block id, the previews of a message in the quotes of replies, and the copies of a message's block that no rule can take out. The core's history purge
//! asks these through the registry and never names this module. All of it is pure: a text in, an answer out.

use super::render::{anchor, DELETED};
use super::{follow, notes, owned, transcript};
use crate::note_rules::{Held, Identity, Reach};

/// The reach of the notes of the chat archive.
pub fn reach() -> Reach {
    Reach { block_id: anchor, identity, held, previews, copies, quotes, forget, unclear, deleted }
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

/// The text with the message `id` taken out (CHAT-576): only a text that holds the message with its text, or a quote that still shows a preview of it, is changed (a version in which the
/// message is deleted already, and the check line of a typed one, stay as they are, byte for byte), and one whose check line cannot be read for sure is not changed at all.
fn forget(text: &str, id: &str) -> Option<String> {
    let bare = crate::vault::without_mark(text);
    if held(bare, id) != Held::Live && quotes(bare, id).is_empty() {
        return None;
    }
    follow::redact_by_block(text, id)
}

/// Does the text hold the message `id` **with its text** and cannot be cleaned of it for sure, because its check line is foreign, damaged or cut (what the person wrote below it
/// cannot be told apart then, OWN-016, OWN-027)? Such a version is counted by the search and never changed (CHAT-576). A version in which the message is deleted already has nothing
/// to clean and is not unclear.
fn unclear(text: &str, id: &str) -> bool {
    let bare = crate::vault::without_mark(text);
    bare.contains(&format!("^{id}")) && !owned::line_is_readable(bare) && held(bare, id) == Held::Live
}

/// The deleted messages of a note that nothing vouches for as typed by a person, `(block id, "day time")`, and how many deleted messages were left out because they were (CHAT-576).
/// A message is deleted when its block is exactly the text of a deletion (`DELETED`). Shale's own deletion takes the entry of the message out of the check line, so **an entry that is
/// still in a readable check line means that a person typed the text** (or a rule that does not delete): that message is left out and counted. No entry, or no readable line (missing,
/// damaged, foreign): it cannot be told, and the message is returned. Pure: a text in, an answer out.
fn deleted(text: &str) -> (Vec<(String, String)>, usize) {
    let bare = crate::vault::without_mark(text);
    let doc = transcript::parse(&crate::own::canon::unix(bare));
    let mut found: Vec<(String, String)> = vec![];
    let mut typed = 0;
    for m in doc.msgs.iter().filter(|m| m.body == DELETED) {
        if found.iter().any(|(id, _)| *id == m.anchor) {
            continue;
        }
        if doc.line.iter().any(|e| e.id == m.anchor) {
            typed += 1;
        } else {
            found.push((m.anchor.clone(), m.stamp.clone()));
        }
    }
    (found, typed)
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

    use crate::own::canon::value;
    use crate::own::line::{attach, Entry};

    fn gone_note(date: &str) -> String {
        note(date, &format!("{DELETED} ^{ID}"))
    }

    fn entry(id: &str) -> Entry {
        Entry { id: id.into(), value: value(id) }
    }

    // spec: CHAT-576
    #[test]
    fn chat_576_a_deleted_message_is_listed_unless_its_entry_is_still_in_a_readable_line_and_its_time_is_the_one_the_note_shows() {
        // the break: in `deleted` list a message whose entry is in the line (or leave out the check of the entry), or take the time from anywhere but the message
        let gone = gone_note("date: 2026-11-27");
        assert_eq!(deleted(&gone), (vec![(ID.to_string(), "2026-11-27 09:12".to_string())], 0));
        let typed = attach(&gone, &[entry(ID)]);
        assert_eq!(deleted(&typed), (vec![], 1), "the entry is still there: a person typed it");
        let other = attach(&gone, &[entry("m-00000000000000bb")]);
        assert_eq!(deleted(&other).0.len(), 1, "the entry of another message vouches for nothing");
        for line in ["<!-- shale: check 1 sha256-64 oops -->", "<!-- shale: check 2 other m-00000000000000aa=0000000000000000 -->"] {
            assert_eq!(deleted(&format!("{gone}\n{line}\n")), (vec![(ID.to_string(), "2026-11-27 09:12".to_string())], 0), "a damaged or foreign line cannot tell: {line}");
        }
        assert_eq!(deleted(&format!("\u{feff}{gone}")).0.len(), 1, "behind a byte order mark");
        assert_eq!(deleted(&gone.replace('\n', "\r\n")).0.len(), 1, "with CRLF line ends");
        assert_eq!(deleted(&note("date: 2026-11-27", &format!("secret ^{ID}"))), (vec![], 0), "a live message is none");
        let month = format!("---\ntype: chat-archive\naccount: \"@ada:x\"\nroom-id: \"!r:x\"\nmonth: 2026-11\n---\n\n**Ada** · 2026-11-20 14:05 · @ada:x ^{ID}\n\n{DELETED}\n");
        assert_eq!(deleted(&month), (vec![(ID.to_string(), "2026-11-20 14:05".to_string())], 0), "the time the monthly note shows");
    }

    // spec: CHAT-576
    #[test]
    fn chat_576_a_message_is_taken_out_by_its_block_id_only_where_its_text_is_and_what_the_person_wrote_below_it_and_a_deleted_version_keep_every_byte() {
        // the break: in `forget` change a version in which the message is deleted already, or in `redact_by_block` cut the blocks, or drop the check of the line
        let own = crate::own::blocks::wrap("my own words");
        let live = note("date: 2026-11-27", &format!("secret ^{ID}\n\n{own}"));
        let done = forget(&live, ID).expect("the text is taken out");
        assert!(done.contains(DELETED) && !done.contains("secret") && done.contains(&own), "{done}");
        assert_eq!(forget(&done, ID), None, "a second time changes nothing");
        let gone = gone_note("date: 2026-11-27");
        assert_eq!(forget(&gone, ID), None, "a version in which it is deleted already keeps its bytes, also its check line");
        assert_eq!(forget(&attach(&gone, &[entry(ID)]), ID), None, "even a typed one");
        assert_eq!(forget(&live, "m-00000000000000bb"), None, "another message");
        // a line that cannot be read: what is the person's cannot be told apart, the version is counted and left as it is
        for line in ["<!-- shale: check 2 other m-00000000000000aa=0000000000000000 -->", "<!-- shale: check 1 sha256-64 oops -->"] {
            let unreadable = format!("{live}\n{line}\n");
            assert!(unclear(&unreadable, ID) && forget(&unreadable, ID).is_none(), "{line}");
        }
        assert!(!unclear(&live, ID) && !unclear(&gone, ID) && !unclear(&format!("{gone}\n<!-- shale: check 2 other x -->\n"), ID), "only a version with the text and a line that cannot be read");
        // the mark stays, and a quote that still shows a preview of the message loses it without the message being in the note
        let marked = forget(&format!("\u{feff}{live}"), ID).unwrap();
        assert!(marked.starts_with('\u{feff}') && !marked[3..].starts_with('\u{feff}') && marked.contains(DELETED));
        let quote = format!("---\ntype: chat-archive\naccount: \"@ada:x\"\nroom-id: \"!r:x\"\ndate: 2026-11-27\n---\n\n#### 09:12 · ben:x\n\n*@ben:x*\n\n> ↩ **Ada**: [[Dev#^{ID}|the secret]]\n\nanswer ^m-00000000000000cc\n");
        assert!(forget(&quote, ID).is_some_and(|t| t.contains("|message]]") && !t.contains("the secret")));
        // the event id of a message that could not be read leaves the list once its text goes
        let event = "$e:x";
        let id = anchor(event);
        let waiting = crate::chat::archive::notes::track_undecrypted(&note("date: 2026-11-27", &format!("secret ^{id}")), &[(event, true), ("$other:x", true)]);
        let after = forget(&waiting, &id).unwrap();
        assert_eq!(crate::chat::archive::notes::undecrypted_ids(&after), vec!["$other:x".to_string()]);
    }
}
