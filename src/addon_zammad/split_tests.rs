// spec: EXT-109
//! A note too big for one message (EXT-096): the add-on's parts (`note::parts` of the crate) written through `vault/propose` one after
//! the other give the bytes that the whole note written at once gives, and a part after the first needs the note the first one wrote.
//! The parts are made by the crate's own code from a ticket of five articles of 500 KB each (a section is at most 512 KiB, and two do not fit in one line of the protocol).

use crate::addons::layout_note::find::Index;
use crate::addons::layout_note::write::{self as layout_write, Change, Ctx};
use crate::addons::layout_note::zammad_fixture::{item, section};
use crate::addons::layout_note::zammad_layout;
use crate::extension::services::propose::{Grant, Outcome, Propose};
use crate::vault::Vault;
use shale_addon_zammad::note::parts;
use shale_source_protocol::{LayoutProposal, VaultPropose};
use std::path::Path;
use test_dir::TestDir;

fn big() -> LayoutProposal {
    let mut p = item(7, "Big ticket");
    p.sections = (1..=5).map(|i| section(&i.to_string(), &"ä".repeat(250_000))).collect();
    p
}

fn request(part: &LayoutProposal) -> serde_json::Value {
    serde_json::to_value(VaultPropose { account: "Work".into(), id: "7".into(), title: String::new(), text: String::new(), tags: vec![], time: None, folder: None, layout: Some(part.clone()), family: None }).unwrap()
}

// spec: EXT-096, EXT-097
#[test]
fn ext_096_the_parts_of_a_big_note_written_one_after_the_other_are_the_note_written_at_once() {
    let whole = big();
    let sent = parts(whole.clone());
    assert!(sent.len() > 1, "the note is too big for one message");
    // the parts, through `vault/propose`, in order
    let (a, b) = (TestDir::new("addon-zammad-split-a"), TestDir::new("addon-zammad-split-b"));
    let mut va = Vault::open(&a).unwrap();
    let propose = Propose::with_layout("zammad", "Zammad", zammad_layout(), None, 1000).unwrap();
    propose.set_grant(Grant { folders: vec!["addons".into()] });
    for part in &sent {
        propose.propose(&request(part)).unwrap_or_else(|e| panic!("a part is taken: {}", e.message));
    }
    let out = propose.apply(&mut va, "addons");
    assert_eq!(out.len(), sent.len(), "{out:?}");
    let Outcome::Layout { path, change: Change::New, .. } = &out[0] else { panic!("the first part makes the note: {out:?}") };
    assert!(out[1..].iter().all(|o| matches!(o, Outcome::Layout { change: Change::Changed, .. })), "a part after the first changes the note: {out:?}");
    // the whole note at once
    let vb = Vault::open(&b).unwrap();
    let layout = zammad_layout();
    let ctx = Ctx {
        layout: &layout,
        account: Path::new("addons/Zammad"),
        fetch: None,
        max_file_bytes: 1000,
        item: None,
        rescan: None,
        hold: &layout_write::free_hold,
        scratch: &std::env::temp_dir().join("shale-addon-scratch"),
        failed: &Default::default(),
    };
    let written = layout_write::write(&vb.root, &ctx, &mut Index::default(), &whole).unwrap();
    assert_eq!(&written.path, path, "the same name and place");
    // without `created:` and `modified:`, which the host stamps (VAULT-069): they are taken from the clock when a note is made, so two notes made apart are
    // not the same by them
    let (text_a, text_b) = (std::fs::read_to_string(a.join(path)).unwrap(), std::fs::read_to_string(b.join(&written.path)).unwrap());
    // and without the fingerprint, which is made over the owned keys, `created:` among them
    let plain = |t: &str| crate::note_props::unstamped(t).split_inclusive('\n').filter(|l| !l.starts_with("zammad-hash:")).collect::<String>();
    // the check line holds a value for each part, the values of the fields of `created:` among them: the notes have the same parts (the ids of the line), not the same values (OWN-003)
    let ids = |t: &str| match crate::own::line::take(t, &|l| l.starts_with("## ")).state {
        crate::own::line::State::Entries(e) => e.into_iter().map(|e| e.id).collect::<Vec<_>>(),
        other => panic!("a note without a line: {other:?}"),
    };
    assert_eq!(ids(&text_a), ids(&text_b), "the same parts have a value in both lines");
    let line_out = |t: &str| crate::own::line::take(t, &|l| l.starts_with("## ")).text;
    let (text_a, text_b) = (line_out(&plain(&text_a)), line_out(&plain(&text_b)));
    assert!(text_a.contains("articles: 5\nzammad-queries: [a, b]\nzammad-updated-at: 2026-10-20T09:30:00.000Z\n"), "the front matter is in the order of the whole note: {text_a}");
    let first_difference = text_a.lines().zip(text_b.lines()).enumerate().find(|(_, (x, y))| x != y).map(|(n, (x, y))| format!("line {n}: {} and {}", &x[..x.len().min(80)], &y[..y.len().min(80)]));
    assert!(text_a == text_b, "the note of the parts is not the note of the whole ({} and {} bytes): {first_difference:?}", text_a.len(), text_b.len());
}

// spec: EXT-096
#[test]
fn ext_096_a_part_after_the_first_for_a_note_that_does_not_exist_is_refused() {
    let d = TestDir::new("addon-zammad-split-orphan");
    let mut v = Vault::open(&d).unwrap();
    let propose = Propose::with_layout("zammad", "Zammad", zammad_layout(), None, 1000).unwrap();
    propose.set_grant(Grant { folders: vec!["addons".into()] });
    let later = LayoutProposal { keys: vec![], late_keys: vec![], title: String::new(), sections: vec![section("2", "zwei")], name: "x".into(), month: "2026-10".into(), ..Default::default() };
    propose.propose(&request(&later)).unwrap();
    let out = propose.apply(&mut v, "addons");
    assert!(matches!(&out[..], [Outcome::Refused { why, .. }] if why.contains("first part")), "{out:?}");
    assert!(crate::addon_zammad::kit::files_below(&d, &d.join("addons")).is_empty(), "nothing is written");
    // a proposal that names neither an identity nor is a part is refused when it is made
    let bad = LayoutProposal { sections: vec![], ..later };
    assert!(propose.propose(&request(&bad)).is_err());
}
