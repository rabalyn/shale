//! What the insert commands make, the attendee list among them (EDIT-467).

use super::*;
use crate::format::apply;

/// What the command makes of the selected word `text`, or of an empty note.
fn made(cmd: Cmd, text: &str) -> String {
    apply(cmd, text, 0..text.len()).unwrap_or_else(|| panic!("{cmd:?} does something")).0
}

// spec: EDIT-328
#[test]
fn edit_328_what_is_shown_to_type_is_what_the_entry_inserts() {
    // the markers around a word: typed as shown, with the word `text`, it is what the button makes of it
    for cmd in [Cmd::Bold, Cmd::Italic, Cmd::Strike, Cmd::Highlight, Cmd::WebLink] {
        assert_eq!(made(cmd, "text"), of(cmd).syntax, "{cmd:?}");
    }
    assert_eq!(made(Cmd::Code, "code"), of(Cmd::Code).syntax);
    // the marker at the start of a line
    for cmd in [Cmd::Bullet, Cmd::Numbered, Cmd::Task, Cmd::Quote, Cmd::Heading(1), Cmd::Heading(3), Cmd::Heading(6)] {
        let syntax = of(cmd).syntax;
        assert!(made(cmd, "line").starts_with(&syntax), "{cmd:?} {syntax:?} {:?}", made(cmd, "line"));
    }
    // blocks and the links that open a list: what is shown is in what they write
    for cmd in [Cmd::CodeBlock, Cmd::Rule, Cmd::Table, Cmd::Carousel, Cmd::Attendees, Cmd::Embed, Cmd::WikiLink, Cmd::Align(Align::Center), Cmd::Align(Align::Right)].into_iter().chain(Kind::BUILTIN.map(Cmd::Callout)) {
        let syntax = of(cmd).syntax;
        let inserted = apply(cmd, "", 0..0).map(|o| o.0).unwrap_or_else(|| made(cmd, "word"));
        assert!(!syntax.is_empty() && inserted.contains(&syntax), "{cmd:?} {syntax:?} {inserted:?}");
    }
}

// spec: EDIT-328
#[test]
fn edit_328_what_is_shown_to_type_works_when_it_is_typed() {
    let table = format!("| a |\n{}\n", of(Cmd::Table).syntax);
    assert_eq!(crate::table::find_tables(&table).len(), 1, "{table:?}");
    assert_eq!(crate::markdown::find_math(&format!("{0}x{0}", formula().syntax)).len(), 1);
    let note = links()[0].syntax.clone();
    assert!(crate::link_assist::link_query(&note, note.chars().count()).is_some(), "the list of notes opens");
    let person = links()[1].syntax.clone();
    assert_eq!(crate::link_assist::link_query(&person, person.chars().count()).map(|(_, q)| q), Some("p ".to_string()), "the list of people opens");
    let file = of(Cmd::Embed).syntax;
    assert!(crate::media::media_query(&file, file.len()).is_some(), "the list of files opens");
}

// spec: EDIT-328
#[test]
fn edit_328_what_nobody_types_shows_only_its_key_and_the_tooltip_has_each_part_there_is() {
    for item in [of(Cmd::PageBreak), template(), of(Cmd::Clear), of(Cmd::Align(Align::Left))] {
        assert_eq!(item.syntax, "", "{}", item.name);
    }
    let keys = [(Action::NotePageBreak, "Alt+P".to_string()), (Action::NoteBold, "Alt+B".to_string())];
    let name = |c| of(c).name;
    assert_eq!(of(Cmd::Bold).tooltip(&keys), format!("{}: **text** (Alt+B)", name(Cmd::Bold)));
    assert_eq!(of(Cmd::PageBreak).tooltip(&keys), format!("{} (Alt+P)", name(Cmd::PageBreak)));
    assert_eq!(of(Cmd::Italic).tooltip(&keys), format!("{}: *text*", name(Cmd::Italic)), "no key bound, none shown");
}

struct Nothing;

impl crate::link_prefix::Source for Nothing {
    fn list(&self, _: &str) -> crate::link_prefix::Listing {
        crate::link_prefix::Listing::default()
    }

    fn revision(&self) -> u64 {
        0
    }
}

// spec: EDIT-328, EDIT-330
#[test]
fn edit_328_what_is_shown_for_a_link_source_opens_its_list_and_follows_a_new_prefix() {
    let owner = "edit-328-source";
    let shown = crate::link_prefix::Shown { name: "Echo", icon: "link" };
    for (chosen, syntax) in [(None, "[[tqne "), (Some("tqnf"), "[[tqnf ")] {
        crate::link_prefix::register(owner, shown, "tqne", chosen, std::sync::Arc::new(Nothing));
        let item = sources().into_iter().find(|i| i.what == What::Source(owner.to_string())).expect("the source is listed");
        assert_eq!(item.syntax, syntax);
        assert_eq!(item.icon, "link", "the icon the source is registered with is drawn beside its name");
        let (_, typed) = crate::link_assist::link_query(&item.syntax, item.syntax.chars().count()).expect("a link is being typed");
        assert_eq!(crate::link_prefix::context(&typed).map(|f| f.owner), Some(owner.to_string()));
    }
    crate::link_prefix::unregister(owner);
}

// spec: EDIT-331, EXT-445
#[test]
fn edit_331_what_a_source_inserts_is_behind_the_insert_list_with_its_label_icon_prefix_and_the_download_key() {
    let (owner, plain) = ("edit-331-list", "edit-331-list-plain");
    let shown = crate::link_prefix::Shown { name: "Echo", icon: "link" };
    let found = |o: &str| inserts().into_iter().find(|i| i.what == What::Insert(o.to_string()));
    crate::link_prefix::register(plain, shown, "tqlh", None, std::sync::Arc::new(Nothing));
    for (chosen, syntax) in [(None, "[[tqla "), (Some("tqlb"), "[[tqlb ")] {
        crate::link_prefix::register(owner, shown, "tqla", chosen, std::sync::Arc::new(Nothing));
        crate::link_prefix::offer_insert(owner, Some(crate::link_prefix::Shown { name: "Picture from Echo", icon: "server" }));
        let item = found(owner).expect("the insert is listed");
        assert_eq!((item.name.as_str(), item.icon.as_str(), item.syntax.as_str()), ("Picture from Echo", "server", syntax));
        assert_eq!(item.action, Some(Action::LinkDownload));
        assert!(actions().any(|a| a == Action::LinkDownload), "its key is looked up");
        assert_eq!(item.tooltip(&[(Action::LinkDownload, "Alt+Shift+L".to_string())]), format!("Picture from Echo: {} (Alt+Shift+L)", syntax.trim_end()));
    }
    // behind every entry of Shale's own, and nothing else is there
    let list = inserts();
    let after = list.iter().position(|i| i.what == What::Template).expect("the template") + 1;
    assert!(list.iter().skip(after).all(|i| matches!(i.what, What::Insert(_))), "{list:?}");
    assert!(list.iter().skip(after).any(|i| i.what == What::Insert(owner.to_string())), "{list:?}");
    // one line parts them from Shale's own, in both menus
    let menu = super::lists::insert_menu();
    let first = menu.iter().position(|l| matches!(l, super::lists::Line::Entry(i) if matches!(i.what, What::Insert(_)))).expect("the first of them");
    assert_eq!(menu.iter().enumerate().filter(|(_, l)| **l == super::lists::Line::Rule).map(|(n, _)| n).collect::<Vec<_>>(), [first - 1], "{menu:?}");
    assert!(found(plain).is_none(), "a source without an insert is not listed");
    crate::link_prefix::unregister(owner);
    assert!(found(owner).is_none(), "gone with its source");
    crate::link_prefix::unregister(plain);
}
