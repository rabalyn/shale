//! The search of the history by block id (#1483, CHAT-571): a deleted message is found in every version of the history, not only in the note at the path it has now; only the
//! same note is changed there; a note of the person keeps every byte; what is not cleaned is counted and said. Against real `git`: one vault with its own `.git` (`Lab`), and two
//! devices over a bare remote for the question of CHAT-448.

use super::purge_names_tests::{anchor, commit_in, head, join, later_note, path, purged, put_at, red, secret_note, Lab, DIR, EVENT, SECRET};
use super::purge_sync_tests::objects;
use crate::git::names;
use crate::git::purge::*;
use crate::git::tests::{read, write, Env};
use crate::git::{Options, TreeLock};
use std::fs;

/// The front matter lines of the note of the room that the deletion is in.
const SAME: &str = "account: \"@ada:x\"\nroom-id: \"!r:x\"\ndate: 2026-11-27";
/// The same room another day, another room and another account.
const OTHER_DAY: &str = "account: \"@ada:x\"\nroom-id: \"!r:x\"\ndate: 2026-11-28";
pub(super) const OTHER_ROOM: &str = "account: \"@ada:x\"\nroom-id: \"!other:x\"\ndate: 2026-11-27";
const OTHER_ACCOUNT: &str = "account: \"@bob:x\"\nroom-id: \"!r:x\"\ndate: 2026-11-27";

/// A chat note with the front matter `front` that holds the message of `EVENT` with the text `body`.
fn chat(front: &str, body: &str) -> String {
    format!("---\ntype: chat-archive\nnetwork: matrix\n{front}\n---\n\n# Dev\n\n#### 09:12 · ada:x\n\n*@ada:x*\n\nhello ^m-0000000000000001\n\n*09:13*\n\n{body} ^{}\n", anchor(EVENT))
}

/// The note of the first version of the archive (one note for a month).
fn monthly(body: &str) -> String {
    format!("---\ntype: chat-archive\naccount: \"@ada:x\"\nroom-id: \"!r:x\"\nmonth: 2026-11\n---\n\n# Dev – 2026-11\n\n**Ada** · 2026-11-27 09:13 · @ada:x ^{}\n\n{body}\n", anchor(EVENT))
}

/// The note the deletion is in now.
fn now_name() -> Vec<u8> {
    join(DIR, b"Dev 2026-11-27.md")
}

fn remain(note: &str, versions: usize, reason: Reason) -> Remain {
    Remain { note: note.to_string(), versions, reason }
}

/// A run that is finished except for remains: the remains, and what it found otherwise.
fn left(out: Outcome) -> (Vec<Remain>, Outcome) {
    let Outcome::Left { paths, remains, rest } = out else { panic!("left: {out:?}") };
    assert!(paths.is_empty(), "{paths:?}");
    (remains, *rest)
}

fn bytes_of(lab: &Lab, blob: &str) -> Vec<u8> {
    lab.git_bytes(&["cat-file".into(), "blob".into(), blob.into()]).unwrap()
}

/// The blob of the file `name` in the commit `rev`.
fn blob(lab: &Lab, rev: &str, name: &[u8]) -> String {
    lab.blob_at(rev, name).unwrap_or_else(|| panic!("{} is in {rev}", String::from_utf8_lossy(name)))
}

fn write_bytes(lab: &Lab, name: &[u8], bytes: &[u8]) {
    let p = lab.vault.join(path(name));
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, bytes).unwrap();
}

/// The file `name` is gone from the working tree (the note that was moved: the next commit holds it under its new name).
fn remove(lab: &Lab, name: &[u8]) {
    fs::remove_file(lab.vault.join(path(name))).unwrap();
}

// spec: CHAT-571, CHAT-446
#[test]
fn chat_571_a_note_that_was_moved_and_renamed_twice_loses_the_text_in_every_version_and_every_commit_keeps_its_files() {
    let lab = Lab::new("ps-moved");
    let (first, second, now) = (b"Inbox/Dev.md".to_vec(), b"Archive/Room 2026-11.md".to_vec(), now_name());
    lab.put(&first, &secret_note());
    lab.commit("one");
    remove(&lab, &first);
    lab.put(&second, &format!("{}\n*09:20*\n\nmore ^m-0000000000000002\n", secret_note().trim_end()));
    lab.commit("two");
    remove(&lab, &second);
    lab.put(&now, &later_note());
    lab.commit("three");
    let names_before: Vec<Vec<Vec<u8>>> = lab.commits().iter().map(|c| lab.names_at(c)).collect();
    assert!(lab.all().contains("hunter2"));
    let out = lab.run(&[red(&now)]);
    // the break: in `search::Run::applies` leave out the branch of the identity (only a version at a path of the deletion is changed): the two earlier names keep the text
    assert_eq!(purged(&out), (3, false), "{out:?}");
    assert!(!lab.all().contains("hunter2"), "no object of the history holds the text");
    let after: Vec<Vec<Vec<u8>>> = lab.commits().iter().map(|c| lab.names_at(c)).collect();
    assert_eq!(after, names_before, "every commit has its files under the names of then");
    for (c, name) in lab.commits().iter().zip([&first, &second, &now]) {
        assert!(lab.content(&blob(&lab, c, name)).contains("*Message deleted*"), "{}", String::from_utf8_lossy(name));
    }
}

// spec: CHAT-571
#[test]
fn chat_571_the_note_of_a_month_and_the_note_of_a_day_of_the_same_room_are_the_same_note() {
    let lab = Lab::new("ps-month");
    let old = b"Chat/Dev 2026-11.md".to_vec();
    lab.put(&old, &monthly(SECRET));
    lab.commit("one");
    lab.put(&now_name(), &secret_note());
    lab.commit("two");
    assert!(lab.all().contains("hunter2"));
    remove(&lab, &old); // (a file that is still in the vault is said, see the test of it)
    let out = lab.run(&[red(&now_name())]);
    // the break: in `note_rules::Identity::same` compare `when` for equality only (a `month` and a `date` are then two notes and the monthly note stays)
    assert_eq!(purged(&out), (2, false), "{out:?}");
    assert!(!lab.all().contains("hunter2"));
    assert!(lab.content(&blob(&lab, &lab.commits()[0], &old)).contains("*Message deleted*"));
}

// spec: CHAT-571
#[test]
fn chat_571_a_note_of_the_person_that_mentions_links_and_embeds_the_id_keeps_every_byte_in_every_version() {
    let lab = Lab::new("ps-person");
    let id = anchor(EVENT);
    let mine = format!("my own words\n\nsee [[Dev 2026-11-27#^{id}]]\n\n![[Dev 2026-11-27#^{id}]]\n\nthe id is Dev#^{id}\n\nand [[Dev 2026-11-27#^{id}|my words about it]]\n");
    lab.put(b"Mine.md", &mine);
    lab.put(&now_name(), head());
    lab.commit("one");
    lab.put(&now_name(), &secret_note());
    lab.commit("two");
    lab.put(&now_name(), &later_note());
    lab.commit("three");
    let before: Vec<String> = lab.commits().iter().map(|c| blob(&lab, c, b"Mine.md")).collect();
    assert!(before.windows(2).all(|w| w[0] == w[1]), "the same blob in every commit");
    let out = lab.run(&[red(&now_name())]);
    // the break: in `search::Run::applies` take a text for a chat note without asking `note_rules::held_in` (or in `reach::copies` count a line `Dev#^id`): the note is changed or reported
    assert_eq!(purged(&out), (2, false), "no remains: a plain link, embed or mention is no copy, {out:?}");
    let after: Vec<String> = lab.commits().iter().map(|c| blob(&lab, c, b"Mine.md")).collect();
    assert_eq!(after, before, "not a byte changed, in no version");
    assert_eq!(lab.content(&after[0]), mine);
}

// spec: CHAT-571
#[test]
fn chat_571_the_same_id_in_a_note_of_another_room_account_or_day_stays_and_is_reported() {
    let lab = Lab::new("ps-identity");
    lab.put(&now_name(), &secret_note());
    let others = [("Other/room.md", OTHER_ROOM), ("Other/account.md", OTHER_ACCOUNT), ("Other/day.md", OTHER_DAY)];
    for (name, front) in others {
        lab.put(name.as_bytes(), &chat(front, SECRET));
    }
    lab.commit("one");
    let before: Vec<String> = others.iter().map(|(n, _)| blob(&lab, "HEAD", n.as_bytes())).collect();
    let out = lab.run(&[red(&now_name())]);
    // the break: in `Identity::same` compare only `who[0]` (the type), or leave out the `other` flag in `search::Run::applies` (the notes are then changed or passed over in silence)
    let (remains, rest) = left(out);
    assert_eq!(purged(&rest), (1, false));
    assert_eq!(remains, vec![remain("Other/account.md", 1, Reason::OtherIdentity), remain("Other/day.md", 1, Reason::OtherIdentity), remain("Other/room.md", 1, Reason::OtherIdentity)]);
    let after: Vec<String> = others.iter().map(|(n, _)| blob(&lab, "HEAD", n.as_bytes())).collect();
    assert_eq!(after, before, "not changed");
    assert!(lab.content(&after[0]).contains(SECRET));
    // the report names notes and counts and nothing of the text
    assert!(remains.iter().all(|r| !r.words().contains("hunter2") && !r.words().contains(EVENT)));
}

// spec: CHAT-571
#[test]
fn chat_571_a_missing_field_on_either_side_widens_nothing_and_is_reported() {
    // the version elsewhere has no room id
    let lab = Lab::new("ps-missing-there");
    lab.put(&now_name(), &secret_note());
    lab.put(b"Other/noroom.md", &chat("account: \"@ada:x\"\ndate: 2026-11-27", SECRET));
    lab.commit("one");
    let (remains, _) = left(lab.run(&[red(&now_name())]));
    // the break: in `reach::identity` leave a missing `room-id` out of `who` (an empty room then matches every room)
    assert_eq!(remains, vec![remain("Other/noroom.md", 1, Reason::OtherIdentity)]);
    assert!(lab.content(&blob(&lab, "HEAD", b"Other/noroom.md")).contains(SECRET));
    // the note of the deletion has no day: it has no identity, the note elsewhere is the one of the full identity
    let lab = Lab::new("ps-missing-here");
    lab.put(&now_name(), &chat("account: \"@ada:x\"\nroom-id: \"!r:x\"", SECRET));
    lab.put(b"Other/full.md", &secret_note());
    lab.commit("one");
    let (remains, rest) = left(lab.run(&[red(&now_name())]));
    assert_eq!(purged(&rest), (1, false), "the note at the path of the deletion is cleaned as ever");
    assert_eq!(remains, vec![remain("Other/full.md", 1, Reason::OtherIdentity)]);
}

/// A chat note of another room with one quote line for each of `links` (the name of the note it links to and the preview shown).
pub(super) fn reply_lines(front: &str, links: &[(&str, &str)]) -> String {
    let id = anchor(EVENT);
    let quotes: String = links.iter().map(|(name, preview)| format!("> ↩ **Ben**: [[{name}#^{id}|{preview}]]\n")).collect();
    format!("---\ntype: chat-archive\nnetwork: matrix\n{front}\n---\n\n# Dev\n\n#### 09:12 · ada:x\n\n*@ada:x*\n\nhello ^m-0000000000000001\n\n{quotes}\nthanks ^m-0000000000000009\n")
}

/// A reply with two quotes of the message: one by the link to the note of the deletion and one to a note that nothing says is the same.
fn reply(front: &str) -> String {
    reply_lines(front, &[("Dev 2026-11-27", SECRET), ("Other note", "keep this preview")])
}

// spec: CHAT-571
#[test]
fn chat_571_the_preview_of_a_quote_that_links_to_the_note_goes_and_nothing_else_of_the_note_changes() {
    let lab = Lab::new("ps-preview");
    let (lf, crlf) = (reply(OTHER_ROOM), reply(OTHER_ROOM).replace('\n', "\r\n"));
    lab.put(&now_name(), head());
    lab.put(b"Replies/Lf.md", &lf);
    lab.put(b"Replies/Crlf.md", &crlf);
    lab.commit("one");
    lab.put(&now_name(), &secret_note());
    lab.commit("two");
    remove(&lab, b"Replies/Lf.md");
    remove(&lab, b"Replies/Crlf.md");
    let out = lab.run(&[red(&now_name())]);
    // the break: in `reach::forget_in_line` replace the whole line, or in `reach::split_end` drop the `\r` of the line end (the CRLF note changes more than the preview), or in
    // `search::Run::cleaned` skip `note_rules::forget_previews` (the preview stays)
    let (remains, rest) = left(out);
    // the quote of "Other note" is from a note that is not known to be the same: it keeps its preview and is said
    assert_eq!(remains, vec![remain("Replies/Crlf.md", 1, Reason::UnknownQuote), remain("Replies/Lf.md", 1, Reason::UnknownQuote)]);
    assert_eq!(purged(&rest), (2, false), "the commit with the previews and the one with the text");
    assert!(!lab.all().contains("hunter2"));
    for (name, was) in [(&b"Replies/Lf.md"[..], lf), (&b"Replies/Crlf.md"[..], crlf)] {
        for c in lab.commits() {
            let got = String::from_utf8(bytes_of(&lab, &blob(&lab, &c, name))).unwrap();
            assert_eq!(got, was.replace(&format!("|{SECRET}]]"), "|message]]"), "only the preview of the link to that note goes");
            assert!(got.contains("|keep this preview]]"), "a link to another note keeps its preview");
        }
    }
}

// spec: CHAT-571, DATA-026
#[test]
fn chat_571_versions_with_line_ends_a_byte_order_mark_and_a_single_byte_encoding_are_cleaned_and_keep_their_form() {
    let lab = Lab::new("ps-forms");
    lab.put(&now_name(), &secret_note());
    let crlf = secret_note().replace('\n', "\r\n");
    lab.put(b"Enc/Crlf.md", &crlf);
    lab.put(b"Enc/Mark.md", &format!("\u{feff}{}", secret_note()));
    // Latin-1: every character of the note is one byte
    let latin: Vec<u8> = secret_note().replace("# Dev", "# Développement").chars().map(|c| c as u8).collect();
    write_bytes(&lab, b"Enc/Latin.md", &latin);
    lab.commit("one");
    for name in [&b"Enc/Crlf.md"[..], b"Enc/Mark.md", b"Enc/Latin.md"] {
        remove(&lab, name);
    }
    let out = lab.run(&[red(&now_name())]);
    // the break: in `search::Run::judge` decode with `String::from_utf8` (the Latin-1 note is passed over) or write `now.into_bytes()` in place of `encode_note` (the mark and the encoding are lost)
    assert_eq!(purged(&out), (1, false), "{out:?}");
    assert!(!lab.all().contains("hunter2"));
    let at = |name: &[u8]| bytes_of(&lab, &blob(&lab, "HEAD", name));
    // the same as the rules leave it: what the rules do to line ends is theirs
    assert_eq!(String::from_utf8(at(b"Enc/Crlf.md")).unwrap(), crate::note_rules::redact(&crlf, EVENT).unwrap());
    let marked = at(b"Enc/Mark.md");
    assert!(marked.starts_with(&[0xEF, 0xBB, 0xBF]) && !marked[3..].starts_with(&[0xEF, 0xBB, 0xBF]), "one mark");
    assert_eq!(String::from_utf8(marked[3..].to_vec()).unwrap(), crate::note_rules::redact(&secret_note(), EVENT).unwrap());
    let cleaned = at(b"Enc/Latin.md");
    assert!(String::from_utf8(cleaned.clone()).is_err() && cleaned.contains(&0xE9), "still a single-byte file with its letter");
    assert!(String::from_utf8_lossy(&cleaned).contains("Message deleted"));
}

// spec: CHAT-571
#[test]
fn chat_571_a_version_that_cannot_be_read_written_back_or_searched_is_left_as_it_is_and_reported_with_its_reason() {
    let lab = Lab::new("ps-reasons");
    lab.put(&now_name(), &secret_note());
    // damaged UTF-8: valid multi-byte letters and one byte that is none
    let mut damaged = secret_note().replace("# Dev", "# Grüße Ünïcödé").into_bytes();
    damaged.insert(damaged.len() / 2, 0xFF);
    write_bytes(&lab, b"Enc/Damaged.md", &damaged);
    // UTF-16 with the id as plain bytes (a mark of UTF-16 and then ASCII)
    write_bytes(&lab, b"Enc/Utf16.md", &[&[0xFF, 0xFE][..], secret_note().as_bytes()].concat());
    lab.put(b"Enc/TwoMarks.md", &format!("\u{feff}\u{feff}{}", secret_note()));
    lab.put(b"Enc/Big.md", &format!("{}{}", secret_note(), "x".repeat(6000)));
    lab.commit("one");
    let before: Vec<String> = ["Damaged", "Utf16", "TwoMarks", "Big"].iter().map(|n| blob(&lab, "HEAD", format!("Enc/{n}.md").as_bytes())).collect();
    set_limit(Some(4000));
    let out = lab.run(&[red(&now_name())]);
    set_limit(None);
    // the break: in `search::Run::judge` return without `self.remain(..)` for one of the four reasons (it is then passed over in silence), or in `stream_blobs` read the blob above the limit
    let (remains, rest) = left(out);
    assert_eq!(purged(&rest), (1, false));
    assert_eq!(remains, vec![remain("Enc/Big.md", 1, Reason::TooLarge), remain("Enc/Damaged.md", 1, Reason::Undecodable), remain("Enc/TwoMarks.md", 1, Reason::TwoMarks), remain("Enc/Utf16.md", 1, Reason::Undecodable)]);
    let after: Vec<String> = ["Damaged", "Utf16", "TwoMarks", "Big"].iter().map(|n| blob(&lab, "HEAD", format!("Enc/{n}.md").as_bytes())).collect();
    assert_eq!(after, before, "not a byte changed");
}

// spec: CHAT-578, CHAT-571
#[test]
fn chat_578_a_utf16_version_that_holds_the_block_id_is_counted_with_or_without_a_mark_and_one_without_it_is_not() {
    // the break: in `search::utf16_views` return no view, or only the offset 0 or only the little-endian one (the id of a real UTF-16 version is not found, so the version is passed over in silence), or in `scrubbed` look for the id as UTF-8 only
    let lab = Lab::new("ps-utf16");
    lab.put(&now_name(), &secret_note());
    let wide = |s: &str, le: bool| -> Vec<u8> {
        let mut out = if le { vec![0xFF, 0xFE] } else { vec![0xFE, 0xFF] };
        out.extend(s.encode_utf16().flat_map(|u| if le { u.to_le_bytes() } else { u.to_be_bytes() }));
        out
    };
    write_bytes(&lab, b"Enc/Le.md", &wide(&secret_note(), true));
    write_bytes(&lab, b"Enc/Be.md", &wide(&secret_note(), false));
    write_bytes(&lab, b"Enc/Without.md", &wide("an unrelated note\n", true));
    // (without a mark, in either byte order, and one that starts with a byte of something else: the units are then at an odd offset)
    write_bytes(&lab, b"Enc/NoMarkLe.md", &wide(&secret_note(), true)[2..]);
    write_bytes(&lab, b"Enc/NoMarkBe.md", &wide(&secret_note(), false)[2..]);
    write_bytes(&lab, b"Enc/Odd.md", &[&[b'x'][..], &wide(&secret_note(), true)[2..]].concat());
    lab.commit("one");
    let names = ["Le", "Be", "Without", "NoMarkLe", "NoMarkBe", "Odd"];
    let before: Vec<String> = names.iter().map(|n| blob(&lab, "HEAD", format!("Enc/{n}.md").as_bytes())).collect();
    let (remains, rest) = left(lab.run(&[red(&now_name())]));
    assert_eq!(purged(&rest), (1, false));
    let said = |n: &str| remain(&format!("Enc/{n}.md"), 1, Reason::Undecodable);
    assert_eq!(remains, vec![said("Be"), said("Le"), said("NoMarkBe"), said("NoMarkLe"), said("Odd")], "a version without the id is not named");
    let after: Vec<String> = names.iter().map(|n| blob(&lab, "HEAD", format!("Enc/{n}.md").as_bytes())).collect();
    assert_eq!(after, before, "not a byte changed");
}

// spec: CHAT-578, CHAT-571
#[test]
fn chat_578_the_scrub_of_the_working_tree_names_a_utf16_note_with_the_id_and_leaves_it_byte_for_byte() {
    // the break: in `scrubbed` look for the id with `search::contains` only (UTF-8): a UTF-16 note is then passed over in silence
    let d = test_dir::TestDir::new("scrub-utf16");
    let rel = "Chat/Day.md";
    let text = format!("hello ^{}\n", anchor(EVENT));
    fs::create_dir_all(d.join("Chat")).unwrap();
    for le in [true, false] {
        let mut bytes = if le { vec![0xFF, 0xFE] } else { vec![0xFE, 0xFF] };
        bytes.extend(text.encode_utf16().flat_map(|u| if le { u.to_le_bytes() } else { u.to_be_bytes() }));
        fs::write(d.join(rel), &bytes).unwrap();
        let mut remains = vec![];
        scrub_tree_report(&d, &[Redaction { note: rel.into(), event_id: EVENT.into(), ..Default::default() }], &mut remains, &mut vec![], &Default::default()).unwrap();
        assert_eq!(remains, vec![remain(rel, 1, Reason::Undecodable)]);
        assert_eq!(fs::read(d.join(rel)).unwrap(), bytes, "byte for byte");
    }
}

// spec: CHAT-571
#[test]
fn chat_571_a_quoted_an_indented_and_a_hand_made_copy_of_the_block_are_counted_and_not_changed() {
    let lab = Lab::new("ps-copies");
    let id = anchor(EVENT);
    let mine = format!("my notes\n\n> The password is hunter2 ^{id}\n\n    The password is hunter2 ^{id}\n\nThe password is hunter2 ^{id}\n");
    lab.put(b"Mine.md", &mine);
    lab.put(&now_name(), &secret_note());
    lab.commit("one");
    let before = blob(&lab, "HEAD", b"Mine.md");
    let (remains, rest) = left(lab.run(&[red(&now_name())]));
    // the break: in `reach::ends_with_id` accept only a line that does not start with `>` or a blank (the quoted and the indented copy are then passed over), or leave out `self.remain(v, Reason::Copy)`
    assert_eq!(purged(&rest), (1, false));
    assert_eq!(remains, vec![remain("Mine.md", 1, Reason::Copy)]);
    assert_eq!(blob(&lab, "HEAD", b"Mine.md"), before);
    assert_eq!(lab.content(&before), mine);
}

/// A commit that holds the marker `.shale/rewrites.json` naming `reds`, on top of the current branch; its id.
fn marker_on_top(lab: &Lab, reds: &[Redaction]) -> String {
    let marker = serde_json::json!({"rewrites": [{"id": "cafe0001", "time": 1, "redactions": reds}]});
    write(&lab.vault, MARKER, &marker.to_string());
    commit_in(&lab.env, &lab.vault, "marker");
    lab.env.git(&lab.vault, &["rev-parse", "HEAD"])
}

fn taken_in(lab: &Lab, before: Option<&str>, theirs: &str) -> (bool, Adopted) {
    let mut adopted = Adopted::default();
    let took = adopt(&lab.repo, &lab.env.opts("laptop"), &TreeLock::default(), before, theirs, &mut adopted).unwrap();
    (took, adopted)
}

// spec: CHAT-571, CHAT-449
#[test]
fn chat_571_a_marker_changes_nothing_in_a_note_this_device_does_not_know_to_be_the_same_and_reports_it() {
    let lab = Lab::new("ps-adopt-crafted");
    // the device knows the message only under an earlier path, and a note of another room has the same id
    lab.put(b"Old/Dev 2026-11-27.md", &secret_note());
    lab.put(b"Other.md", &chat(OTHER_ROOM, SECRET));
    lab.commit("one");
    let before: Vec<String> = ["Old/Dev 2026-11-27.md", "Other.md"].iter().map(|n| blob(&lab, "HEAD", n.as_bytes())).collect();
    let crafted = Redaction { note: names::key(&path(b"New/Dev 2026-11-27.md")), event_id: EVENT.into(), ..Default::default() };
    let theirs = marker_on_top(&lab, &[crafted]);
    let (took, adopted) = taken_in(&lab, None, &theirs);
    // the break: in `purge::adopt` make the scope with `Mode::Own` and the notes of the marker's own history (or take the identity from the notes the marker names): the notes are changed
    assert!(took);
    let mut got: Vec<(String, Reason)> = adopted.remains.iter().map(|r| (r.note.clone(), r.reason)).collect();
    got.sort();
    assert_eq!(got, vec![("Old/Dev 2026-11-27.md".to_string(), Reason::OtherIdentity), ("Other.md".to_string(), Reason::OtherIdentity)]);
    let first = lab.commits()[0].clone();
    assert_eq!(["Old/Dev 2026-11-27.md", "Other.md"].iter().map(|n| blob(&lab, &first, n.as_bytes())).collect::<Vec<_>>(), before, "nothing is rewritten for them");
    assert!(lab.all().contains("hunter2"));
}

// spec: CHAT-571, CHAT-449
#[test]
fn chat_571_a_marker_cleans_the_version_under_an_earlier_path_when_this_devices_own_history_knows_the_note_and_leaves_the_preview() {
    let lab = Lab::new("ps-adopt-own");
    let now = now_name();
    lab.put(&now, head());
    lab.put(b"Replies/Reply.md", &reply(OTHER_ROOM));
    lab.commit("one");
    let first = lab.commits()[0].clone();
    lab.put(b"Old/Dev.md", &secret_note());
    lab.commit("two");
    lab.put(&now, &secret_note());
    lab.commit("three");
    // theirs: the rewritten branch (the first commit made new, so it is no continuation of what this device had) with the marker on top
    let back = lab.env.git(&lab.vault, &["rev-parse", "--abbrev-ref", "HEAD"]);
    let tree = lab.env.git(&lab.vault, &["rev-parse", &format!("{first}^{{tree}}")]);
    let rewritten = lab.env.git(&lab.vault, &["-c", "user.name=t", "-c", "user.email=t@x", "commit-tree", &tree, "-m", "rewritten"]);
    lab.env.git(&lab.vault, &["checkout", "-q", "-b", "theirs", &rewritten]);
    let theirs = marker_on_top(&lab, &[red(&now)]);
    lab.env.git(&lab.vault, &["checkout", "-q", &back]);
    let (took, adopted) = taken_in(&lab, Some(first.as_str()), &theirs);
    // the break: in `purge::adopt` compute the scope after the rebase (the identity is then taken from what the remote brought) or with the notes on the disk, or in `search::Run::cleaned` make the previews in every mode
    assert!(took);
    let mut got: Vec<(String, Reason)> = adopted.remains.iter().map(|r| (r.note.clone(), r.reason)).collect();
    got.sort();
    assert_eq!(
        got,
        vec![("Old/Dev.md".to_string(), Reason::InVault), ("Replies/Reply.md".to_string(), Reason::UnknownQuote), ("Replies/Reply.md".to_string(), Reason::QuoteKept)],
        "the file under the earlier name is still in the vault, the quote of the known name keeps its text, the one of the unknown name is said"
    );
    let all = lab.all();
    assert_eq!(all.matches("hunter2").count(), 1, "only the preview of the reply, which a marker never changes");
    for c in lab.commits() {
        if let Some(b) = lab.blob_at(&c, b"Old/Dev.md") {
            assert!(lab.content(&b).contains("*Message deleted*"), "the earlier name is cleaned");
        }
        assert!(lab.content(&blob(&lab, &c, b"Replies/Reply.md")).contains(&format!("|{SECRET}]]")));
    }
}

// spec: CHAT-571, CHAT-448
#[test]
fn chat_571_the_question_before_a_rewrite_counts_the_commits_found_under_the_earlier_name_and_nothing_changes_without_the_yes() {
    let env = Env::new("ps-consent");
    let remote = env.bare();
    let a = env.vault("a", &remote);
    let (first, now) = (b"Inbox/Dev.md".to_vec(), now_name());
    put_at(&a, &first, &secret_note());
    env.sync(&a);
    fs::remove_file(a.join(path(&first))).unwrap();
    put_at(&a, &now, &secret_note());
    env.sync(&a);
    put_at(&a, &now, &later_note());
    env.sync(&a);
    let repo = crate::git::history::Repo { git: env.git.clone(), vault: a.clone(), git_dir: None };
    let go = |consent: &Consent| run(&repo, &env.opts("a"), &TreeLock::default(), &[red(&now)], consent).unwrap();
    let before = (env.git(&a, &["rev-parse", "HEAD"]), env.git(&remote, &["rev-parse", "main"]));
    let Outcome::NeedsConsent(asked) = go(&Consent::No) else { panic!("asks") };
    // the break: in `search::scan` fill `Seen::notes` only for the paths of the deletion (the commit of the earlier name is then not counted: 2, not 3)
    assert!(asked.pushed && asked.commits == 3, "{asked:?}");
    assert_eq!((env.git(&a, &["rev-parse", "HEAD"]), env.git(&remote, &["rev-parse", "main"])), before, "no ref moved without the yes");
    assert!(objects(&env, &a).contains("hunter2"));
    let out = go(&Consent::Given { tip: asked.tip.unwrap() });
    assert_eq!(purged(&out), (3, true), "{out:?}");
    assert!(!objects(&env, &a).contains("hunter2"));
    assert!(read(&a, ".shale/rewrites.json").contains("rewrites"));
}

// spec: CHAT-571
#[test]
fn chat_571_commits_that_do_not_touch_the_notes_add_no_blob_to_read_and_a_blob_without_the_id_is_never_parsed() {
    let lab = Lab::new("ps-work");
    let now = now_name();
    for (i, text) in [head().to_string(), secret_note(), later_note()].iter().enumerate() {
        lab.put(&now, text);
        lab.put(b"Plain.md", &format!("plain {i}\n"));
        lab.commit("notes");
    }
    let mut made = 0;
    let mut more = |n: usize| {
        for _ in 0..n {
            made += 1;
            lab.put(b"r.txt", &format!("{made}"));
            lab.commit("r");
        }
    };
    let work = || {
        BLOBS_READ.with(|c| c.set(0));
        PARSED.with(|c| c.set(0));
        assess(&lab.repo, &[red(&now)]).unwrap();
        (BLOBS_READ.with(|c| c.get()), PARSED.with(|c| c.get()))
    };
    more(6);
    let small = work();
    more(6);
    let big = work();
    // the break: in `search::Run::look` decode every blob before the test of the raw bytes (`PARSED` is then 6), or in `objects::walk_notes` memoise nothing (more commits read more blobs)
    assert_eq!(small, big, "from n to 2n commits that do not touch the notes the same blobs are read");
    assert_eq!(big.1, 2, "only the two versions that hold the block id are decoded");
}

// spec: CHAT-571
#[test]
fn chat_571_a_quote_that_links_to_an_earlier_name_of_the_note_loses_its_preview_and_one_to_an_unknown_name_is_said() {
    let lab = Lab::new("ps-old-names");
    let (first, second, now) = (b"Inbox/Dev.md".to_vec(), b"Archive/Room 2026-11.md".to_vec(), now_name());
    // the reply quotes the message by the first name of its note ("Dev"), which is no name of it now
    lab.put(b"Replies/Old.md", &reply_lines(OTHER_ROOM, &[("Dev", SECRET)]));
    lab.put(&first, &secret_note());
    lab.commit("one");
    remove(&lab, &first);
    lab.put(&second, &secret_note());
    lab.commit("two");
    remove(&lab, &second);
    lab.put(&now, &later_note());
    lab.commit("three");
    remove(&lab, b"Replies/Old.md");
    let out = lab.run(&[red(&now)]);
    // the break: in `search::Run::judge` leave out the second look at the versions in `later` (the first name is then not known when the quote is judged), or `names[d].insert(..)` of the versions found by identity
    assert_eq!(purged(&out), (3, false), "{out:?}");
    assert!(!lab.all().contains("hunter2"));
    for c in lab.commits() {
        assert!(lab.content(&blob(&lab, &c, b"Replies/Old.md")).contains("|message]]"));
    }
    // a quote from a name that nothing says is the same note stays and is said
    let lab = Lab::new("ps-unknown-name");
    lab.put(&now, &secret_note());
    lab.put(b"Replies/Who.md", &reply_lines(OTHER_ROOM, &[("Somebody else", SECRET)]));
    lab.commit("one");
    remove(&lab, b"Replies/Who.md");
    let (remains, _) = left(lab.run(&[red(&now)]));
    assert_eq!(remains, vec![remain("Replies/Who.md", 1, Reason::UnknownQuote)]);
    assert!(lab.content(&blob(&lab, "HEAD", b"Replies/Who.md")).contains(&format!("|{SECRET}]]")));
}

// spec: CHAT-571
#[test]
fn chat_571_a_file_that_is_still_in_the_vault_with_the_text_is_said() {
    let lab = Lab::new("ps-in-vault");
    let old = b"Old/Dev 2026-11-27.md".to_vec();
    lab.put(&old, &secret_note());
    lab.put(b"Replies/Mine.md", &reply_lines(OTHER_ROOM, &[("Dev 2026-11-27", SECRET)]));
    lab.put(&now_name(), &secret_note());
    lab.commit("one");
    let (remains, rest) = left(lab.run(&[red(&now_name())]));
    // the break: in `search::Run::still_in_vault` skip the files (the run then says it is done while the next save commits the text again), or read the whole vault
    assert_eq!(purged(&rest), (1, false));
    assert_eq!(remains, vec![remain("Old/Dev 2026-11-27.md", 1, Reason::InVault), remain("Replies/Mine.md", 1, Reason::InVault)]);
    assert!(read(&lab.vault, "Old/Dev 2026-11-27.md").contains("hunter2"), "the working tree is not changed");
    // the files are gone: nothing to say
    remove(&lab, &old);
    remove(&lab, b"Replies/Mine.md");
    assert_eq!(lab.run(&[red(&now_name())]), Outcome::Clean);
}

// spec: CHAT-571, DATA-026
#[test]
fn chat_571_a_version_with_crlf_line_ends_and_a_block_of_the_person_between_two_messages_loses_only_the_message() {
    let lab = Lab::new("ps-crlf-block");
    let id = anchor(EVENT);
    let lf = format!("{}\n{}\n\n*09:13*\n\n{SECRET} ^{id}\n", head().trim_end(), crate::own::blocks::wrap("my own words"));
    let crlf = lf.replace('\n', "\r\n");
    lab.put(b"Old/Dev.md", &crlf);
    lab.put(&now_name(), &secret_note());
    lab.commit("one");
    remove(&lab, b"Old/Dev.md");
    let out = lab.run(&[red(&now_name())]);
    // the break: in `search::Run::applies` do not take a note whose front matter has `\r\n` for a chat note (it is then neither cleaned nor said, or said as a copy)
    assert_eq!(purged(&out), (1, false), "{out:?}");
    let got = String::from_utf8(bytes_of(&lab, &blob(&lab, "HEAD", b"Old/Dev.md"))).unwrap();
    let expected = crate::note_rules::redact(&lf, EVENT).unwrap();
    assert_eq!(got.lines().collect::<Vec<_>>(), expected.lines().collect::<Vec<_>>(), "line by line the same as the note with `\n` line ends, which is the rules' own work");
    assert!(got.contains("my own words") && got.contains("*Message deleted*") && !got.contains("hunter2"));
}

/// Two devices over a bare remote and the commit that the remote has: see [`adopt_scene`].
struct Scene {
    lab: Lab,
    theirs: String,
    adopted: Adopted,
    took: bool,
    own_old: String,
}

/// A vault `lab` whose own history holds the note now (`secret`) and, under `Moved/Dev.md`, an earlier name of it that was never pushed; the remote's history is the rewritten first
/// commit with `remote_files` and the marker on top (it holds what an older Shale or a device that knows less leaves). `rebase`: the device knows the commit the remote's history
/// was rewritten from (so its own commits are rebased onto it); else its own history is only cleaned.
fn adopt_scene(tag: &str, remote_files: &[(&[u8], Vec<u8>)], rebase: bool) -> Scene {
    let lab = Lab::new(tag);
    let now = now_name();
    lab.put(&now, head());
    lab.commit("one");
    let first = lab.commits()[0].clone();
    lab.put(b"Moved/Dev.md", &secret_note());
    lab.commit("two");
    lab.put(&now, &secret_note());
    lab.commit("three");
    let own_old = lab.commits()[2].clone();
    let back = lab.env.git(&lab.vault, &["rev-parse", "--abbrev-ref", "HEAD"]);
    let tree = lab.env.git(&lab.vault, &["rev-parse", &format!("{first}^{{tree}}")]);
    let rewritten = lab.env.git(&lab.vault, &["-c", "user.name=t", "-c", "user.email=t@x", "commit-tree", &tree, "-m", "rewritten"]);
    lab.env.git(&lab.vault, &["checkout", "-q", "-b", "theirs", &rewritten]);
    for (name, bytes) in remote_files {
        write_bytes(&lab, name, bytes);
    }
    let theirs = marker_on_top(&lab, &[red(&now)]);
    lab.env.git(&lab.vault, &["checkout", "-q", &back]);
    let (took, adopted) = taken_in(&lab, rebase.then_some(first.as_str()), &theirs);
    Scene { lab, theirs, adopted, took, own_old }
}

fn assert_theirs_untouched(s: &Scene, theirs_before: &str, is_ancestor: bool) {
    assert!(s.took);
    assert_eq!(s.lab.env.git(&s.lab.vault, &["rev-parse", "theirs"]), theirs_before, "no commit of the remote got a new id");
    if is_ancestor {
        s.lab.env.git(&s.lab.vault, &["merge-base", "--is-ancestor", theirs_before, "HEAD"]);
    }
    assert!(s.lab.git_bytes(&["cat-file".into(), "-e".into(), s.own_old.clone().into()]).is_none(), "the old commits of this device are gone");
    let moved = s.lab.commits().iter().filter_map(|c| s.lab.blob_at(c, b"Moved/Dev.md")).map(|b| s.lab.content(&b)).collect::<Vec<_>>();
    assert!(!moved.is_empty() && moved.iter().all(|t| t.contains("*Message deleted*")), "the earlier name of this device is cleaned");
}

// spec: CHAT-571, CHAT-449, SEC-033
#[test]
fn chat_571_a_marker_is_believed_when_the_remote_still_holds_the_text_under_an_earlier_name_and_the_remotes_commits_are_not_rewritten() {
    let remote = [(&b"Old/Dev.md"[..], secret_note().into_bytes())];
    let s = adopt_scene("ps-remote-earlier", &remote, true);
    let theirs = s.theirs.clone();
    // the break: in `purge::really_rewritten` let every changed version of the remote decide (not only the files and the plain UTF-8 versions at the paths of the marker), or in `rewrite_in` do not leave the commits of `frozen`
    assert_theirs_untouched(&s, &theirs, true);
    assert!(s.adopted.remains.iter().any(|r| r.note == "Old/Dev.md" && r.reason == Reason::InRemote), "{:?}", s.adopted.remains);
    assert_eq!(s.lab.all().matches("hunter2").count(), 1, "only the remote's own blob");
}

// spec: CHAT-571, CHAT-449
#[test]
fn chat_571_a_version_at_the_path_in_another_encoding_does_not_decide_either_and_is_said() {
    let latin: Vec<u8> = secret_note().replace("# Dev", "# Développement").chars().map(|c| c as u8).collect();
    let s = adopt_scene("ps-remote-latin", &[(now_name().as_slice(), latin)], false);
    let theirs = s.theirs.clone();
    assert_theirs_untouched(&s, &theirs, false);
    assert!(s.adopted.remains.iter().any(|r| r.reason == Reason::InRemote && r.note.ends_with("Dev 2026-11-27.md")), "{:?}", s.adopted.remains);
}

// spec: CHAT-571, CHAT-449
#[test]
fn chat_571_own_commits_that_were_not_pushed_and_hold_an_earlier_name_are_cleaned_and_the_remote_stays_as_it_is() {
    let s = adopt_scene("ps-remote-clean", &[], true);
    let theirs = s.theirs.clone();
    assert_theirs_untouched(&s, &theirs, true);
    assert!(s.adopted.remains.iter().all(|r| r.reason == Reason::InVault), "only the files that are still in the vault: {:?}", s.adopted.remains);
    assert!(!s.lab.all().contains("hunter2"));
}

// spec: CHAT-571, CHAT-449
#[test]
fn chat_571_a_sync_that_takes_a_rewrite_in_with_remains_writes_the_report_and_the_summary_has_a_line_without_the_text() {
    let name = now_name();
    let d = super::purge_names_tests::pair("ps-sync-report", &name);
    put_at(&d.a, b"Other.md", &chat(OTHER_ROOM, SECRET));
    d.env.sync(&d.a);
    d.env.sync(&d.b);
    let red = red(&name);
    scrub_tree(&d.a, std::slice::from_ref(&red)).unwrap();
    d.env.sync(&d.a);
    let repo = crate::git::history::Repo { git: d.env.git.clone(), vault: d.a.clone(), git_dir: None };
    let go = |consent: &Consent| run(&repo, &d.env.opts("a"), &TreeLock::default(), std::slice::from_ref(&red), consent).unwrap();
    let Outcome::NeedsConsent(asked) = go(&Consent::No) else { panic!("asks") };
    go(&Consent::Given { tip: asked.tip.unwrap() });
    let report = d.env.sync(&d.b);
    // the break: in `gitsync/cycle.rs::take_in_rewrite` leave out the `note_left` call (nothing is written and the summary says nothing)
    let line = report.purge_left.clone().expect("the sync says what was left");
    let summary = report.summary();
    assert!(summary.contains(&line), "{summary}");
    for said in [line.as_str(), summary.as_str()] {
        assert!(!said.contains("hunter2") && !said.contains(EVENT) && !said.contains(&anchor(EVENT)), "{said}");
    }
    let saved = read_report(&store_dir(&d.b).unwrap()).expect("the report is on this device");
    assert!(saved.remains.iter().any(|r| r.note == "Other.md" && r.reason == Reason::OtherIdentity), "{saved:?}");
}

const SECOND: &str = "a second file of the person's\n";

/// A commit that no branch holds, kept under `refs/shale/staged/1` as the sync keeps a version that only the staging area held (#1528): the tree of `base` with the note `note` and a second file.
fn stage(lab: &Lab, base: &str, note: &str) -> String {
    let back = lab.env.git(&lab.vault, &["rev-parse", "--abbrev-ref", "HEAD"]);
    lab.env.git(&lab.vault, &["checkout", "-q", "--detach", base]);
    lab.put(&now_name(), note);
    lab.put(b"Second.md", SECOND);
    lab.commit("staged");
    let sha = lab.env.git(&lab.vault, &["rev-parse", "HEAD"]);
    lab.env.git(&lab.vault, &["update-ref", "refs/shale/staged/1", &sha]);
    lab.env.git(&lab.vault, &["checkout", "-q", &back]);
    sha
}

/// The staged ref is there, has been moved from `old`, holds no text of the deletion, and its second file is the same.
fn staged_is_clean(lab: &Lab, old: &str) {
    let now = lab.env.git(&lab.vault, &["rev-parse", "--verify", "refs/shale/staged/1"]);
    assert_ne!(now, old, "the staged commit was rewritten");
    assert!(!lab.all().contains(SECRET), "no object holds the text, the old commits the staged ref hung on included");
    let second = lab.blob_at("refs/shale/staged/1", b"Second.md").expect("the second file is in the staged commit");
    assert_eq!(lab.content(&second), SECOND, "the second file is the same");
}

// spec: CHAT-446, #1528
#[test]
fn chat_446_a_ref_that_keeps_a_staged_version_is_rewritten_like_a_branch_and_put_back_with_it() {
    // the break: leave `STAGED` out of `purge::REF_PREFIXES` (the ref is not looked at: its commit keeps the text, and the old commits stay reachable through it)
    let lab = Lab::new("ps-staged-run");
    let now = now_name();
    lab.put(&now, head());
    lab.commit("one");
    let base = lab.env.git(&lab.vault, &["rev-parse", "HEAD"]);
    let staged = stage(&lab, &base, &secret_note());
    assert!(lab.all().contains(SECRET));
    let out = lab.run(&[red(&now)]);
    assert!(matches!(out, Outcome::Purged { pushed: false, .. }), "a staged ref never makes a history one that a remote has: {out:?}");
    staged_is_clean(&lab, &staged);
    // the ref goes back like a branch (what a cut-off or failed synced rewrite does): the refs of the rewrite are put back, the staged one too
    let lab = Lab::new("ps-staged-restore");
    lab.put(&now, head());
    lab.commit("one");
    let base = lab.env.git(&lab.vault, &["rev-parse", "HEAD"]);
    let staged = stage(&lab, &base, &secret_note());
    let done = rewrite(&lab.repo, &[red(&now)]).unwrap();
    assert_ne!(lab.env.git(&lab.vault, &["rev-parse", "refs/shale/staged/1"]), staged);
    restore(&lab.repo, &done).unwrap();
    assert_eq!(lab.env.git(&lab.vault, &["rev-parse", "refs/shale/staged/1"]), staged, "the staged ref is back at its old commit");
}

// spec: CHAT-449, CHAT-446, #1528
#[test]
fn chat_449_a_device_that_takes_a_rewrite_in_cleans_its_staged_ref_by_the_local_rewrite_whether_or_not_a_branch_needs_a_change() {
    // the break: leave `STAGED` out of `purge::REF_PREFIXES`, or leave the `else` branch of `adopt` out (no branch changes, so the staged ref keeps the old commits)
    let now = now_name();
    // (1) no branch needs a change: this device's history is a part of the remote's
    let lab = Lab::new("ps-staged-adopt-plain");
    lab.put(&now, head());
    lab.commit("one");
    let base = lab.env.git(&lab.vault, &["rev-parse", "HEAD"]);
    let staged = stage(&lab, &base, &secret_note());
    let back = lab.env.git(&lab.vault, &["rev-parse", "--abbrev-ref", "HEAD"]);
    lab.env.git(&lab.vault, &["checkout", "-q", "-b", "theirs", &base]);
    let theirs = marker_on_top(&lab, &[red(&now)]);
    lab.env.git(&lab.vault, &["checkout", "-q", &back]);
    let (took, _) = taken_in(&lab, None, &theirs);
    assert!(took);
    staged_is_clean(&lab, &staged);
    // (2) the device has commits of its own that the rewrite did not know: its history is rewritten, and the staged ref with it, never moved to the remote's commits
    let lab = Lab::new("ps-staged-adopt-diverged");
    lab.put(&now, head());
    lab.commit("one");
    let first = lab.env.git(&lab.vault, &["rev-parse", "HEAD"]);
    lab.put(&now, &secret_note());
    lab.commit("two");
    let own = lab.env.git(&lab.vault, &["rev-parse", "HEAD"]);
    let staged = stage(&lab, &own, &secret_note());
    let back = lab.env.git(&lab.vault, &["rev-parse", "--abbrev-ref", "HEAD"]);
    let tree = lab.env.git(&lab.vault, &["rev-parse", &format!("{first}^{{tree}}")]);
    let rewritten = lab.env.git(&lab.vault, &["-c", "user.name=t", "-c", "user.email=t@x", "commit-tree", &tree, "-m", "rewritten"]);
    lab.env.git(&lab.vault, &["checkout", "-q", "-b", "theirs", &rewritten]);
    let theirs = marker_on_top(&lab, &[red(&now)]);
    lab.env.git(&lab.vault, &["checkout", "-q", &back]);
    let (took, _) = taken_in(&lab, None, &theirs);
    assert!(took);
    staged_is_clean(&lab, &staged);
    let parents = lab.env.git(&lab.vault, &["rev-list", "--parents", "-n", "1", "refs/shale/staged/1"]);
    assert!(!parents.contains(&theirs) && !parents.contains(&rewritten), "the staged commit is not moved onto the commits of the remote: {parents}");
}

/// Two devices: this one has the note of the deletion in a state that Shale's own reading fails on (the test marker), and takes in a rewrite of another one. The lab, the commit of the
/// remote with the marker on top, the text of the live note, and the guard of the window's vault that knows the texts that failed.
fn retry_scene(tag: &str) -> (Lab, String, String, crate::vault::FailedTexts) {
    let now = now_name();
    let lab = Lab::new(tag);
    lab.put(&now, head());
    lab.commit("one");
    let first = lab.env.git(&lab.vault, &["rev-parse", "HEAD"]);
    let failing = format!("{}\n{}\n", secret_note(), crate::vault::PANIC_MARKER);
    lab.put(&now, &failing);
    lab.commit("two");
    let back = lab.env.git(&lab.vault, &["rev-parse", "--abbrev-ref", "HEAD"]);
    let tree = lab.env.git(&lab.vault, &["rev-parse", &format!("{first}^{{tree}}")]);
    let rewritten = lab.env.git(&lab.vault, &["-c", "user.name=t", "-c", "user.email=t@x", "commit-tree", &tree, "-m", "rewritten"]);
    lab.env.git(&lab.vault, &["checkout", "-q", "-b", "theirs", &rewritten]);
    let theirs = marker_on_top(&lab, &[red(&now)]);
    lab.env.git(&lab.vault, &["checkout", "-q", &back]);
    let v = crate::vault::Vault::open(&lab.vault).unwrap();
    assert!(v.read_failed(&path(&now)), "the reading of the vault failed on the live note");
    let failed = v.failed_texts();
    (lab, theirs, failing, failed)
}

// spec: CHAT-578, CHAT-449, DATA-034
#[test]
fn chat_578_a_marker_that_could_not_clean_a_live_note_keeps_it_in_the_list_and_the_retry_cleans_it_when_it_reads_again_with_no_event_of_the_server() {
    // the break: in `purge::adopt` leave out the writing of `retry` into the list of the open deletions (nothing retries the note, and the marker is recorded all the same)
    use crate::chat::archive::NoteIo;
    let now = now_name();
    let (lab, theirs, failing, failed) = retry_scene("ps-adopt-retry");
    let opts = Options { failed, ..lab.env.opts("laptop") };
    let mut adopted = Adopted::default();
    assert!(adopt(&lab.repo, &opts, &TreeLock::default(), None, &theirs, &mut adopted).unwrap());
    let live = lab.vault.join(path(&now));
    assert_eq!(fs::read(&live).unwrap(), failing.as_bytes(), "the live note is as it was");
    assert!(adopted.remains.iter().any(|r| r.reason == Reason::ReadFailed), "{:?}", adopted.remains);
    assert!(lab.env.git(&lab.vault, &["config", "--get-all", "shale.rewriteApplied"]).contains("cafe0001"), "the marker is recorded as taken in");
    let store = store_dir(&lab.vault).unwrap();
    let entries = open::read(&store).unwrap();
    assert_eq!(entries.iter().map(|e| (e.note.clone(), e.event_id.clone())).collect::<Vec<_>>(), vec![(names::key(&path(&now)), EVENT.to_string())], "the note waits, for the event of the redaction");
    // the note reads again (the marker text is gone); no event comes from the server: the retry of the list cleans it and queues the history
    fs::write(&live, secret_note()).unwrap();
    let mut window = crate::vault::Vault::open(&lab.vault).unwrap();
    // (the vault of a test has a store of its own: the list that the window reads is the one written above)
    let own = NoteIo::purge_store(&window).unwrap();
    for e in &entries {
        open::add(&own, &names::path_of_key(&e.note).unwrap(), &e.event_id, e.time).unwrap();
    }
    crate::chat::archive::open::retry(&mut window).unwrap();
    assert_ne!(fs::read(&live).unwrap(), secret_note().as_bytes(), "the note was changed");
    assert!(open::read(&own).unwrap().is_empty(), "the entry went");
    assert!(pending(&own).iter().any(|r| r.event_id == EVENT), "the history is queued");
}

// spec: CHAT-578, CHAT-449
#[test]
fn chat_578_when_the_list_of_the_open_deletions_cannot_be_written_adopt_ends_with_an_error_and_the_marker_is_not_recorded() {
    // the break: in `purge::adopt` write the list after the `APPLIED` config, or ignore the error of `open::add`
    let (lab, theirs, _failing, failed) = retry_scene("ps-adopt-retry-list");
    let store = store_dir(&lab.vault).unwrap();
    // a folder where the file of the list is: it cannot be read, so nothing is written over it
    fs::create_dir_all(store.join("open-deletions.json")).unwrap();
    let opts = Options { failed, ..lab.env.opts("laptop") };
    let mut adopted = Adopted::default();
    let err = adopt(&lab.repo, &opts, &TreeLock::default(), None, &theirs, &mut adopted).unwrap_err();
    assert!(err.contains("open deletions"), "{err}");
    assert!(!lab.env.git(&lab.vault, &["config", "--get-all", "shale.rewriteApplied"]).contains("cafe0001"), "the marker is not recorded as taken in");
}
