//! XWIKI-190: the shapes of a private comment on a page that an earlier Shale pushed, and what is no comment.

use crate::client::Remote;
use crate::push::{Decision, Stored};
use crate::sent_before::warning;
use crate::writer::escape;

fn remote(content: &str) -> Remote {
    Remote { version: "1.1".into(), author: String::new(), modified: String::new(), title: Some("T".into()), content: Some(content.into()), syntax: Some("xwiki/2.1".into()), hidden: false, files: None }
}

fn says(server: &str, ours: &str, decision: &Decision, dry: bool) -> Option<String> {
    warning("N.md", Some(&Stored::default()), Some(&remote(server)), ("T", ours), decision, dry)
}

/// The same for a page whose title on the server is `title`.
fn says_title(title: &str, ours: &str, decision: &Decision) -> Option<String> {
    let page = Remote { title: Some(title.into()), ..remote("body") };
    warning("N.md", Some(&Stored::default()), Some(&page), (ours, "body"), decision, false)
}

// spec: XWIKI-190
#[test]
fn xwiki_190_the_shapes_the_writer_gave_a_comment_are_found_and_code_is_not() {
    let shapes = [
        escape("a %%SECRET%% b", false),
        escape("a <!-- SECRET --> b", false),
        escape("a %%SEC\n\nRET%% b", false),
        escape("a <!-- SEC\nRET\n--> b", false),
        escape("a <!-- SECRET --->", false),
        "= Head %%SECRET%% =\n\n* item <!~-~- SECRET ~-~->\n\n|cell %%S|E%%|x".to_string(),
        "> quote %%SEC\n> RET%%\n".to_string(),
    ];
    for page in &shapes {
        let w = says(page, "clean", &Decision::Update, false);
        assert!(w.as_deref().is_some_and(|w| w.starts_with("N.md: a private comment was sent before")), "{page:?}");
        assert!(!w.unwrap().contains("SECRET"));
    }
    // what is in code, verbatim or inline code is no comment, and a sign that is never closed is none
    let quiet = [
        "{{code}}\n%%x%% <!-- y -->\n{{/code}}\n".to_string(),
        "a {{{%%x%%}}} b {{{<!-- y -->}}}".to_string(),
        "a ##%%x%%## b ##<!-- y -->##".to_string(),
        "a %% never closed".to_string(),
        "a <!~-~- never closed".to_string(),
        "{{code}}\n%% never closed".to_string(),
        "plain".to_string(),
    ];
    for page in &quiet {
        assert_eq!(says(page, "clean", &Decision::Update, false), None, "{page:?}");
    }
    // a comment that the text to send has as well is not one that was sent before, and no page is no page
    assert_eq!(says("a %%x%% b", "a %%x%% b", &Decision::Update, false), None);
    assert_eq!(warning("N.md", None, None, ("T", "clean"), &Decision::Create, false), None);
}

// spec: XWIKI-190
#[test]
fn xwiki_190_the_words_follow_what_happens_to_the_page() {
    let page = "a %%SECRET%% b";
    let update = says(page, "a b", &Decision::Update, false).unwrap();
    assert!(update.contains("this push takes it off the page") && update.contains("history of the page"), "{update}");
    assert!(says(page, "a b", &Decision::Update, true).unwrap().contains("this push would take it off the page"));
    let refused = says(page, "a b", &Decision::Refuse("changed".into()), false).unwrap();
    assert!(refused.contains("looks like a private comment") && refused.contains("if an earlier push sent it") && !refused.contains("takes it off") && !refused.contains("was sent before"), "{refused}");
    for other in [Decision::Create, Decision::Same, Decision::TakeOver("x".into())] {
        assert_eq!(says(page, "a b", &other, false), None);
    }
}

// spec: XWIKI-190
#[test]
fn xwiki_190_a_page_shale_did_not_make_says_nothing_even_with_a_comment_on_it() {
    let page = remote("a %%x%% b <!~-~- y ~-~->");
    let refused = Decision::Refuse("it is in the XWiki and Shale did not make it".into());
    assert_eq!(warning("N.md", None, Some(&page), ("T", "a b"), &refused, false), None, "no stored entry: the text is a colleague's");
    assert!(warning("N.md", Some(&Stored::default()), Some(&page), ("T", "a b"), &refused, false).is_some(), "the same page with a stored entry says it");
}

// spec: XWIKI-190
#[test]
fn xwiki_190_a_comment_in_the_title_of_the_page_is_found_in_its_raw_shape() {
    // the title is plain text on the page: no `~` in it
    for title in ["Head %%SECRET%%", "Head <!-- SECRET -->", "Head <!-- SEC\nRET -->"] {
        let w = says_title(title, "Head", &Decision::Update);
        assert!(w.as_deref().is_some_and(|w| w.starts_with("N.md: a private comment was sent before") && !w.contains("SECRET")), "{title:?}: {w:?}");
    }
    assert_eq!(says_title("Head", "Head", &Decision::Update), None);
    assert_eq!(says_title("Head %% never closed", "Head", &Decision::Update), None);
    // a title that has the sign in the new text as well is not one that was sent before
    assert_eq!(says_title("Head %%x%%", "Head %%x%%", &Decision::Update), None);
}
