//! Links to people on the site (PPL-019, PPL-020): the colours the export writes, and what it never writes.

use super::plan::Content;
use super::test_support::{page, Fixture};
use crate::people::colour::{Hue, Mode, State};

/// Every note published, people too: a person note is a private type that "all notes" leaves out (SITE-056).
const PEOPLE_PUBLISHED: &str = "\"all_notes\": true, \"private_types\": [\"person\"]";

/// The text of a page below its front matter.
fn body(page: &str) -> String {
    page.strip_prefix("---\n").and_then(|p| p.split_once("\n---\n")).map(|(_, b)| b.to_string()).expect("a page has front matter")
}

/// Make the colours of the people of `f` the ones the export reads (the snapshot of the open vault, PPL-011).
fn colours_of(f: &Fixture) {
    State::new().refresh(Some(&f.vault()), Mode::Auto, &[]);
}

// spec: PPL-019, PPL-020
#[test]
fn ppl_020_a_link_to_a_published_person_carries_the_computed_colours_and_the_stylesheet_draws_them() {
    let f = Fixture::with("ppl020", PEOPLE_PUBLISHED, &[("Note.md", "See [[Alice]], [md](Alice.md) and [[Bob]].\n"), ("Alice.md", "---\ntype: person\ncolour: blue\n---\nAlice\n"), ("Bob.md", "---\ntype: person\n---\nBob has no colour\n")]);
    colours_of(&f);
    let blue = Hue::parse("blue").unwrap();
    let e = f.export();
    let b = body(&page(&e, "note.md"));
    let mark = format!("\"shale:person={},{}\"", blue.paper_hex(), blue.site_dark_hex());
    assert!(b.contains(&format!("[Alice](/alice/ {mark})")) && b.contains(&format!("[md](/alice/ {mark})")), "{b}");
    assert!(b.contains("[Bob](/bob/)"), "a person with no colour is a plain link: {b}");
    assert_eq!(b.matches("shale:person=").count(), 2, "{b}");
    // the theme's hook and the stylesheet turn the mark into the class and the colours
    let theme = super::theme::files("Site", None);
    let get = |name: &str| theme.iter().find(|(p, _)| p.ends_with(name)).map(|(_, t)| t.clone()).unwrap_or_default();
    let hook = get("shale-link.html");
    assert!(hook.contains("shale:person=") && hook.contains("shale-person") && hook.contains("#[0-9a-f]{6}") && hook.contains("--person-light") && hook.contains("--person-dark"), "{hook}");
    let css = get("shale-site.css");
    assert!(css.contains("a.shale-person") && css.contains("linear-gradient") && css.contains("--person-light") && css.contains("--person-group-light"), "{css}");
    let dark = &css[css.find("prefers-color-scheme: dark").unwrap()..];
    assert!(dark.contains("a.shale-person") && dark.contains("--person-dark"), "a dark form: {dark}");
}

// spec: PPL-019, PPL-020
#[test]
fn ppl_019_a_link_to_an_unpublished_person_is_plain_text_with_no_colour() {
    let f = Fixture::with(
        "ppl019",
        "\"include_tags\": [\"pub\"]",
        &[("Open.md", "#pub\nTalk to [[Carol|Carol C.]] and [[Dave]].\n"), ("Carol.md", "---\ntype: person\ncolour: red\n---\nclosed\n"), ("Dave.md", "---\ntype: person\ncolour: \"#123456\"\n---\nclosed\n")],
    );
    colours_of(&f);
    let e = f.export();
    let b = body(&page(&e, "open.md"));
    assert!(b.contains("Talk to Carol C. and Dave."), "{b}");
    assert!(!b.contains("shale:person") && !b.contains("]("), "no colour, no link: {b}");
    let red = Hue::parse("red").unwrap().paper_hex();
    for file in e.files.iter().filter(|f| f.path.starts_with("content/")) {
        if let Content::Text(t) = &file.content {
            assert!(!t.contains(&red) && !t.contains("#123456"), "{}: the colour of an unpublished person is written", file.path);
        }
    }
}

// spec: PPL-019
#[test]
fn ppl_019_a_colour_value_that_is_junk_gives_no_colour_and_none_of_its_text_is_written() {
    let junk = "red\" onmouseover=\"alert(1)\" style=\"x";
    let f = Fixture::with("ppl019junk", PEOPLE_PUBLISHED, &[("Note.md", "See [[Eve]].\n"), ("Eve.md", &format!("---\ntype: person\ncolour: '{junk}'\n---\nEve\n"))]);
    colours_of(&f);
    let e = f.export();
    let b = body(&page(&e, "note.md"));
    assert!(b.contains("[Eve](/eve/)") && !b.contains("shale:person"), "{b}");
    let linking = page(&e, "note.md");
    assert!(!linking.contains("onmouseover") && !linking.contains("alert(1)") && !linking.contains("style="), "nothing of the value is in the page that links: {linking}");
    let hook = super::theme::files("Site", None).into_iter().find(|(p, _)| p.ends_with("shale-link.html")).map(|(_, t)| t).unwrap_or_default();
    assert!(hook.contains("{6}"), "the hook accepts only six hex digits");
    // a hue is written in the one form `#rrggbb`, whatever the note held
    assert!(Hue::parse(junk).is_none());
}
